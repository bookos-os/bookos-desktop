//! Lo que el menú del escritorio hace con archivos: copiar y pegar por el
//! portapapeles del sistema, accesos directos, comprimir, agrupar, abrir en la
//! terminal.
//!
//! ## Portapapeles
//!
//! Copiar pone una selección **propia** con tres tipos: `text/uri-list` (el
//! estándar), `x-special/gnome-copied-files` (dice si es copia o corte, lo leen
//! Nautilus y Dolphin) y texto con las rutas. Pegar lee la selección de quien
//! sea: si es nuestra, los bytes están aquí; si es de un cliente, se le pide
//! por un pipe y se lee en un hilo, porque un cliente puede tardar o no
//! contestar nunca y el compositor no puede quedarse esperando.
//!
//! ## Nada pesado en el bucle
//!
//! Copiar una carpeta o comprimirla puede tardar minutos. Se hace con `cp` y
//! `zip` en un hilo, y al acabar se avisa por un canal de calloop para releer
//! el escritorio en ese momento en vez de esperar al latido del minuto.

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use smithay::reexports::calloop::channel::{self, Event, Sender};

use crate::state::BookosComp;

/// Lo que guarda el compositor entre copiar y pegar.
#[derive(Default)]
pub struct Estado {
    /// Los tipos de la selección del portapapeles de ahora.
    pub tipos: Vec<String>,
    /// Lo que se va a pegar mientras el diálogo pregunta cómo.
    pendiente: Vec<PathBuf>,
    canal: Option<Sender<Aviso>>,
}

/// Lo que llega de los hilos.
enum Aviso {
    /// Lo leído del portapapeles de un cliente.
    Leido {
        rutas: Vec<PathBuf>,
        destino: PathBuf,
        cortar: bool,
        peso: u64,
    },
    /// Un `cp`, `mv` o `zip` terminó: hay que releer el escritorio.
    Hecho,
    /// La vista rápida ya está leída.
    Vista(bookos_shell::VistaLeida),
}

const URIS: &str = "text/uri-list";
const GNOME: &str = "x-special/gnome-copied-files";
const CORTE_KDE: &str = "application/x-kde-cutselection";
const MAX_LISTA_BYTES: usize = 1024 * 1024;

enum FuentePegado {
    Propia(Vec<u8>),
    Cliente {
        lista: OwnedFd,
        corte_kde: Option<OwnedFd>,
    },
}

/// ¿Hay archivos que pegar?
// añadido en la 0.2.3
pub fn hay_archivos(state: &BookosComp) -> bool {
    state.archivos.tipos.iter().any(|t| t == URIS || t == GNOME)
}

// modified 0.2.4 -- el diálogo recibe el tamaño calculado fuera del compositor
fn canal(state: &mut BookosComp) -> Sender<Aviso> {
    if let Some(tx) = &state.archivos.canal {
        return tx.clone();
    }
    let (tx, rx) = channel::channel::<Aviso>();
    let insertado = state.loop_handle.insert_source(rx, |evento, _, state| {
        if let Event::Msg(aviso) = evento {
            match aviso {
                Aviso::Leido {
                    rutas,
                    destino,
                    cortar,
                    peso,
                } => recibido(state, rutas, &destino, cortar, peso),
                Aviso::Hecho => releer(state),
                Aviso::Vista(vista) => {
                    if let Some(shell) = state.shell.as_mut()
                        // Mientras se leía se pudo abrir otra cosa: no se pisa.
                        && shell.emergente_nombre().is_none()
                    {
                        shell.abrir_dialogo_escritorio(|s| s.abrir_vista_rapida(vista));
                        state.needs_redraw = true;
                    }
                }
            }
        }
    });
    if let Err(err) = insertado {
        tracing::error!("no se pudo registrar el canal de archivos: {err}");
    }
    state.archivos.canal = Some(tx.clone());
    tx
}

/// La vista rápida de lo seleccionado, leída en un hilo.
// añadido en la 0.2.4
pub fn vista_rapida(state: &mut BookosComp) {
    let Some(pedido) = state.shell.as_ref().and_then(|s| s.pedir_vista_rapida()) else {
        return;
    };
    let tx = canal(state);
    std::thread::spawn(move || {
        let _ = tx.send(Aviso::Vista(pedido.leer()));
    });
}

fn releer(state: &mut BookosComp) {
    if let Some(shell) = state.shell.as_mut() {
        shell.escritorio_releer_ya();
    }
    state.needs_redraw = true;
}

/// Las rutas de lo seleccionado en el escritorio.
fn seleccion(state: &BookosComp) -> Vec<PathBuf> {
    state
        .shell
        .as_ref()
        .map_or_else(Vec::new, |s| s.escritorio_rutas_seleccionadas())
}

/// `%`-escapa una ruta para una URI `file://`: todo menos lo no reservado y
/// la barra.
fn uri(ruta: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut salida = String::from("file://");
    for &b in ruta.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            salida.push(b as char);
        } else {
            salida.push_str(&format!("%{b:02X}"));
        }
    }
    salida
}

fn desescapar(uri: &str) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    let bytes = uri.as_bytes();
    let mut salida = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                salida.push(b);
                i += 3;
            }
            (b, _) => {
                salida.push(b);
                i += 1;
            }
        }
    }
    PathBuf::from(std::ffi::OsString::from_vec(salida))
}

/// Copia lo seleccionado al portapapeles como archivos.
// añadido en la 0.2.3
pub fn copiar(state: &mut BookosComp) {
    let rutas = seleccion(state);
    if rutas.is_empty() {
        return;
    }
    let uris: Vec<String> = rutas.iter().map(|r| uri(r)).collect();
    let texto: Vec<String> = rutas
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    let tipos = vec![
        (
            URIS.to_string(),
            format!("{}\r\n", uris.join("\r\n")).into_bytes(),
        ),
        (
            GNOME.to_string(),
            format!("copy\n{}", uris.join("\n")).into_bytes(),
        ),
        (
            "text/plain;charset=utf-8".to_string(),
            texto.join("\n").into_bytes(),
        ),
        ("text/plain".to_string(), texto.join("\n").into_bytes()),
    ];
    let nombres = tipos.iter().map(|(t, _)| t.clone()).collect();
    crate::backend::poner_seleccion_con(
        state,
        nombres,
        crate::handlers::Seleccion::PorTipo(std::sync::Arc::new(tipos)),
    );
}

/// La ruta de lo seleccionado, como texto.
// añadido en la 0.2.3
pub fn copiar_ruta(state: &mut BookosComp) {
    let rutas = seleccion(state);
    if rutas.is_empty() {
        return;
    }
    let texto: Vec<String> = rutas
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    crate::backend::texto_al_portapapeles(state, &texto.join("\n"));
}

// añadido en la 0.2.3
// modified 0.2.4 -- leer el pipe y pesar carpetas puede tardar aunque copiar sea inmediato
pub fn pegar(state: &mut BookosComp) {
    use crate::handlers::Seleccion;
    use smithay::wayland::selection::data_device::current_data_device_selection_userdata;
    let tipos = &state.archivos.tipos;
    let gnome = tipos.iter().any(|t| t == GNOME);
    if !gnome && !tipos.iter().any(|t| t == URIS) {
        return;
    }
    let kde = !gnome && tipos.iter().any(|t| t == CORTE_KDE);
    let tipo = if gnome { GNOME } else { URIS };
    let seleccion = current_data_device_selection_userdata(&state.seat)
        .as_deref()
        .cloned();
    let fuente = match seleccion {
        Some(Seleccion::PorTipo(tipos)) => {
            let Some((_, bytes)) = tipos.iter().find(|(t, _)| t == tipo) else {
                return;
            };
            FuentePegado::Propia(bytes.clone())
        }
        Some(Seleccion::Bytes(_)) => return,
        seleccion => {
            let x11 = matches!(seleccion, Some(Seleccion::X11));
            let Some(lista) = pedir_pipe(state, tipo, x11) else {
                return;
            };
            let corte_kde = kde.then(|| pedir_pipe(state, CORTE_KDE, x11)).flatten();
            FuentePegado::Cliente { lista, corte_kde }
        }
    };
    let tx = canal(state);
    let hilo = std::thread::Builder::new()
        .name("pegar".into())
        .spawn(move || {
            use crate::portapapeles::leer_pipe_con_timeout;
            let (bytes, corte_kde) = match fuente {
                FuentePegado::Propia(bytes) => (bytes, false),
                FuentePegado::Cliente { lista, corte_kde } => {
                    // Una lista incompleta podría mover solo parte de lo que se cortó.
                    let Some(bytes) = leer_pipe_con_timeout(lista, MAX_LISTA_BYTES, false) else {
                        tracing::debug!("no llegó completa la lista de archivos del portapapeles");
                        return;
                    };
                    let corte = corte_kde
                        .and_then(|fd| leer_pipe_con_timeout(fd, 16, false))
                        .is_some_and(|marca| marca == b"1");
                    (bytes, corte)
                }
            };
            let Ok(texto) = std::str::from_utf8(&bytes) else {
                return;
            };
            let (mut rutas, cortar) = rutas_portapapeles(texto, gnome, corte_kde);
            rutas.retain(|ruta| std::fs::symlink_metadata(ruta).is_ok());
            if rutas.is_empty() {
                return;
            }
            let Some(destino) = bookos_shell::escritorio::carpeta_escritorio() else {
                return;
            };
            let peso = if !cortar && rutas.iter().any(|r| r.parent() != Some(destino.as_path())) {
                rutas
                    .iter()
                    .map(|r| bookos_shell::escritorio::peso(r))
                    .sum()
            } else {
                0
            };
            let _ = tx.send(Aviso::Leido {
                rutas,
                destino,
                cortar,
                peso,
            });
        });
    if let Err(err) = hilo {
        tracing::error!("no se pudo lanzar el hilo de pegar: {err}");
    }
}

// añadido en la 0.2.4
fn pedir_pipe(state: &mut BookosComp, tipo: &str, x11: bool) -> Option<OwnedFd> {
    use smithay::wayland::selection::{
        SelectionTarget, data_device::request_data_device_client_selection,
    };
    let (lectura, escritura) = smithay::reexports::rustix::pipe::pipe().ok()?;
    let resultado = if x11 {
        // Smithay registra X11 como selección propia; la sirve el puente, no el cliente Wayland.
        state
            .xwm
            .as_mut()?
            .send_selection(
                SelectionTarget::Clipboard,
                tipo.into(),
                escritura,
                state.loop_handle.clone(),
            )
            .map_err(|err| err.to_string())
    } else {
        request_data_device_client_selection(&state.seat, tipo.into(), escritura)
            .map_err(|err| err.to_string())
    };
    if let Err(err) = resultado {
        tracing::warn!(%tipo, "no se pudo pedir el portapapeles: {err}");
        return None;
    }
    Some(lectura)
}

// añadido en la 0.2.4
fn rutas_portapapeles(texto: &str, gnome: bool, corte_kde: bool) -> (Vec<PathBuf>, bool) {
    let mut lineas = texto
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'));
    let cortar = if gnome {
        match lineas.next() {
            Some("cut") => true,
            Some("copy") => false,
            _ => return (Vec::new(), false),
        }
    } else {
        corte_kde
    };
    let rutas = lineas
        .filter_map(|l| {
            l.strip_prefix("file://localhost")
                .or_else(|| l.strip_prefix("file://"))
        })
        // Una autoridad remota no es una ruta local, ni siquiera si el nombre existe aquí.
        .filter(|l| l.starts_with('/'))
        .map(desescapar)
        .filter(|ruta| ruta.file_name().is_some())
        .collect();
    (rutas, cortar)
}

// modified 0.2.4 -- el peso ya llega calculado para que no se frene el escritorio
fn recibido(state: &mut BookosComp, rutas: Vec<PathBuf>, destino: &Path, cortar: bool, peso: u64) {
    if cortar {
        mover(state, rutas, destino);
        return;
    }
    // Lo que ya está en el escritorio no tiene sentido como acceso directo:
    // se duplica sin preguntar, como en cualquier explorador.
    if rutas.iter().all(|r| r.parent() == Some(destino)) {
        poner(state, rutas, destino, false);
        return;
    }
    state.archivos.pendiente = rutas;
    let pendiente = &state.archivos.pendiente;
    if let Some(shell) = state.shell.as_mut() {
        shell.abrir_pegar(pendiente, peso);
    }
    state.needs_redraw = true;
}

/// La respuesta del diálogo de pegar.
// añadido en la 0.2.3
pub fn pegar_como(state: &mut BookosComp, acceso: bool) {
    let rutas = std::mem::take(&mut state.archivos.pendiente);
    let Some(destino) = bookos_shell::escritorio::carpeta_escritorio() else {
        return;
    };
    poner(state, rutas, &destino, acceso);
}

/// Un nombre libre en `dir`: «Proyectos», «Proyectos (2)»… con el número
/// antes de la extensión, como al crear.
pub(crate) fn libre(dir: &Path, nombre: &str) -> PathBuf {
    let (base, ext) = match nombre.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (nombre.to_string(), String::new()),
    };
    (1..)
        .map(|n| match n {
            1 => dir.join(nombre),
            n => dir.join(format!("{base} ({n}){ext}")),
        })
        .find(|r| !r.exists() && std::fs::symlink_metadata(r).is_err())
        .expect("la secuencia de números es infinita")
}

/// Copias (en un hilo) o accesos directos (al momento: un enlace no tarda).
// modified 0.2.4 -- el nombre se decide en el hilo cuando ya existen las copias anteriores
fn poner(state: &mut BookosComp, rutas: Vec<PathBuf>, destino: &Path, acceso: bool) {
    if acceso {
        for origen in &rutas {
            let Some(nombre) = origen.file_name() else {
                continue;
            };
            let enlace = libre(destino, &nombre.to_string_lossy());
            if let Err(err) = std::os::unix::fs::symlink(origen, &enlace) {
                tracing::warn!(?origen, "no se pudo crear el acceso directo: {err}");
            }
        }
        releer(state);
        return;
    }
    let destino = destino.to_path_buf();
    en_hilo(state, "copiar", move || {
        trasladar(&rutas, &destino, Traslado::Copiar);
    });
}

// modified 0.2.4 -- el traslado pide un destino nuevo sin pisar el que aparezca entre medias
fn mover(state: &mut BookosComp, rutas: Vec<PathBuf>, destino: &Path) {
    let destino = destino.to_path_buf();
    en_hilo(state, "mover", move || {
        trasladar(&rutas, &destino, Traslado::Mover);
    });
}

enum Traslado {
    Copiar,
    Mover,
}

// añadido en la 0.2.4
fn trasladar(rutas: &[PathBuf], destino: &Path, modo: Traslado) {
    // Dos pegados simultáneos no deben elegir el mismo nombre. El turno se
    // espera en el hilo, y se puede retomar tras un fallo porque manda el disco.
    static TURNO: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turno = TURNO
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let destino_real = destino.canonicalize().ok();
    for origen in rutas {
        let Some(nombre) = origen.file_name() else {
            continue;
        };
        if matches!(modo, Traslado::Mover)
            && let Some(real) = &destino_real
            && origen
                .parent()
                .and_then(|padre| padre.canonicalize().ok())
                .is_some_and(|padre| padre == *real)
        {
            continue;
        }
        let carpeta = origen.symlink_metadata().is_ok_and(|m| m.is_dir());
        // `cp` puede crear un árbol parcial antes de darse cuenta de que se copia a sí mismo.
        if carpeta
            && let Some(real) = &destino_real
            && origen
                .canonicalize()
                .is_ok_and(|ruta| real.starts_with(ruta))
        {
            tracing::warn!(
                ?origen,
                ?destino,
                "una carpeta no se puede pegar dentro de sí misma"
            );
            continue;
        }
        let nuevo = libre(destino, &nombre.to_string_lossy());
        match modo {
            Traslado::Copiar => {
                // Incluso con `-T` y sin sobrescribir, `cp -a` mezcla dos
                // carpetas existentes. Reservamos la nuestra antes de copiar.
                if carpeta && let Err(err) = std::fs::create_dir(&nuevo) {
                    tracing::warn!(?nuevo, "no se pudo reservar el nombre de la carpeta: {err}");
                    continue;
                }
                orden("cp", |c| {
                    c.args(["-aT", "--update=none-fail", "--"])
                        .arg(origen)
                        .arg(&nuevo)
                });
            }
            Traslado::Mover => orden("mv", |c| {
                c.args(["-T", "--update=none-fail", "--"])
                    .arg(origen)
                    .arg(&nuevo)
            }),
        }
    }
}

fn orden(
    programa: &str,
    args: impl FnOnce(&mut std::process::Command) -> &mut std::process::Command,
) {
    let mut c = std::process::Command::new(programa);
    match args(&mut c).status() {
        Ok(s) if s.success() => {}
        Ok(s) => tracing::warn!(programa, ?s, "terminó con error"),
        Err(err) => tracing::warn!(programa, "no se pudo ejecutar: {err}"),
    }
}

fn en_hilo(state: &mut BookosComp, nombre: &str, trabajo: impl FnOnce() + Send + 'static) {
    let tx = canal(state);
    let hilo = std::thread::Builder::new()
        .name(nombre.into())
        .spawn(move || {
            trabajo();
            let _ = tx.send(Aviso::Hecho);
        });
    if let Err(err) = hilo {
        tracing::error!(nombre, "no se pudo lanzar el hilo: {err}");
    }
}

/// Un `.zip` con lo seleccionado, al lado. Con uno, se llama como él; con
/// varios, «Archivo comprimido.zip», como en Windows y macOS.
// añadido en la 0.2.3
pub fn comprimir(state: &mut BookosComp) {
    let rutas = seleccion(state);
    let (Some(primera), Some(dir)) = (rutas.first(), rutas.first().and_then(|r| r.parent())) else {
        return;
    };
    let base = match rutas.len() {
        1 => primera.file_stem().map_or_else(
            || bookos_shell::t("Archivo", "File").to_string(),
            |s| s.to_string_lossy().into_owned(),
        ),
        _ => bookos_shell::t("Archivo comprimido", "Archive").to_string(),
    };
    let zip = libre(dir, &format!("{base}.zip"));
    let dir = dir.to_path_buf();
    let nombres: Vec<std::ffi::OsString> = rutas
        .iter()
        .filter_map(|r| r.file_name().map(|n| n.to_os_string()))
        .collect();
    en_hilo(state, "comprimir", move || {
        // Desde la carpeta y con nombres relativos: si no, el .zip guardaría
        // `/home/…` entero. `-y` guarda los enlaces como enlaces.
        orden("zip", |c| {
            c.current_dir(&dir)
                .arg("-r")
                .arg("-q")
                .arg("-y")
                .arg(&zip)
                .arg("--")
                .args(&nombres)
        });
    });
}

/// Prepara el lanzador de shell interactivo que posiciona el primer PTY de
/// `bookos-shell` directamente en la carpeta pedida sin teclear `cd`,
/// preservando `$HOME`, `$SHELL` real y las pestañas posteriores.
fn preparar_shell_en() -> Option<(PathBuf, PathBuf, PathBuf)> {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let wrapper = base.join("bookos-comp-shell");
    let script = concat!(
        "#!/bin/sh\n",
        "if [ -n \"${BOOKOS_SHELL_REAL-}\" ]; then\n",
        "  export SHELL=\"$BOOKOS_SHELL_REAL\"\n",
        "  unset BOOKOS_SHELL_REAL\n",
        "else\n",
        "  export SHELL=/bin/bash\n",
        "fi\n",
        "if [ -n \"${BOOKOS_INICIO_MARCA-}\" ] && [ -e \"$BOOKOS_INICIO_MARCA\" ]; then\n",
        "  rm -f -- \"$BOOKOS_INICIO_MARCA\"\n",
        "  if [ -n \"${BOOKOS_INICIO_DIR-}\" ]; then\n",
        "    cd -- \"$BOOKOS_INICIO_DIR\" 2>/dev/null || true\n",
        "  fi\n",
        "fi\n",
        "unset BOOKOS_INICIO_MARCA BOOKOS_INICIO_DIR\n",
        "exec \"$SHELL\" -l \"$@\"\n",
    );
    if std::fs::read_to_string(&wrapper).ok().as_deref() != Some(script) {
        std::fs::write(&wrapper, script).ok()?;
    }
    let _ = std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o700));

    let id = SEQ.fetch_add(1, Ordering::Relaxed);
    let marca = base.join(format!("bookos-dir-{}-{id}", std::process::id()));
    std::fs::write(&marca, b"").ok()?;

    let real = std::env::var_os("SHELL")
        .map(PathBuf::from)
        .filter(|p| *p != wrapper && p.is_file())
        .unwrap_or_else(|| PathBuf::from("/bin/bash"));
    Some((wrapper, real, marca))
}

/// Una terminal en la carpeta seleccionada, o en la del escritorio.
///
/// Lanza `bookos-shell` directamente en esa carpeta preparando el directorio
/// antes de arrancar el shell interactivo, sin ejecutar ni mostrar un `cd`.
// añadido en la 0.2.3
pub fn terminal(state: &mut BookosComp) {
    let carpeta = seleccion(state)
        .into_iter()
        .find(|r| r.is_dir())
        .or_else(bookos_shell::escritorio::carpeta_escritorio);
    let Some(carpeta) = carpeta else { return };
    let entorno = preparar_shell_en();
    crate::keybinds::lanzar_con(state, "bookos-shell", move |cmd| {
        cmd.current_dir(&carpeta);
        if let Some((wrapper, real, marca)) = entorno {
            cmd.env("BOOKOS_SHELL_REAL", real)
                .env("BOOKOS_INICIO_DIR", &carpeta)
                .env("BOOKOS_INICIO_MARCA", marca)
                .env("SHELL", wrapper);
        }
    });
}

/// Mueve lo seleccionado a una carpeta nueva y abre el diálogo para nombrarla.
// añadido en la 0.2.3
pub fn agrupar(state: &mut BookosComp) {
    let rutas = seleccion(state);
    let Some(dir) = bookos_shell::escritorio::carpeta_escritorio() else {
        return;
    };
    if rutas.len() < 2 {
        return;
    }
    let carpeta = libre(&dir, bookos_shell::t("Nueva carpeta", "New folder"));
    if let Err(err) = std::fs::create_dir(&carpeta) {
        tracing::warn!("no se pudo crear la carpeta: {err}");
        return;
    }
    for origen in &rutas {
        if let Some(nombre) = origen.file_name()
            && let Err(err) = std::fs::rename(origen, carpeta.join(nombre))
        {
            tracing::warn!(?origen, "no se pudo mover a la carpeta: {err}");
        }
    }
    releer(state);
    let nombre = carpeta
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if let Some(shell) = state.shell.as_mut() {
        shell.escritorio_seleccionar_nombre(&nombre);
        shell.abrir_renombrar();
    }
}

/// Abre lo seleccionado con esa orden.
// añadido en la 0.2.3
pub fn abrir_con(state: &mut BookosComp, exec: &str) {
    let rutas: Vec<String> = seleccion(state)
        .iter()
        .map(|r| bookos_shell::escritorio::entrecomillar(r))
        .collect();
    if rutas.is_empty() {
        return;
    }
    crate::keybinds::lanzar(state, &format!("{exec} {}", rutas.join(" ")));
}

/// Abre la carpeta donde está el original de un acceso directo.
// añadido en la 0.2.3
pub fn mostrar_original(state: &mut BookosComp) {
    let Some(enlace) = seleccion(state).into_iter().next() else {
        return;
    };
    let Ok(original) = std::fs::canonicalize(&enlace) else {
        return;
    };
    let Some(padre) = original.parent() else {
        return;
    };
    crate::keybinds::lanzar(
        state,
        &format!(
            "xdg-open {}",
            bookos_shell::escritorio::entrecomillar(padre)
        ),
    );
}

/// Pone o quita el permiso de ejecución al script seleccionado.
// añadido en la 0.2.3
pub fn ejecutable(state: &mut BookosComp, si: bool) {
    use std::os::unix::fs::PermissionsExt;
    for ruta in seleccion(state) {
        let Ok(meta) = std::fs::metadata(&ruta) else {
            continue;
        };
        let mut permisos = meta.permissions();
        let modo = permisos.mode();
        // El de ejecución va donde ya hay lectura: un archivo que solo lee su
        // dueño no pasa a ejecutable para todos.
        let lectura = (modo & 0o444) >> 2;
        permisos.set_mode(if si { modo | lectura } else { modo & !0o111 });
        if let Err(err) = std::fs::set_permissions(&ruta, permisos) {
            tracing::warn!(?ruta, "no se pudo cambiar el permiso: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // añadido en la 0.2.4
    fn el_portapapeles_solo_acepta_archivos_locales_y_respeta_el_corte() {
        let uris = "# nombres\r\nfile:///tmp/una%20copia\r\nfile://localhost/tmp/local\r\nfile://remoto/tmp/otro\r\nhttps://ejemplo.test/a\r\n";
        let esperadas = [PathBuf::from("/tmp/una copia"), PathBuf::from("/tmp/local")];
        let (rutas, cortar) = rutas_portapapeles(uris, false, false);
        assert_eq!(rutas, esperadas);
        assert!(!cortar);
        assert!(rutas_portapapeles(uris, false, true).1);
        assert!(rutas_portapapeles(&format!("cut\n{uris}"), true, false).1);
        assert!(!rutas_portapapeles(&format!("copy\n{uris}"), true, true).1);
        assert!(rutas_portapapeles(uris, true, false).0.is_empty());
    }

    #[test]
    fn la_uri_va_y_vuelve() {
        let ruta = Path::new("/home/a/Mis cosas/año 50%.pdf");
        let u = uri(ruta);
        assert_eq!(u, "file:///home/a/Mis%20cosas/a%C3%B1o%2050%25.pdf");
        assert_eq!(
            desescapar(u.strip_prefix("file://").expect("prefijo")),
            ruta
        );
    }

    #[test]
    fn el_nombre_libre_numera_antes_de_la_extension() {
        let dir = std::env::temp_dir().join(format!("bookos-libre-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("carpeta temporal");
        std::fs::write(dir.join("informe.pdf"), b"").expect("fichero");
        assert_eq!(libre(&dir, "informe.pdf"), dir.join("informe (2).pdf"));
        assert_eq!(libre(&dir, "otro"), dir.join("otro"));
        std::fs::remove_dir_all(&dir).expect("limpiar");
    }

    #[test]
    // añadido en la 0.2.4
    fn los_pegados_simultaneos_conservan_todos_los_archivos() -> std::io::Result<()> {
        let base = std::env::temp_dir().join(format!("bookos-pegar-{}", std::process::id()));
        std::fs::create_dir(&base)?;
        let escritorio = base.join("escritorio");
        std::fs::create_dir(&escritorio)?;
        let original = escritorio.join("informe.pdf");
        std::fs::write(&original, "original")?;
        let origen = |nombre: &str| -> std::io::Result<PathBuf> {
            let carpeta = base.join(nombre);
            std::fs::create_dir(&carpeta)?;
            let archivo = carpeta.join("informe.pdf");
            std::fs::write(&archivo, nombre)?;
            Ok(archivo)
        };
        let primeros = [origen("primero")?, origen("segundo")?];
        let tercero = [origen("tercero")?];
        std::thread::scope(|s| {
            s.spawn(|| trasladar(&primeros, &escritorio, Traslado::Copiar));
            s.spawn(|| trasladar(&tercero, &escritorio, Traslado::Copiar));
        });
        let mut copias = (2..=4)
            .map(|n| std::fs::read_to_string(escritorio.join(format!("informe ({n}).pdf"))))
            .collect::<std::io::Result<Vec<_>>>()?;
        copias.sort_unstable();
        assert_eq!(copias, ["primero", "segundo", "tercero"]);

        let alias = base.join("alias");
        std::os::unix::fs::symlink(&escritorio, &alias)?;
        let rutas = [alias.join("informe.pdf"), origen("cuarto")?];
        trasladar(&rutas, &escritorio, Traslado::Mover);
        assert_eq!(std::fs::read_to_string(original)?, "original");
        assert_eq!(
            std::fs::read_to_string(escritorio.join("informe (5).pdf"))?,
            "cuarto"
        );
        assert!(!rutas[1].exists());
        std::fs::remove_dir_all(base)
    }

    #[test]
    fn lanzador_terminal_entra_al_directorio_una_sola_vez() {
        let base = std::env::temp_dir().join(format!("bookos-term-{}", std::process::id()));
        let destino = base.join("Carpeta con espacios");
        let otro = base.join("Otro");
        std::fs::create_dir_all(&destino).expect("destino");
        std::fs::create_dir_all(&otro).expect("otro");

        let (wrapper, _, marca) = preparar_shell_en().expect("prepara lanzador");
        assert!(marca.exists());

        let primero = std::process::Command::new(&wrapper)
            .current_dir(&otro)
            .env("BOOKOS_SHELL_REAL", "/bin/bash")
            .env("BOOKOS_INICIO_DIR", &destino)
            .env("BOOKOS_INICIO_MARCA", &marca)
            .args(["-c", "pwd; printf '%s|%s\n' \"$SHELL\" \"${BOOKOS_INICIO_DIR-unset}\""])
            .output()
            .expect("primera ejecucion");
        assert!(primero.status.success());
        let out1 = String::from_utf8_lossy(&primero.stdout);
        let lineas1: Vec<&str> = out1.lines().collect();
        assert_eq!(lineas1[0], destino.to_string_lossy());
        assert_eq!(lineas1[1], "/bin/bash|unset");
        assert!(!marca.exists(), "la marca se consume al arrancar");

        // Una segunda pestaña con el mismo entorno heredado respeta su propio cwd.
        let segundo = std::process::Command::new(&wrapper)
            .current_dir(&otro)
            .env("BOOKOS_SHELL_REAL", "/bin/bash")
            .env("BOOKOS_INICIO_DIR", &destino)
            .env("BOOKOS_INICIO_MARCA", &marca)
            .args(["-c", "pwd"])
            .output()
            .expect("segunda ejecucion");
        assert!(segundo.status.success());
        assert_eq!(
            String::from_utf8_lossy(&segundo.stdout).trim(),
            otro.to_string_lossy()
        );

        std::fs::remove_dir_all(&base).expect("limpiar");
    }
}

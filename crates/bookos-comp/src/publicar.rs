//! Deja la apariencia de la sesión donde la pantalla de acceso puede leerla.
//!
//! El greeter corre como otro usuario y antes de que nadie entre: no llega a
//! `~/.config` ni al fondo si está en la carpeta personal. Aquí se copia lo
//! justo a `bookos_shell::APARIENCIA_PUBLICA/<login>/`, legible por todos.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::fondo::Eleccion;

/// Lo que se publica de `panel.conf`. El resto —dock, atajos, escritorios— no
/// le hace falta al greeter y no tiene por qué leerlo cualquiera. Las de
/// entrada no son para el greeter sino para el cage que lo aloja:
/// `bookos-greeter-start` se las pasa para que el touchpad responda igual que
/// en la sesión.
const CLAVES: [&str; 15] = [
    "tema",
    "tema_claro_desde",
    "tema_oscuro_desde",
    "acento",
    "efectos",
    "superficies",
    "cristal_transparencia",
    "alto_contraste",
    "escala",
    "teclado",
    "fondo_encaje",
    "velocidad_touchpad",
    "velocidad_raton",
    "toque_para_clic",
    "scroll_natural",
];
const MAXIMO: u64 = 32 * 1024 * 1024;
const MAX_CONF_GREETER: u64 = 64 * 1024;

static ACTIVA: AtomicBool = AtomicBool::new(false);
static CONFIG_EN_CURSO: Mutex<()> = Mutex::new(());
/// La escala con la que arrancó el panel principal, en bits de `f64`; 0 es que
/// todavía no hay ninguna.
///
/// Con la escala en automático `panel.conf` no la lleva, y el greeter la
/// deducía por su cuenta: 1800 / 1050 → 1,75 en un panel donde el compositor,
/// por DPI, pone 2. La pantalla de acceso salía un 12 % más pequeña que el
/// escritorio. Se publica la que se usa de verdad.
static ESCALA: AtomicU64 = AtomicU64::new(0);

/// Apunta la escala del panel principal para la próxima publicación.
// 0.1.1
pub fn escala_de_pantalla(escala: f64) {
    ESCALA.store(escala.to_bits(), Ordering::Relaxed);
}

/// Solo publica la sesión real. Anidado para desarrollar, con un `panel.conf`
/// de prueba, pisaría la apariencia de verdad del usuario.
// 0.1.1
pub fn activar() {
    ACTIVA.store(true, Ordering::Relaxed);
}

/// ¿Es la sesión real? Lo que se guarda para el próximo inicio sigue la
/// misma regla que lo que se publica.
// añadido en la 0.2.4
pub fn activa() -> bool {
    ACTIVA.load(Ordering::Relaxed)
}

// 0.1.1
// modificado en la 0.2.4 -- un cambio de material no necesita volver a rasterizar el fondo
pub fn publicar(eleccion: Option<&Eleccion>) {
    let raiz = match std::env::var_os("BOOKOS_APARIENCIA_PUBLICA") {
        Some(raiz) => PathBuf::from(raiz),
        None if ACTIVA.load(Ordering::Relaxed) => PathBuf::from(bookos_shell::APARIENCIA_PUBLICA),
        None => return,
    };
    let fondos = eleccion.map(|eleccion| {
        [
            ("fondo-claro", crate::fondo::ruta_para(eleccion, true)),
            ("fondo-oscuro", crate::fondo::ruta_para(eleccion, false)),
        ]
    });
    let lanzado = std::thread::Builder::new()
        .name("bookos-publicar".into())
        .spawn(move || {
            let carpeta = raiz.join(crate::autenticar::usuario());
            if let Err(error) = escribir(&carpeta, fondos.as_ref().map(|fondos| fondos.as_slice()))
            {
                // Sin el greeter instalado la raíz no existe, y no es un fallo.
                tracing::debug!(?carpeta, "apariencia sin publicar: {error}");
            }
        });
    if let Err(error) = lanzado {
        tracing::warn!("no se pudo lanzar la publicación de la apariencia: {error}");
    }
}

// añadido en la 0.2.4
fn escribir_config(carpeta: &Path) -> std::io::Result<()> {
    // Los cambios seguidos usan el mismo temporal. Leer con el cerrojo tomado
    // evita que una publicación tardía reponga un valor anterior.
    let _turno = CONFIG_EN_CURSO
        .lock()
        .map_err(|_| std::io::Error::other("se interrumpió la publicación de la configuración"))?;
    if !carpeta.is_dir() {
        std::fs::create_dir(carpeta)?;
    }
    std::fs::set_permissions(carpeta, std::fs::Permissions::from_mode(0o755))?;

    let config = bookos_shell::ruta_config()
        .and_then(|ruta| std::fs::read_to_string(ruta).ok())
        .unwrap_or_default();
    let publico = lo_publico(&config, f64::from_bits(ESCALA.load(Ordering::Relaxed)));
    reemplazar(&carpeta.join("panel.conf"), |temporal| {
        std::fs::write(temporal, &publico)
    })
}

// 0.1.1
fn escribir(carpeta: &Path, fondos: Option<&[(&str, Option<PathBuf>)]>) -> std::io::Result<()> {
    escribir_config(carpeta)?;
    let Some(fondos) = fondos else {
        return Ok(());
    };
    // Los colores que Settings saca del fondo: es lo que hace que la pantalla
    // de acceso tenga el mismo acento que el escritorio de quien va a entrar.
    let paleta = bookos_shell::ruta_config().map(|ruta| ruta.with_file_name("palette.css"));
    copiar(paleta.as_deref(), &carpeta.join("palette.css"))?;
    for (nombre, origen) in fondos {
        publicar_fondo(origen.as_deref(), &carpeta.join(nombre))?;
    }
    let casa = std::env::var("HOME").unwrap_or_default();
    let avatar = [
        bookos_shell::Config::cargar()
            .avatar
            .map(|ruta| ruta.replacen('~', &casa, 1))
            .unwrap_or_default(),
        format!("{casa}/.face"),
        format!("{casa}/.face.icon"),
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|ruta| ruta.is_file());
    let launched = copiar(avatar.as_deref(), &carpeta.join("avatar"));
    let _ = copiar_pantallas(carpeta);
    launched
}

fn copiar_pantallas(carpeta: &Path) -> std::io::Result<()> {
    if !carpeta.is_dir() {
        std::fs::create_dir(carpeta)?;
    }
    std::fs::set_permissions(carpeta, std::fs::Permissions::from_mode(0o755))?;
    let pantallas = crate::pantallas::ruta();
    copiar(pantallas.as_deref(), &carpeta.join("pantallas.conf"))
}

pub fn publicar_pantallas() {
    let raiz = match std::env::var_os("BOOKOS_APARIENCIA_PUBLICA") {
        Some(raiz) => PathBuf::from(raiz),
        None if ACTIVA.load(Ordering::Relaxed) => PathBuf::from(bookos_shell::APARIENCIA_PUBLICA),
        None => return,
    };
    let lanzado = std::thread::Builder::new()
        .name("bookos-publicar-pantallas".into())
        .spawn(move || {
            let carpeta = raiz.join(crate::autenticar::usuario());
            if let Err(error) = copiar_pantallas(&carpeta) {
                tracing::debug!(?carpeta, "pantallas sin publicar: {error}");
            }
        });
    if let Err(error) = lanzado {
        tracing::warn!("no se pudo lanzar la publicación de pantallas: {error}");
    }
}

pub struct AparienciaGreeter {
    pub config: bookos_shell::Config,
    pub pantallas: Vec<crate::pantallas::Peticion>,
}

pub fn leer_para_greeter() -> Option<AparienciaGreeter> {
    let raiz = std::env::var_os("BOOKOS_APARIENCIA_PUBLICA").map_or_else(
        || PathBuf::from(bookos_shell::APARIENCIA_PUBLICA),
        PathBuf::from,
    );
    let passwd = std::fs::read_to_string("/etc/passwd").ok()?;
    let ultimo = leer_ultimo_usuario_greeter();
    leer_para_greeter_desde(&raiz, &passwd, ultimo.as_deref())
}

fn leer_ultimo_usuario_greeter() -> Option<String> {
    if let Ok(valor) = std::env::var("BOOKOS_LAST_USER") {
        let limpio = valor.trim();
        if !limpio.is_empty() {
            return Some(limpio.to_string());
        }
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let texto = std::fs::read_to_string(home.join("greeter.env")).ok()?;
    for linea in texto.lines() {
        let linea = linea.trim();
        if let Some(valor) = linea.strip_prefix("BOOKOS_LAST_USER=") {
            let limpio = valor.trim().trim_matches('"');
            if !limpio.is_empty() {
                return Some(limpio.to_string());
            }
        }
    }
    None
}

fn leer_para_greeter_desde(
    raiz: &Path,
    passwd: &str,
    ultimo: Option<&str>,
) -> Option<AparienciaGreeter> {
    let cuentas = bookos_shell::bloqueo::listables(passwd);
    let (cuenta, uid, _) = ultimo
        .and_then(|u| cuentas.iter().find(|(c, _, _)| c == u))
        .or_else(|| cuentas.first())?
        .clone();

    let carpeta = raiz.join(&cuenta);
    let dir_meta = std::fs::symlink_metadata(&carpeta).ok()?;
    if !dir_meta.is_dir() || dir_meta.uid() != uid {
        return None;
    }

    let propio = |nombre: &str| -> Option<PathBuf> {
        let ruta = carpeta.join(nombre);
        let meta = std::fs::symlink_metadata(&ruta).ok()?;
        (meta.is_file() && meta.uid() == uid && meta.len() <= MAX_CONF_GREETER).then_some(ruta)
    };

    let config = propio("panel.conf")
        .and_then(|ruta| Some((std::fs::read_to_string(&ruta).ok()?, ruta)))
        .map_or_else(bookos_shell::Config::default, |(texto, ruta)| {
            bookos_shell::Config::desde_texto(&texto, &ruta)
        });
    let pantallas = propio("pantallas.conf")
        .map(|ruta| crate::pantallas::cargar_desde(&ruta))
        .unwrap_or_default();

    Some(AparienciaGreeter { config, pantallas })
}

/// Las líneas de `panel.conf` que puede leer el greeter, más la escala en uso
/// si la configuración no fija ninguna. `escala` 0 es «aún no se sabe».
// 0.1.1
fn lo_publico(config: &str, escala: f64) -> String {
    // 0.1.1
    fn clave(linea: &str) -> &str {
        linea.split('=').next().unwrap_or_default().trim()
    }
    let mut publico: String = config
        .lines()
        .filter(|linea| {
            let clave = clave(linea);
            CLAVES.contains(&clave) || clave.starts_with("bloqueo_reloj")
        })
        .flat_map(|linea| [linea, "\n"])
        .collect();
    if escala > 0.0 && !config.lines().any(|linea| clave(linea) == "escala") {
        publico.push_str(&format!("escala = {escala}\n"));
    }
    publico
}

/// Copia `origen` si cambió, o retira lo publicado si ya no hay nada que
/// enseñar: un vídeo, un fichero enorme o ninguno. El greeter cae entonces al
/// fondo de serie en vez de quedarse con el de la semana pasada.
fn publicar_fondo(origen: Option<&Path>, destino: &Path) -> std::io::Result<()> {
    let Some(svg) = origen.filter(|ruta| ruta.extension().is_some_and(|ext| ext == "svg")) else {
        return copiar(origen, destino);
    };
    if !std::fs::metadata(svg).is_ok_and(|meta| meta.is_file() && meta.len() <= MAXIMO) {
        return copiar(None, destino);
    }
    // El greeter detecta el formato por los bytes: el nombre público no lleva extensión.
    let (rgba, ancho, alto) = crate::fondo::decodificar_estatico(svg)
        .ok_or_else(|| std::io::Error::other("no se pudo rasterizar el fondo del greeter"))?;
    reemplazar(destino, |temporal| {
        image::save_buffer_with_format(
            temporal,
            &rgba,
            ancho,
            alto,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(std::io::Error::other)
    })
}

// 0.1.1
fn copiar(origen: Option<&Path>, destino: &Path) -> std::io::Result<()> {
    let valido = origen
        .filter(|ruta| !crate::fondo::es_video(ruta))
        .and_then(|ruta| Some((ruta, std::fs::metadata(ruta).ok()?)))
        .filter(|(_, datos)| datos.is_file() && datos.len() <= MAXIMO);
    let Some((origen, datos)) = valido else {
        return match std::fs::remove_file(destino) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    };
    let al_dia = std::fs::metadata(destino).is_ok_and(|puesto| {
        puesto.len() == datos.len()
            && matches!((puesto.modified(), datos.modified()), (Ok(p), Ok(o)) if p >= o)
    });
    if al_dia {
        return Ok(());
    }
    reemplazar(destino, |temporal| {
        std::fs::copy(origen, temporal).map(drop)
    })
}

/// Escribe al lado y renombra, para que el greeter nunca lea medio fichero.
// 0.1.1
fn reemplazar(
    destino: &Path,
    escribir: impl FnOnce(&Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let temporal = destino.with_extension("parcial");
    escribir(&temporal)?;
    std::fs::set_permissions(&temporal, std::fs::Permissions::from_mode(0o644))?;
    std::fs::rename(&temporal, destino)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Con la escala en automático se publica la que usa el compositor; con
    /// una elegida, esa y no otra.
    #[test]
    fn la_escala_en_uso_va_solo_si_no_hay_una_elegida() {
        let auto = lo_publico("tema = oscuro\ndock = konsole\n", 2.0);
        assert_eq!(auto, "tema = oscuro\nescala = 2\n");
        let elegida = lo_publico("escala = 1.5\n", 2.0);
        assert_eq!(elegida, "escala = 1.5\n");
        assert_eq!(lo_publico("tema = claro\n", 0.0), "tema = claro\n");
    }

    #[test]
    fn publica_el_material_y_su_configuracion_de_accesibilidad() {
        let material = "superficies = cristal\ncristal_transparencia = 83\nalto_contraste = si\n";
        let config = format!("{material}atajo_privado = ejemplo\n");
        assert_eq!(lo_publico(&config, 0.0), material);
    }

    #[test]
    fn publica_svg_como_png_sin_extension_para_el_greeter() -> std::io::Result<()> {
        let raiz = std::env::temp_dir().join(format!("bookos-publicar-svg-{}", std::process::id()));
        std::fs::create_dir_all(&raiz)?;
        let origen = raiz.join("fondo.svg");
        let destino = raiz.join("fondo-oscuro");
        std::fs::write(&origen, br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="#ff0000"/></svg>"##)?;
        publicar_fondo(Some(&origen), &destino)?;
        let imagen = image::ImageReader::open(&destino)?
            .with_guessed_format()?
            .decode()
            .map_err(std::io::Error::other)?
            .to_rgba8();
        assert_eq!(imagen.dimensions(), (8, 4));
        assert_eq!(imagen.get_pixel(0, 0).0, [255, 0, 0, 255]);
        std::fs::remove_dir_all(raiz)
    }

    #[test]
    fn publica_lo_que_cambia_y_retira_lo_que_ya_no_hay() -> std::io::Result<()> {
        let raiz = std::env::temp_dir().join(format!("bookos-publicar-{}", std::process::id()));
        std::fs::create_dir_all(&raiz)?;
        let origen = raiz.join("origen.png");
        let destino = raiz.join("fondo-claro");
        std::fs::write(&origen, b"imagen")?;
        copiar(Some(&origen), &destino)?;
        assert_eq!(std::fs::read(&destino)?, b"imagen");
        assert_eq!(
            std::fs::metadata(&destino)?.permissions().mode() & 0o777,
            0o644
        );
        let video = raiz.join("origen.mp4");
        std::fs::write(&video, b"video")?;
        copiar(Some(&video), &destino)?;
        assert!(!destino.exists());
        copiar(None, &destino)?;
        std::fs::remove_dir_all(&raiz)
    }

    #[test]
    fn publica_fondo_encaje_y_lee_para_greeter() -> std::io::Result<()> {
        let config = "fondo_encaje = ajustar\nescala = 2\n";
        assert_eq!(lo_publico(config, 1.5), config);

        let raiz =
            std::env::temp_dir().join(format!("bookos-publicar-greeter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        let uid = unsafe { libc::getuid() };
        let carpeta = raiz.join("eve");
        std::fs::create_dir_all(&carpeta)?;
        std::fs::write(carpeta.join("panel.conf"), "fondo_encaje = centrar\nescala = 2\n")?;
        std::fs::write(
            carpeta.join("pantallas.conf"),
            "salida = eDP-1; activa=si; modo=2880x1800@120000; escala=2; pos=0,0; rot=normal; vrr=si; principal=si\n",
        )?;

        let passwd = format!("eve:x:{uid}:{uid}:Eve:/home/eve:/bin/bash\n");
        let leido = leer_para_greeter_desde(&raiz, &passwd, Some("eve"))
            .expect("debe leer apariencia de cuenta con el mismo UID");
        assert_eq!(leido.config.escala, Some(2.0));
        assert_eq!(
            leido.config.fondo_encaje,
            bookos_shell::EncajeFondo::Centrar
        );
        assert_eq!(leido.pantallas.len(), 1);
        assert_eq!(leido.pantallas[0].id, "eDP-1");

        // Rechaza carpeta si el UID en passwd no coincide con el dueño real en disco.
        let passwd_ajeno = format!("eve:x:{}:{}:Eve:/home/eve:/bin/bash\n", uid + 1, uid + 1);
        assert!(leer_para_greeter_desde(&raiz, &passwd_ajeno, Some("eve")).is_none());

        std::fs::remove_dir_all(&raiz)
    }
}

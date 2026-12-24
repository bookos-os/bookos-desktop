//! Las teclas de función del portátil: volumen, brillo y el touchpad.
//!
//! Todas comparten forma: el compositor las intercepta antes que nadie —han de
//! funcionar aunque el foco lo tenga una aplicación a pantalla completa—, hace
//! el cambio y enseña el aviso con el nivel que ha quedado.
//!
//! **Por qué los keysyms van a mano.** Son los `XF86` de siempre y sus valores
//! están fijados desde hace treinta años; escribirlos aquí es más estable que
//! depender de cómo los llame la versión de turno de la biblioteca de teclado,
//! que ya ha cambiado de nombre entre versiones.
//!
//! **Qué no está.** Duplicar la pantalla necesita más de una salida, y el
//! compositor todavía usa solo la primera: mientras eso no exista, la tecla no
//! tendría a qué aplicarse.

use crate::state::BookosComp;

pub const XF86_BAJAR_VOLUMEN: u32 = 0x1008FF11;
pub const XF86_SILENCIAR: u32 = 0x1008FF12;
pub const XF86_SUBIR_VOLUMEN: u32 = 0x1008FF13;
pub const XF86_BRILLO_MAS: u32 = 0x1008FF02;
pub const XF86_BRILLO_MENOS: u32 = 0x1008FF03;
pub const XF86_TECLADO_MAS: u32 = 0x1008FF05;
pub const XF86_TECLADO_MENOS: u32 = 0x1008FF06;
pub const XF86_TECLADO_ALTERNAR: u32 = 0x1008FF04;
pub const XF86_TOUCHPAD: u32 = 0x1008FFA9;
pub const XF86_SILENCIAR_MICRO: u32 = 0x1008FFB2;
pub const XF86_WEBCAM: u32 = 0x1008FF8F;
pub const XF86_FN_ESC: u32 = 0x100811D1;
pub const XF86_FN_LOCK_ON: u32 = 0x1008_11DE;
pub const XF86_FN_LOCK_OFF: u32 = 0x1008_11DF;
pub const XF86_CAMARA_ENABLE: u32 = 0x1008124B;
pub const XF86_CAMARA_DISABLE: u32 = 0x1008124C;
pub const XF86_CAMARA_TOGGLE: u32 = 0x1008124D;
pub const XF86_REPRODUCIR: u32 = 0x1008FF14;
pub const XF86_ANTERIOR: u32 = 0x1008FF16;
pub const XF86_SIGUIENTE: u32 = 0x1008FF17;
pub const XF86_PAUSA: u32 = 0x1008FF31;

/// Lo que hace cada tecla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tecla {
    /// Hacia dónde: 1 sube, −1 baja. Cuánto lo dice `panel.conf`.
    Volumen(i32),
    Silenciar,
    SilenciarMicro,
    /// Igual que `Volumen`.
    Brillo(i32),
    BrilloTeclado(i32),
    AlternarBrilloTeclado,
    Touchpad,
    Camara(Option<bool>),
    FnLock(Option<bool>),
    /// Reproducir, pausar, siguiente y anterior. También son las de los
    /// auriculares Bluetooth: BlueZ pasa el doble y el triple toque de los Buds
    /// (AVRCP FORWARD/BACKWARD) como KEY_NEXTSONG/KEY_PREVIOUSSONG por su
    /// teclado virtual «(AVRCP)» cuando el reproductor registrado no los
    /// acepta por D-Bus; visto con btmon el 2026-11-13. Sin esto llegaban a la
    /// ventana con foco y nadie las atendía.
    // añadido en la 0.2.0
    Reproduccion(bookos_shell::medios::Orden),
}

// 0.1.0
pub fn resolver(sym: u32) -> Option<Tecla> {
    Some(match sym {
        XF86_SUBIR_VOLUMEN => Tecla::Volumen(1),
        XF86_BAJAR_VOLUMEN => Tecla::Volumen(-1),
        XF86_SILENCIAR => Tecla::Silenciar,
        XF86_SILENCIAR_MICRO => Tecla::SilenciarMicro,
        XF86_WEBCAM | XF86_CAMARA_TOGGLE => Tecla::Camara(None),
        XF86_CAMARA_ENABLE => Tecla::Camara(Some(true)),
        XF86_CAMARA_DISABLE => Tecla::Camara(Some(false)),
        XF86_FN_ESC => Tecla::FnLock(None),
        XF86_FN_LOCK_ON => Tecla::FnLock(Some(true)),
        XF86_FN_LOCK_OFF => Tecla::FnLock(Some(false)),
        XF86_BRILLO_MAS => Tecla::Brillo(1),
        XF86_BRILLO_MENOS => Tecla::Brillo(-1),
        XF86_TECLADO_MAS => Tecla::BrilloTeclado(1),
        XF86_TECLADO_MENOS => Tecla::BrilloTeclado(-1),
        XF86_TECLADO_ALTERNAR => Tecla::AlternarBrilloTeclado,
        XF86_TOUCHPAD => Tecla::Touchpad,
        // Play y pausa a secas también alternan: el compositor no sabe si lo
        // que suena está en pausa sin preguntar antes por D-Bus.
        XF86_REPRODUCIR | XF86_PAUSA => Tecla::Reproduccion(bookos_shell::medios::Orden::Alternar),
        XF86_SIGUIENTE => Tecla::Reproduccion(bookos_shell::medios::Orden::Siguiente),
        XF86_ANTERIOR => Tecla::Reproduccion(bookos_shell::medios::Orden::Anterior),
        _ => return None,
    })
}

// 0.1.0
pub fn ejecutar(state: &mut BookosComp, tecla: Tecla) {
    let osd = match tecla {
        Tecla::Volumen(sentido) => {
            volumen(sentido * i32::from(state.pasos.volumen));
            None
        }
        Tecla::Silenciar => {
            silenciar("@DEFAULT_AUDIO_SINK@");
            None
        }
        Tecla::SilenciarMicro => {
            silenciar("@DEFAULT_AUDIO_SOURCE@");
            None
        }
        Tecla::Brillo(sentido) => Some(brillo(state, sentido * i32::from(state.pasos.brillo))),
        Tecla::BrilloTeclado(paso) => Some(brillo_teclado(state, paso)),
        Tecla::AlternarBrilloTeclado => Some(alternar_brillo_teclado(state)),
        Tecla::Touchpad => Some(touchpad(state)),
        Tecla::Camara(estado) => Some(camara(estado)),
        Tecla::FnLock(estado) => Some(fn_lock(estado)),
        Tecla::Reproduccion(orden) => {
            // En un hilo: buscar el reproductor son varias llamadas a busctl
            // y el bucle del compositor no puede esperarlas.
            std::thread::spawn(move || {
                if let Some(s) = bookos_shell::medios::Sonando::leer() {
                    s.ejecutar(orden);
                }
            });
            None
        }
    };
    if let Some(osd) = osd {
        avisar(state, osd);
    }
    state.needs_redraw = true;
}

/// Construye el aviso OSD de `Fn lock` activado, desactivado o genérico.
// añadido en la 0.2.3
fn fn_lock(estado: Option<bool>) -> (&'static str, Option<u8>, Option<String>) {
    let (icono, texto) = match estado {
        Some(true) => (
            "teclado",
            bookos_shell::t("Fn lock activado", "Fn lock on"),
        ),
        Some(false) => (
            "teclado-desactivado",
            bookos_shell::t("Fn lock desactivado", "Fn lock off"),
        ),
        None => ("teclado", "Fn lock"),
    };
    (icono, None, Some(texto.into()))
}

/// Sigue subiendo o bajando volumen o brillo mientras se mantenga la tecla.
///
/// El compositor se queda estas teclas, así que nadie las repetía: mantener
/// pulsado daba un solo paso. Empieza tras el retardo de repetición del
/// teclado, como cualquier tecla, y la corta la siguiente pulsación o suelta
/// (`input::tecla`).
// 0.1.0
pub fn repetir_al_mantener(state: &mut BookosComp, tecla: Tecla) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    /// Diez repeticiones por segundo y no el ritmo del teclado (25 por
    /// defecto): con él, el paso de mantener tendría que ser de décimas para
    /// que diera tiempo a soltar donde se quiere.
    const CADA: std::time::Duration = std::time::Duration::from_millis(100);
    if !matches!(tecla, Tecla::Volumen(_) | Tecla::Brillo(_)) {
        return;
    }
    let espera = std::time::Duration::from_millis(state.teclado_repeticion.0.into());
    let token =
        state
            .loop_handle
            .insert_source(Timer::from_duration(espera), move |_, _, state| {
                match tecla {
                    Tecla::Volumen(sentido) => {
                        volumen(sentido * i32::from(state.pasos.volumen_mantener));
                    }
                    Tecla::Brillo(sentido) => {
                        let osd = brillo(state, sentido * i32::from(state.pasos.brillo_mantener));
                        avisar(state, osd);
                    }
                    _ => return TimeoutAction::Drop,
                }
                TimeoutAction::ToDuration(CADA)
            });
    match token {
        Ok(token) => state.repeticion_multimedia = Some(token),
        Err(err) => tracing::warn!("sin repetición de volumen y brillo: {err}"),
    }
}

/// Enseña el aviso y programa su salida.
// 0.1.0
pub(crate) fn avisar(
    state: &mut BookosComp,
    (icono, nivel, texto): (&'static str, Option<u8>, Option<String>),
) {
    if let Some(shell) = state.shell.as_mut() {
        shell.mostrar_osd(icono, nivel, texto);
        despertar_para_la_salida(state);
    }
    state.needs_redraw = true;
}

/// El nombre con que el driver `samsung-galaxybook` registra la tapa de la
/// cámara como dispositivo de entrada.
const TAPA_CAMARA: &str = "Samsung Galaxy Book Camera Lens Cover";

/// Enseña el aviso de la cámara cuando se bloquea o desbloquea con su tecla.
///
/// Si el servicio privilegiado `org.bookos.Camara` está instalado (el que
/// ejecuta el bloqueo hardware real al pulsar Fn+F11), se escucha su señal
/// `EstadoCambiado(bloqueada)` para mostrar el estado hardware autorizado y
/// refrescar el indicador de privacidad. Si no está instalado, cae al
/// interruptor `SW_CAMERA_LENS_COVER` de `samsung-galaxybook` por evdev.
// 0.1.0
// modificado -- lee el estado real de `org.bookos.Camara` cuando está disponible
pub fn vigilar_tapa_camara(state: &mut BookosComp) {
    if let Ok(conexion) = zbus::blocking::Connection::system()
        && servicio_camara_instalado(&conexion)
    {
        if vigilar_tapa_camara_dbus(state, conexion) {
            return;
        }
    }
    vigilar_tapa_camara_evdev(state);
}

fn servicio_camara_instalado(conexion: &zbus::blocking::Connection) -> bool {
    let tiene_dueno = zbus::names::BusName::try_from("org.bookos.Camara")
        .ok()
        .and_then(|nombre| {
            zbus::blocking::fdo::DBusProxy::new(conexion)
                .ok()
                .and_then(|dbus| dbus.name_has_owner(nombre).ok())
        })
        .unwrap_or(false);
    tiene_dueno
        || std::path::Path::new("/run/bookos-camara/estado").exists()
        || std::path::Path::new("/etc/systemd/system/bookos-camara.service").exists()
}

fn vigilar_tapa_camara_dbus(
    state: &mut BookosComp,
    conexion: zbus::blocking::Connection,
) -> bool {
    use smithay::reexports::calloop::channel;

    let (emisor, receptor) = channel::channel::<bool>();
    let registrado = state
        .loop_handle
        .insert_source(receptor, |evento, _, state| {
            if let channel::Event::Msg(activa) = evento {
                avisar(state, camara(Some(activa)));
                crate::backend::actualizar_privacidad(state);
            }
        });
    if let Err(err) = registrado {
        tracing::warn!("sin aviso de la cámara por D-Bus: {err}");
        return false;
    }

    let lanzado = std::thread::Builder::new()
        .name("bookos-camara-estado".into())
        .spawn(move || {
            let Ok(dbus) = zbus::blocking::fdo::DBusProxy::new(&conexion) else {
                return;
            };
            let Ok(regla) = zbus::MatchRule::builder()
                .msg_type(zbus::message::Type::Signal)
                .interface("org.bookos.Camara")
                .and_then(|b| b.member("EstadoCambiado"))
                .and_then(|b| b.path("/org/bookos/Camara"))
                .map(|b| b.build())
            else {
                return;
            };
            if let Err(err) = dbus.add_match_rule(regla.into()) {
                tracing::warn!("no se pudo suscribir a org.bookos.Camara: {err}");
                return;
            }
            for mensaje in zbus::blocking::MessageIterator::from(&conexion) {
                let Ok(msg) = mensaje else {
                    break;
                };
                if msg.message_type() != zbus::message::Type::Signal {
                    continue;
                }
                let header = msg.header();
                if header.interface().map(|i| i.as_str()) != Some("org.bookos.Camara")
                    || header.member().map(|m| m.as_str()) != Some("EstadoCambiado")
                    || header.path().map(|p| p.as_str()) != Some("/org/bookos/Camara")
                {
                    continue;
                }
                if let Ok(bloqueada) = msg.body().deserialize::<bool>()
                    && emisor.send(!bloqueada).is_err()
                {
                    return;
                }
            }
        });
    if let Err(err) = lanzado {
        tracing::warn!("sin hilo de estado de cámara: {err}");
        return false;
    }
    true
}

/// Respaldo por evdev cuando `org.bookos.Camara` no está instalado: en el Galaxy
/// Book, Fn+F11 manda `SW_CAMERA_LENS_COVER` (tipo 5, código 9) en lugar de una
/// tecla, y libinput no reenvía ese interruptor, así que se abre el nodo con
/// permiso de `session/70-bookos-camara.rules`.
fn vigilar_tapa_camara_evdev(state: &mut BookosComp) {
    use smithay::reexports::calloop::generic::Generic;
    use smithay::reexports::calloop::{Interest, Mode, PostAction};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let Some(nodo) = buscar_evento(TAPA_CAMARA) else {
        return;
    };
    let fichero = match std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(smithay::reexports::rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(&nodo)
    {
        Ok(f) => f,
        Err(err) => {
            tracing::warn!(
                ?nodo,
                "sin aviso de la cámara (¿falta la regla de udev?): {err}"
            );
            return;
        }
    };
    let registrado = state.loop_handle.insert_source(
        Generic::new(fichero, Interest::READ, Mode::Level),
        |_, fichero, state| {
            let mut buf = [0u8; EVENTO * 16];
            loop {
                let n = match (&**fichero).read(&mut buf) {
                    Ok(0) => return Ok(PostAction::Remove),
                    Ok(n) => n,
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        return Ok(PostAction::Continue);
                    }
                    // Desenchufado o revocado: se deja de escuchar, sin tumbar
                    // el bucle.
                    Err(err) => {
                        tracing::warn!("se dejó de oír la tapa de la cámara: {err}");
                        return Ok(PostAction::Remove);
                    }
                };
                for evento in buf[..n].as_chunks::<EVENTO>().0 {
                    if let Some(activa) = camara_activa(evento) {
                        avisar(state, camara(Some(activa)));
                    }
                }
            }
        },
    );
    if let Err(err) = registrado {
        tracing::warn!("sin aviso de la cámara: {err}");
    }
}

/// Lo que mide un `struct input_event` en 64 bits: 16 bytes de tiempo, y
/// después tipo, código y valor.
const EVENTO: usize = 24;

/// Si el evento es el interruptor de la tapa, dice si la cámara queda activa.
// 0.1.0
fn camara_activa(evento: &[u8; EVENTO]) -> Option<bool> {
    const EV_SW: u16 = 5;
    const SW_CAMERA_LENS_COVER: u16 = 9;
    let tipo = u16::from_ne_bytes([evento[16], evento[17]]);
    let codigo = u16::from_ne_bytes([evento[18], evento[19]]);
    let valor = i32::from_ne_bytes([evento[20], evento[21], evento[22], evento[23]]);
    // Tapa puesta (1) es cámara desactivada.
    (tipo == EV_SW && codigo == SW_CAMERA_LENS_COVER).then_some(valor == 0)
}

/// El `/dev/input/eventN` del dispositivo de entrada con ese nombre.
// 0.1.0
fn buscar_evento(nombre: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir("/sys/class/input")
        .ok()?
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("event"))
        .find(|e| {
            std::fs::read_to_string(e.path().join("device/name")).is_ok_and(|n| n.trim() == nombre)
        })
        .map(|e| std::path::Path::new("/dev/input").join(e.file_name()))
}

/// Enseña el aviso de la luz del teclado cuando la cambia el **firmware**.
///
/// En el Galaxy Book, Fn+F9 no llega como tecla: lo atiende el driver
/// `samsung-galaxybook`, cambia el LED él solo y avisa por
/// `brightness_hw_changed`, que da «No hay datos» hasta el primer cambio. Sin
/// esto la luz cambiaba sin ningún aviso en pantalla.
///
/// Un hilo que duerme en `poll(POLLPRI)`, que es como sysfs notifica un
/// atributo, y no un temporizador que relea el fichero: no despierta la CPU
/// hasta que alguien pulsa la tecla.
///
/// El mismo `poll` escucha los uevents de `leds`: si el driver se recarga
/// (`modprobe -r` al reinstalar el módulo), el LED nace de nuevo y el fichero
/// abierto queda apuntando al nodo viejo, que ya no notifica nunca. Pasó así:
/// tras una recarga a las 05:26 el hilo seguía dormido en el nodo muerto y
/// Fn+F9 dejó de enseñar el aviso.
#[cfg(feature = "udev")]
// 0.1.0
// modified 0.1.1 -- reabre la luz del teclado si se recarga el driver
pub fn vigilar_luz_teclado(state: &mut BookosComp) {
    use smithay::reexports::calloop::channel;
    let Some((dispositivo, _, maximo)) = bookos_shell::brillo_teclado_actual() else {
        return;
    };
    let ruta = std::path::Path::new("/sys/class/leds")
        .join(&dispositivo)
        .join("brightness_hw_changed");
    // Solo lo tienen los LED que el hardware puede cambiar por su cuenta.
    let Ok(fichero) = std::fs::File::open(&ruta) else {
        return;
    };
    // El hilo compara los uevents con este nombre; el original se lo queda el
    // receptor del bucle principal.
    let nombre = dispositivo.clone();
    let (emisor, receptor) = channel::channel::<u32>();
    let registrado = state
        .loop_handle
        .insert_source(receptor, move |evento, _, state| {
            let channel::Event::Msg(nivel) = evento else {
                return;
            };
            // Para el brillo automático cuenta como un cambio a mano, igual que la
            // tecla: si no, lo deshacería en la siguiente lectura del sensor.
            crate::brillo_auto::tecla_teclado(state, &dispositivo, nivel);
            let porciento = (nivel * 100 / maximo.max(1)).min(100) as u8;
            avisar(state, ("teclado", Some(porciento), None));
        });
    if let Err(err) = registrado {
        tracing::warn!("sin aviso de la luz del teclado: {err}");
        return;
    }
    let lanzado = std::thread::Builder::new()
        .name("bookos-luz-teclado".into())
        .spawn(move || {
            use smithay::reexports::rustix::event::{PollFd, PollFlags, poll};
            use smithay::reexports::udev::{EventType, MonitorBuilder};
            let monitor = MonitorBuilder::new()
                .and_then(|m| m.match_subsystem("leds"))
                .and_then(|m| m.listen());
            let monitor = match monitor {
                Ok(monitor) => monitor,
                Err(err) => {
                    tracing::warn!("sin aviso de la luz del teclado: {err}");
                    return;
                }
            };
            let mut fichero = fichero;
            let leer = |fichero: &std::fs::File| {
                let mut buf = [0u8; 16];
                let n = smithay::reexports::rustix::io::pread(fichero, &mut buf, 0).ok()?;
                std::str::from_utf8(&buf[..n])
                    .ok()?
                    .trim()
                    .parse::<u32>()
                    .ok()
            };
            // sysfs exige una lectura antes del primer `poll`, o vuelve en
            // seguida; antes del primer cambio falla con ENODATA y da igual.
            let _ = leer(&fichero);
            loop {
                let mut fds = [
                    PollFd::new(&fichero, PollFlags::PRI | PollFlags::ERR),
                    PollFd::new(&monitor, PollFlags::IN),
                ];
                if poll(&mut fds, None).is_err() {
                    return;
                }
                let (luz, uevent) = (!fds[0].revents().is_empty(), !fds[1].revents().is_empty());
                if uevent {
                    // `count` y no `any`: hay que vaciar la cola entera, o lo
                    // que quede sin leer vuelve a despertar el `poll`.
                    let renacido = monitor
                        .iter()
                        .filter(|evento| {
                            evento.event_type() == EventType::Add
                                && evento.sysname() == nombre.as_str()
                        })
                        .count();
                    if renacido > 0 {
                        match std::fs::File::open(&ruta) {
                            Ok(nuevo) => {
                                fichero = nuevo;
                                let _ = leer(&fichero);
                                tracing::info!("luz del teclado reabierta tras recargar el driver");
                            }
                            Err(err) => {
                                tracing::warn!("no se pudo reabrir la luz del teclado: {err}")
                            }
                        }
                    }
                }
                if luz
                    && let Some(nivel) = leer(&fichero)
                    && emisor.send(nivel).is_err()
                {
                    // El compositor se ha ido: no hay a quién avisar.
                    return;
                }
            }
        });
    if let Err(err) = lanzado {
        tracing::warn!("sin aviso de la luz del teclado: {err}");
    }
}

/// Programa **un** despertar para cuando el aviso empiece a irse.
///
/// Sin esto, el compositor se duerme con el OSD en pantalla y no vuelve a
/// dibujar: el aviso se quedaría puesto hasta que otra cosa provocara un
/// frame. Con esto es un solo despertar, no un temporizador que repita.
// 0.1.0
fn despertar_para_la_salida(state: &mut BookosComp) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let Some(queda) = state.shell.as_ref().and_then(|s| s.osd_queda()) else {
        return;
    };
    let hasta_la_salida = queda.saturating_sub(bookos_shell::osd::SALIDA);
    let result =
        state
            .loop_handle
            .insert_source(Timer::from_duration(hasta_la_salida), |_, _, state| {
                state.needs_redraw = true;
                TimeoutAction::Drop
            });
    if let Err(err) = result {
        tracing::error!("no se pudo programar la salida del aviso: {err}");
    }
}

/// Sube o baja el volumen y devuelve cómo ha quedado.
///
/// Se lee **antes** de escribir en vez de llevar la cuenta aquí: el volumen lo
/// puede haber cambiado otro programa, y sumarle el paso a un número viejo da
/// saltos raros.
// 0.1.0
fn volumen(paso: i32) {
    bookos_system::request(bookos_system::Operation::VolumeStep { step: paso });
}

// 0.1.0
fn silenciar(destino: &str) {
    bookos_system::request(bookos_system::Operation::Mute {
        target: destino.into(),
        muted: None,
    });
}

// 0.1.0
pub fn recibir_sistema(state: &mut BookosComp) {
    use bookos_system::Operation;
    let mut mostro_osd = false;
    let mut hubo_paso_volumen = false;
    let mut algun_paso_ok = false;
    while let Some((operation, result)) = bookos_system::take_feedback() {
        if matches!(operation, Operation::VolumeStep { .. }) {
            hubo_paso_volumen = true;
            if result.is_ok() {
                algun_paso_ok = true;
            }
        }
        let osd = match result {
            Err(e) => Some(("sin-red", None, Some(e))),
            Ok(()) => match operation {
                Operation::VolumeStep { .. }
                | Operation::Volume { .. }
                | Operation::Mute { .. } => {
                    let input = matches!(&operation,Operation::Mute{target,..}|Operation::Volume{target,..} if target=="input"||target=="@DEFAULT_AUDIO_SOURCE@");
                    bookos_system::volume(input).map(|(level, muted)| {
                        (
                            if input {
                                if muted { "micro-silencio" } else { "micro" }
                            } else {
                                icono_volumen(level, muted)
                            },
                            Some(if muted { 0 } else { level }),
                            None,
                        )
                    })
                }
                _ => None,
            },
        };
        if let (Some(shell), Some((icon, level, text))) = (state.shell.as_mut(), osd) {
            shell.mostrar_osd(icon, level, text);
            mostro_osd = true;
        }
    }
    if state.chasquido.confirmar_lote(
        hubo_paso_volumen,
        algun_paso_ok,
        bookos_system::paso_volumen_pendiente(),
    ) {
        chasquido(state);
    }
    // El volumen que cambia sin pasar por aquí: el gesto de unos auriculares
    // Bluetooth (AVRCP lo lleva hasta PipeWire), u otra aplicación. Antes no
    // salía nada, como si no hubiera cambiado.
    let ahora = bookos_system::volume(false);
    let anterior = std::mem::replace(&mut state.volumen_visto, ahora);
    // Solo en las tarjetas con deslizador de volumen no: el deslizador ya mueve
    // el volumen y el aviso saldría encima de lo que se está tocando. Otras
    // tarjetas (Bluetooth, notificaciones, buscador…) sí enseñan el OSD si
    // cambian el volumen desde los auriculares. Tampoco la primera lectura, que
    // no es un cambio.
    let emergente = state.shell.as_ref().and_then(|s| s.emergente_nombre());
    if !mostro_osd
        && !ocultar_osd_volumen_externo(emergente)
        && let (Some(antes), Some((nivel, silenciado))) = (anterior, ahora)
        && antes != (nivel, silenciado)
        && let Some(shell) = state.shell.as_mut()
    {
        shell.mostrar_osd(
            icono_volumen(nivel, silenciado),
            Some(if silenciado { 0 } else { nivel }),
            None,
        );
        mostro_osd = true;
    }
    if mostro_osd {
        despertar_para_la_salida(state);
    }
}

/// El sonido de KDE al cambiar el volumen: se oye a qué nivel ha quedado.
///
/// Suena aquí y no en `bookos-system` porque es el compositor quien lee
/// `panel.conf`. Suena tras aplicar el paso, no al pulsar: antes sonaría al
/// volumen viejo. Los pasos seguidos llegan ya sumados en uno.
// 0.1.0
fn chasquido(state: &mut BookosComp) {
    if !state.sonido_volumen {
        return;
    }
    sonar(state, "audio-volume-change");
}

/// Cuándo le toca sonar al volumen cuando se mueve con su tecla.
///
/// Suena al **soltar** (o al confirmarse el último paso aún en vuelo), una sola
/// vez, y no con un temporizador fijo que pudiera caducar antes de que
/// PipeWire/`bookos-system` respondieran y provocar un segundo chasquido.
#[derive(Debug, Default)]
pub struct Chasquido {
    estado: EstadoChasquido,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum EstadoChasquido {
    /// Nadie tiene la tecla ni pasos en vuelo: un paso externo suena al momento.
    #[default]
    Libre,
    /// Tecla de volumen pulsada; `confirmado` recuerda si algún paso terminó con éxito.
    Retenido { confirmado: bool },
    /// Tecla soltada con al menos un `VolumeStep` aún en vuelo; sonará al cerrarse el último.
    Esperando { confirmado: bool },
}

impl Chasquido {
    fn retener(&mut self) {
        self.estado = match self.estado {
            EstadoChasquido::Libre => EstadoChasquido::Retenido { confirmado: false },
            EstadoChasquido::Retenido { confirmado }
            | EstadoChasquido::Esperando { confirmado } => {
                EstadoChasquido::Retenido { confirmado }
            }
        };
    }

    fn soltar(&mut self, hay_pendiente: bool) -> bool {
        match self.estado {
            EstadoChasquido::Libre | EstadoChasquido::Esperando { .. } => false,
            EstadoChasquido::Retenido { confirmado } => {
                if hay_pendiente {
                    self.estado = EstadoChasquido::Esperando { confirmado };
                    false
                } else {
                    self.estado = EstadoChasquido::Libre;
                    confirmado
                }
            }
        }
    }

    fn confirmar_lote(&mut self, hubo_paso: bool, alguno_ok: bool, hay_pendiente: bool) -> bool {
        if !hubo_paso {
            return false;
        }
        match self.estado {
            EstadoChasquido::Retenido { confirmado } => {
                self.estado = EstadoChasquido::Retenido {
                    confirmado: confirmado || alguno_ok,
                };
                false
            }
            EstadoChasquido::Esperando { confirmado } => {
                let confirmado = confirmado || alguno_ok;
                if hay_pendiente {
                    self.estado = EstadoChasquido::Esperando { confirmado };
                    false
                } else {
                    self.estado = EstadoChasquido::Libre;
                    confirmado
                }
            }
            EstadoChasquido::Libre => {
                if !alguno_ok {
                    false
                } else if hay_pendiente {
                    self.estado = EstadoChasquido::Esperando { confirmado: true };
                    false
                } else {
                    true
                }
            }
        }
    }
}

/// Se pulsó una tecla de volumen.
// 0.1.0
pub fn retener_chasquido(state: &mut BookosComp) {
    state.chasquido.retener();
}

/// Se soltó la tecla: suena en cuanto haya acabado el último paso en cola.
// 0.1.0
// modificado en la 0.2.3 -- sin temporizador de 60 ms que provocaba doble chasquido bajo carga
pub fn soltar_chasquido(state: &mut BookosComp) {
    if state
        .chasquido
        .soltar(bookos_system::paso_volumen_pendiente())
    {
        chasquido(state);
    }
}

/// Un sonido de los que acompañan un gesto (bloquear, desbloquear, capturar,
/// iniciar sesión), si `sonidos_interfaz` está puesto.
// 0.1.0
pub fn sonar_interfaz(state: &mut BookosComp, nombre: &str) {
    if state.sonidos_interfaz {
        sonar(state, nombre);
    }
}

/// Dónde está el sonido de un evento: en el tema de BookOS y, si no lo tiene,
/// en el de freedesktop, que es de quien hereda (ver su `index.theme`).
///
/// Va a mano y no por libcanberra porque aquí no se enlaza contra ella y
/// `canberra-gtk-play` tarda en arrancar más que `pw-play`. Antes la ruta de
/// freedesktop estaba escrita tal cual, y con el tema de BookOS instalado el
/// volumen y el cargador seguían sonando con los de serie.
// 0.1.0
fn ruta_sonido(nombre: &str) -> Option<std::path::PathBuf> {
    let mut bases = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        bases.push(std::path::PathBuf::from(home).join(".local/share/sounds"));
    }
    bases.push("/usr/local/share/sounds".into());
    bases.push("/usr/share/sounds".into());
    ["bookos", "freedesktop"].into_iter().find_map(|tema| {
        bases.iter().find_map(|base| {
            ["oga", "ogg", "wav"]
                .into_iter()
                .map(|ext| {
                    base.join(tema)
                        .join("stereo")
                        .join(format!("{nombre}.{ext}"))
                })
                .find(|ruta| ruta.is_file())
        })
    })
}

/// Toca un sonido del tema sin esperar a que acabe.
// 0.1.0
pub fn sonar(state: &mut BookosComp, nombre: &str) {
    state
        .hijos
        .retain_mut(|hijo| !matches!(hijo.try_wait(), Ok(Some(_))));
    let Some(ruta) = ruta_sonido(nombre) else {
        tracing::warn!(nombre, "sin sonido: no está en ningún tema");
        return;
    };
    // modificado en la 0.2.0 -- conserva la medida del arranque antes de plantear un flujo propio.
    let desde = std::time::Instant::now();
    let resultado = std::process::Command::new("pw-play")
        .arg(ruta)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    tracing::debug!(
        nombre,
        arranque_ms = desde.elapsed().as_secs_f64() * 1000.0,
        "arranque del sonido de interfaz"
    );
    match resultado {
        Ok(hijo) => state.hijos.push(hijo),
        Err(err) => tracing::warn!(nombre, "sin sonido: {err}"),
    }
}

/// Suena y avisa al conectar o desconectar el cargador.
///
/// Se llama con cada aviso de udev de `power_supply`, que llegan en ráfagas
/// (el adaptador y la batería por separado, y luego cada cambio de
/// porcentaje): por eso se compara con lo último visto y no se avisa por
/// evento. Se mira el estado de la batería y no solo el del adaptador porque
/// es lo que ya usa el widget del panel, y así los dos nunca se contradicen.
// 0.1.0
// modificado en la 0.2.0 -- en el idioma de la sesión, como el resto del shell
pub fn cargador(state: &mut BookosComp) {
    use bookos_shell::t;
    let Some((enchufado, porciento)) = bookos_shell::cargador() else {
        return;
    };
    if state.enchufado.replace(enchufado) == Some(enchufado) {
        return;
    }
    let (resumen, cuerpo, sonido) = if enchufado {
        (
            t("Cargador conectado", "Charger connected"),
            format!("{porciento} % · {}", t("cargando", "charging")),
            "power-plug",
        )
    } else {
        (
            t("Cargador desconectado", "Charger disconnected"),
            format!("{porciento} % {}", t("de batería", "battery")),
            "power-unplug",
        )
    };
    tracing::info!(enchufado, porciento, "cambio de alimentación");
    sonar(state, sonido);
    let Some(shell) = state.shell.as_mut() else {
        return;
    };
    let mut notificacion = bookos_shell::notificaciones::Notificacion::nueva(
        0,
        "BookOS".into(),
        resumen.into(),
        cuerpo,
        "",
        false,
    );
    // El del panel y no uno del tema, para que el aviso y la barra se vean
    // iguales. Si la batería desapareció entre las dos lecturas se queda el
    // genérico de notificaciones que ya puso `nueva`.
    if let Some(icono) = bookos_shell::icono_cargador() {
        notificacion.icono = Some(icono);
    }
    shell.notificar(notificacion, 3000);
    state.needs_redraw = true;
}

/// Recoge cada segundo lo que el hilo del centro de control ha leído de MPRIS
/// y repinta si ha cambiado: canción, carátula, avance, pausa.
///
/// Se mira en cada fotograma si hace falta, y no al abrir la tarjeta, porque
/// hay muchos caminos para abrirla (clic, atajo, cambio desde otra tarjeta) y
/// todos acaban pintando. El temporizador se suelta solo al cerrarla: con el
/// centro cerrado no hay nada despertando cada segundo.
// 0.1.0
pub fn vigilar_centro(state: &mut BookosComp) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    const CADA: std::time::Duration = std::time::Duration::from_secs(1);
    let abierto = |state: &BookosComp| {
        state.shell.as_ref().and_then(|s| s.emergente_nombre()) == Some("centro")
    };
    if state.tick_centro.is_some() || !abierto(state) {
        return;
    }
    let token = state
        .loop_handle
        .insert_source(Timer::from_duration(CADA), move |_, _, state| {
            if !abierto(state) {
                state.tick_centro = None;
                return TimeoutAction::Drop;
            }
            if state.shell.as_mut().is_some_and(|s| s.refresh_emergente()) {
                state.needs_redraw = true;
            }
            TimeoutAction::ToDuration(CADA)
        });
    match token {
        Ok(token) => state.tick_centro = Some(token),
        Err(err) => tracing::warn!("sin segundero para el centro de control: {err}"),
    }
}

// 0.1.0
fn icono_volumen(nivel: u8, silenciado: bool) -> &'static str {
    match (silenciado, nivel) {
        (true, _) | (_, 0) => "volumen-silencio",
        (_, n) if n < 40 => "volumen-bajo",
        (_, n) if n < 75 => "volumen-medio",
        _ => "volumen-alto",
    }
}

/// Sube o baja el brillo de la pantalla por logind, que es quien tiene el
/// permiso: `/sys/class/backlight/*/brightness` es de root.
// 0.1.0
// modificado en la 0.2.0 -- el cambio va por poner_brillo, compartido con el buscador
fn brillo(state: &mut BookosComp, paso: i32) -> (&'static str, Option<u8>, Option<String>) {
    let Some(actual) = crate::brillo_auto::partida_tecla(state) else {
        return (
            "brillo",
            None,
            Some(
                bookos_shell::t(
                    "Brillo de pantalla no disponible",
                    "Screen brightness unavailable",
                )
                .into(),
            ),
        );
    };
    poner_brillo(state, (actual as i32 + paso).clamp(5, 100) as u8)
}

/// Pone el brillo en `nivel` %, como si se hubiera llegado con las teclas: el
/// brillo automático lo toma por un ajuste a mano. Lo usan las teclas y el
/// buscador («brillo 30»).
// añadido en la 0.2.0
pub fn poner_brillo(
    state: &mut BookosComp,
    nivel: u8,
) -> (&'static str, Option<u8>, Option<String>) {
    let nuevo = nivel.clamp(5, 100);
    let Some((dispositivo, maximo)) = bookos_shell::backlight() else {
        return (
            "brillo",
            None,
            Some(
                bookos_shell::t(
                    "Brillo de pantalla no disponible",
                    "Screen brightness unavailable",
                )
                .into(),
            ),
        );
    };
    let crudo = (maximo as f64 * nuevo as f64 / 100.0).round() as u32;
    bookos_shell::retroiluminacion::solicitar("backlight", &dispositivo, crudo);
    crate::brillo_auto::tecla(state, nuevo);
    ("brillo", Some(nuevo), None)
}

/// El teclado tiene su propia retroiluminación, con niveles enteros (0..max) y
/// no un tanto por ciento: en este portátil son cuatro pasos.
// 0.1.0
fn brillo_teclado(state: &mut BookosComp, paso: i32) -> (&'static str, Option<u8>, Option<String>) {
    let Some((dispositivo, actual, maximo)) = bookos_shell::brillo_teclado_actual() else {
        return (
            "teclado",
            None,
            Some(bookos_shell::t("Sin luz de teclado", "No keyboard backlight").into()),
        );
    };
    let actual = crate::brillo_auto::partida_tecla_teclado(state, &dispositivo, actual);
    let nuevo = (i64::from(actual) + i64::from(paso)).clamp(0, i64::from(maximo)) as u32;
    bookos_shell::retroiluminacion::solicitar("leds", &dispositivo, nuevo);
    crate::brillo_auto::tecla_teclado(state, &dispositivo, nuevo);
    // El nivel se enseña en tanto por ciento para que la barra diga algo: con
    // cuatro pasos, "1 de 3" no se lee de un vistazo.
    let porciento = (u64::from(nuevo) * 100 / u64::from(maximo.max(1))) as u8;
    ("teclado", Some(porciento), None)
}

// 0.1.0
fn alternar_brillo_teclado(state: &mut BookosComp) -> (&'static str, Option<u8>, Option<String>) {
    let Some((dispositivo, actual, maximo)) = bookos_shell::brillo_teclado_actual() else {
        return (
            "teclado",
            None,
            Some(bookos_shell::t("Sin luz de teclado", "No keyboard backlight").into()),
        );
    };
    let actual = crate::brillo_auto::partida_tecla_teclado(state, &dispositivo, actual);
    let nuevo = if actual == 0 { 1.min(maximo) } else { 0 };
    bookos_shell::retroiluminacion::solicitar("leds", &dispositivo, nuevo);
    crate::brillo_auto::tecla_teclado(state, &dispositivo, nuevo);
    let porciento = (u64::from(nuevo) * 100 / u64::from(maximo.max(1))) as u8;
    ("teclado", Some(porciento), None)
}

// 0.1.0
fn camara(estado: Option<bool>) -> (&'static str, Option<u8>, Option<String>) {
    let (icono, texto) = match estado {
        Some(true) => ("camara", bookos_shell::t("Cámara activada", "Camera on")),
        Some(false) => (
            "camara-desactivado",
            bookos_shell::t("Cámara desactivada", "Camera off"),
        ),
        None => ("camara", bookos_shell::t("Cámara", "Camera")),
    };
    // Icono propio: `camera-web` es del tema del sistema y en esta máquina no
    // resolvía a nada, así que el aviso salía sin dibujo.
    (icono, None, Some(texto.into()))
}

/// Enciende y apaga el touchpad. El cambio se guarda en el estado para que los
/// dispositivos que aparezcan después —tras un cambio de TTY— nazcan igual.
// 0.1.0
fn touchpad(state: &mut BookosComp) -> (&'static str, Option<u8>, Option<String>) {
    state.touchpad_activo = !state.touchpad_activo;
    // A los que ya están abiertos hay que decírselo ahora: `DeviceAdded` solo
    // llega con los que aparecen, y el touchpad del portátil apareció al
    // arrancar. El cierre lo pone el backend de sesión real; anidado no hay
    // libinput y no hay nada que aplicar.
    if let Some(aplicar) = state.aplicar_touchpad.as_ref() {
        aplicar(state.touchpad_activo);
    }
    let (icono, texto) = if state.touchpad_activo {
        (
            "touchpad",
            bookos_shell::t("Touchpad activado", "Touchpad on"),
        )
    } else {
        (
            "touchpad-desactivado",
            bookos_shell::t("Touchpad desactivado", "Touchpad off"),
        )
    };
    (icono, None, Some(texto.into()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    /// Los bytes tal cual los dio `hexdump -C /dev/input/event3` en el Book5 Pro
    /// al pulsar Fn+F11 dos veces: bloquear, un `SYN_REPORT` y desbloquear.
    #[test]
    fn la_tapa_de_la_camara_se_lee_como_la_manda_el_driver() {
        let volcado: [u8; 96] = [
            0xcd, 0xb2, 0xbb, 0x6a, 0, 0, 0, 0, 0x74, 0xed, 0x0b, 0, 0, 0, 0, 0, //
            0x05, 0, 0x09, 0, 0x01, 0, 0, 0, 0xcd, 0xb2, 0xbb, 0x6a, 0, 0, 0, 0, //
            0x74, 0xed, 0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, //
            0xce, 0xb2, 0xbb, 0x6a, 0, 0, 0, 0, 0xbd, 0x42, 0x0c, 0, 0, 0, 0, 0, //
            0x05, 0, 0x09, 0, 0, 0, 0, 0, 0xce, 0xb2, 0xbb, 0x6a, 0, 0, 0, 0, //
            0xbd, 0x42, 0x0c, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let lecturas: Vec<_> = volcado
            .as_chunks::<EVENTO>()
            .0
            .iter()
            .map(camara_activa)
            .collect();
        assert_eq!(lecturas, [Some(false), None, Some(true), None]);
    }

    #[test]
    fn toque_lento_en_bookos_system_suena_una_sola_vez() {
        let mut c = Chasquido::default();
        c.retener();
        // Al soltar, bookos-system todavía está ejecutando el paso.
        assert!(!c.soltar(true));
        // Al confirmarse el último paso pendiente, suena una única vez.
        assert!(c.confirmar_lote(true, true, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
        assert!(!c.confirmar_lote(false, false, false));
    }

    #[test]
    fn toque_ya_confirmado_antes_de_soltar_suena_al_soltar() {
        let mut c = Chasquido::default();
        c.retener();
        assert!(!c.confirmar_lote(true, true, false));
        assert!(c.soltar(false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
    }

    #[test]
    fn mantener_y_soltar_con_dos_pasos_en_vuelo_suena_solo_al_ultimo() {
        let mut c = Chasquido::default();
        c.retener();
        assert!(!c.confirmar_lote(true, true, true));
        assert!(!c.soltar(true));
        assert!(!c.confirmar_lote(true, true, true));
        assert!(c.confirmar_lote(true, true, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
    }

    #[test]
    fn doble_toque_solapado_produce_un_unico_chasquido() {
        let mut c = Chasquido::default();
        c.retener();
        assert!(!c.soltar(true));
        c.retener();
        assert!(!c.confirmar_lote(true, true, true));
        assert!(!c.soltar(true));
        assert!(c.confirmar_lote(true, true, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
    }

    #[test]
    fn paso_fallido_vuelve_a_libre_sin_sonar() {
        let mut c = Chasquido::default();
        c.retener();
        assert!(!c.soltar(true));
        assert!(!c.confirmar_lote(true, false, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
    }

    #[test]
    fn lote_libre_suena_una_sola_vez() {
        let mut c = Chasquido::default();
        assert!(c.confirmar_lote(true, true, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
        assert!(!c.confirmar_lote(true, true, true));
        assert!(c.confirmar_lote(true, true, false));
        assert_eq!(c.estado, EstadoChasquido::Libre);
    }

    #[test]
    fn resuelve_fn_lock_y_forma_avisos() {
        assert_eq!(resolver(XF86_FN_ESC), Some(Tecla::FnLock(None)));
        assert_eq!(resolver(XF86_FN_LOCK_ON), Some(Tecla::FnLock(Some(true))));
        assert_eq!(resolver(XF86_FN_LOCK_OFF), Some(Tecla::FnLock(Some(false))));
        assert_eq!(fn_lock(None).0, "teclado");
        assert_eq!(fn_lock(Some(true)).0, "teclado");
        assert_eq!(fn_lock(Some(false)).0, "teclado-desactivado");
    }

    fn empujar_nla(dst: &mut Vec<u8>, tipo: u16, payload: &[u8]) {
        let len = (4 + payload.len()) as u16;
        dst.extend_from_slice(&len.to_ne_bytes());
        dst.extend_from_slice(&tipo.to_ne_bytes());
        dst.extend_from_slice(payload);
        let pad = (4 - (dst.len() % 4)) % 4;
        dst.extend(std::iter::repeat_n(0u8, pad));
    }

    #[test]
    fn extrae_grupo_multicast_acpi_de_respuesta_genl() {
        let mut otro = Vec::new();
        empujar_nla(&mut otro, CTRL_ATTR_MCAST_GRP_NAME, b"otro_grupo\0");
        empujar_nla(&mut otro, CTRL_ATTR_MCAST_GRP_ID, &7u32.to_ne_bytes());

        let mut acpi = Vec::new();
        empujar_nla(&mut acpi, CTRL_ATTR_MCAST_GRP_NAME, b"acpi_mc_group\0");
        empujar_nla(&mut acpi, CTRL_ATTR_MCAST_GRP_ID, &12u32.to_ne_bytes());

        let mut grupos = Vec::new();
        empujar_nla(&mut grupos, 1, &otro);
        empujar_nla(&mut grupos, 2, &acpi);

        let mut cuerpo = Vec::new();
        empujar_nla(&mut cuerpo, CTRL_ATTR_FAMILY_NAME, b"acpi_event\0");
        empujar_nla(&mut cuerpo, CTRL_ATTR_MCAST_GROUPS, &grupos);

        let total = (20 + cuerpo.len()) as u32;
        let mut msg = Vec::new();
        msg.extend_from_slice(&total.to_ne_bytes());
        msg.extend_from_slice(&GENL_ID_CTRL.to_ne_bytes());
        msg.extend_from_slice(&0u16.to_ne_bytes());
        msg.extend_from_slice(&1u32.to_ne_bytes());
        msg.extend_from_slice(&0u32.to_ne_bytes());
        msg.extend_from_slice(&[1u8, 1, 0, 0]);
        msg.extend_from_slice(&cuerpo);

        assert_eq!(extraer_grupo_multicast_acpi(&msg), Some(12));
    }

    #[test]
    fn parsea_eventos_acpi_galaxybook_y_filtra_otros() {
        fn mensaje_acpi(clase: &[u8], bus: &[u8], evento: u32, dato: u32) -> Vec<u8> {
            let mut ev = [0u8; ACPI_GENL_EVENT_LEN];
            ev[..clase.len()].copy_from_slice(clase);
            ev[20..20 + bus.len()].copy_from_slice(bus);
            ev[36..40].copy_from_slice(&evento.to_ne_bytes());
            ev[40..44].copy_from_slice(&dato.to_ne_bytes());

            let mut cuerpo = Vec::new();
            empujar_nla(&mut cuerpo, ACPI_GENL_ATTR_EVENT, &ev);

            let total = (20 + cuerpo.len()) as u32;
            let mut msg = Vec::new();
            msg.extend_from_slice(&total.to_ne_bytes());
            msg.extend_from_slice(&28u16.to_ne_bytes());
            msg.extend_from_slice(&0u16.to_ne_bytes());
            msg.extend_from_slice(&0u32.to_ne_bytes());
            msg.extend_from_slice(&0u32.to_ne_bytes());
            msg.extend_from_slice(&[ACPI_GENL_CMD_EVENT, 1, 0, 0]);
            msg.extend_from_slice(&cuerpo);
            msg
        }

        let mut buf = Vec::new();
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x7c, 1));
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x7f, 1));
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x80, 1));
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x65, 1));
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0xff, 1));
        buf.extend_from_slice(&mensaje_acpi(b"samsung-galaxybook", b"SAM0430:00", 0x7d, 1));
        buf.extend_from_slice(&mensaje_acpi(b"ac_adapter", b"ACPI0003:00", 0x80, 1));

        assert_eq!(
            parsear_eventos_acpi_netlink(&buf),
            vec![
                EventoAcpiGalaxyBook::AbrirAjustes,
                EventoAcpiGalaxyBook::FnLock(true),
                EventoAcpiGalaxyBook::FnLock(false),
            ]
        );
        assert!(parsear_eventos_acpi_netlink(&[0u8; 8]).is_empty());
    }

    #[test]
    fn solo_sonido_y_centro_ocultan_osd_externo() {
        assert!(ocultar_osd_volumen_externo(Some("sonido")));
        assert!(ocultar_osd_volumen_externo(Some("centro")));
        assert!(!ocultar_osd_volumen_externo(None));
        assert!(!ocultar_osd_volumen_externo(Some("bluetooth")));
        assert!(!ocultar_osd_volumen_externo(Some("notificaciones")));
        assert!(!ocultar_osd_volumen_externo(Some("buscador")));
    }

    #[test]
    fn osd_camara_refleja_estado_bloqueado_y_activo() {
        assert_eq!(camara(Some(!true)).0, "camara-desactivado");
        assert_eq!(camara(Some(!false)).0, "camara");
    }
}

/// Si la tarjeta abierta lleva deslizador de volumen y debe tapar el OSD externo.
fn ocultar_osd_volumen_externo(emergente: Option<&str>) -> bool {
    matches!(emergente, Some("sonido" | "centro"))
}

const NETLINK_GENERIC: i32 = 16;
const SOL_NETLINK: i32 = 270;
const NETLINK_ADD_MEMBERSHIP: i32 = 1;
const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;
const CTRL_ATTR_MCAST_GROUPS: u16 = 7;
const CTRL_ATTR_MCAST_GRP_NAME: u16 = 1;
const CTRL_ATTR_MCAST_GRP_ID: u16 = 2;
const NLM_F_REQUEST: u16 = 1;
const NLA_TYPE_MASK: u16 = 0x3fff;
const ACPI_GENL_CMD_EVENT: u8 = 1;
const ACPI_GENL_ATTR_EVENT: u16 = 1;
const ACPI_GENL_EVENT_LEN: usize = 44;

/// Eventos de teclas Fn que el Galaxy Book5 Pro (`SAM0430:00`) emite por ACPI en
/// vez de por `atkbd`: `Fn+F1` (`0x7c`) y `Fn+F12` (`0x7f`/`0x80`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventoAcpiGalaxyBook {
    AbrirAjustes,
    FnLock(bool),
}

fn evento_acpi_galaxybook(device_class: &str, event: u32) -> Option<EventoAcpiGalaxyBook> {
    if device_class != "samsung-galaxybook" {
        return None;
    }
    match event {
        0x7c => Some(EventoAcpiGalaxyBook::AbrirAjustes),
        0x7f => Some(EventoAcpiGalaxyBook::FnLock(true)),
        0x80 => Some(EventoAcpiGalaxyBook::FnLock(false)),
        _ => None,
    }
}

fn iterar_nlas(mut buf: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        if buf.len() < 4 {
            return None;
        }
        let nla_len = usize::from(u16::from_ne_bytes([buf[0], buf[1]]));
        let nla_type = u16::from_ne_bytes([buf[2], buf[3]]) & NLA_TYPE_MASK;
        if nla_len < 4 || nla_len > buf.len() {
            return None;
        }
        let payload = &buf[4..nla_len];
        let paso = ((nla_len + 3) & !3).min(buf.len());
        buf = &buf[paso..];
        Some((nla_type, payload))
    })
}

fn extraer_grupo_multicast_acpi(msg: &[u8]) -> Option<u32> {
    if msg.len() < 20 {
        return None;
    }
    let nlmsg_len = u32::from_ne_bytes([msg[0], msg[1], msg[2], msg[3]]) as usize;
    if nlmsg_len < 20 || nlmsg_len > msg.len() {
        return None;
    }
    for (tipo, valor) in iterar_nlas(&msg[20..nlmsg_len]) {
        if tipo != CTRL_ATTR_MCAST_GROUPS {
            continue;
        }
        for (_, grupo) in iterar_nlas(valor) {
            let mut nombre = None;
            let mut id = None;
            for (campo, dato) in iterar_nlas(grupo) {
                match campo {
                    CTRL_ATTR_MCAST_GRP_NAME => {
                        let sin_nulo = dato.split(|&b| b == 0).next().unwrap_or(dato);
                        nombre = std::str::from_utf8(sin_nulo).ok();
                    }
                    CTRL_ATTR_MCAST_GRP_ID if dato.len() >= 4 => {
                        id = Some(u32::from_ne_bytes([dato[0], dato[1], dato[2], dato[3]]));
                    }
                    _ => {}
                }
            }
            if nombre == Some("acpi_mc_group")
                && let Some(id) = id
            {
                return Some(id);
            }
        }
    }
    None
}

fn parsear_eventos_acpi_netlink(mut buf: &[u8]) -> Vec<EventoAcpiGalaxyBook> {
    let mut salida = Vec::new();
    while buf.len() >= 20 {
        let nlmsg_len = u32::from_ne_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        if nlmsg_len < 20 || nlmsg_len > buf.len() {
            break;
        }
        let cmd = buf[16];
        if cmd == ACPI_GENL_CMD_EVENT {
            for (tipo, payload) in iterar_nlas(&buf[20..nlmsg_len]) {
                if tipo == ACPI_GENL_ATTR_EVENT && payload.len() >= ACPI_GENL_EVENT_LEN {
                    let clase_bytes = payload[..20].split(|&b| b == 0).next().unwrap_or(&[]);
                    if let Ok(device_class) = std::str::from_utf8(clase_bytes) {
                        let event = u32::from_ne_bytes([
                            payload[36],
                            payload[37],
                            payload[38],
                            payload[39],
                        ]);
                        if let Some(ev) = evento_acpi_galaxybook(device_class, event) {
                            salida.push(ev);
                        }
                    }
                }
            }
        }
        let paso = ((nlmsg_len + 3) & !3).min(buf.len());
        buf = &buf[paso..];
    }
    salida
}

#[cfg(feature = "udev")]
fn abrir_socket_acpi_netlink() -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    // SAFETY: socket() con constantes válidas devuelve un fd nuevo o -1.
    let raw = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_RAW | libc::SOCK_CLOEXEC,
            NETLINK_GENERIC,
        )
    };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `raw` es un descriptor abierto de nuestra propiedad.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };

    let timeout = libc::timeval {
        tv_sec: 0,
        tv_usec: 500_000,
    };
    // SAFETY: `timeout` tiene el tamaño exacto de `libc::timeval`.
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const timeout).cast(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error());
    }

    // SAFETY: `sockaddr_nl` todo ceros es válido y `nl_family` se fija debajo.
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
    // SAFETY: `addr` es `sockaddr_nl` completo.
    if unsafe {
        libc::bind(
            fd.as_raw_fd(),
            (&raw const addr).cast(),
            std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error());
    }

    const FAMILY: &[u8] = b"acpi_event\0";
    let nla_len = (4 + FAMILY.len()) as u16;
    let total_len = 20 + ((usize::from(nla_len) + 3) & !3);
    let mut req = vec![0u8; total_len];
    req[0..4].copy_from_slice(&(total_len as u32).to_ne_bytes());
    req[4..6].copy_from_slice(&GENL_ID_CTRL.to_ne_bytes());
    req[6..8].copy_from_slice(&NLM_F_REQUEST.to_ne_bytes());
    req[8..12].copy_from_slice(&1u32.to_ne_bytes());
    req[16] = CTRL_CMD_GETFAMILY;
    req[17] = 1;
    req[20..22].copy_from_slice(&nla_len.to_ne_bytes());
    req[22..24].copy_from_slice(&CTRL_ATTR_FAMILY_NAME.to_ne_bytes());
    req[24..24 + FAMILY.len()].copy_from_slice(FAMILY);

    // SAFETY: `req` apunta a `total_len` bytes válidos.
    let enviado = unsafe { libc::send(fd.as_raw_fd(), req.as_ptr().cast(), req.len(), 0) };
    if enviado < 0 {
        return Err(std::io::Error::last_os_error());
    }

    let mut resp = [0u8; 4096];
    // SAFETY: `resp` es un búfer escribible de 4096 bytes.
    let leido = unsafe { libc::recv(fd.as_raw_fd(), resp.as_mut_ptr().cast(), resp.len(), 0) };
    if leido < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let group_id = extraer_grupo_multicast_acpi(&resp[..leido as usize])
        .ok_or_else(|| std::io::Error::other("grupo multicast acpi_mc_group no encontrado"))?;

    // SAFETY: `group_id` es un `u32` válido para `NETLINK_ADD_MEMBERSHIP`.
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            SOL_NETLINK,
            NETLINK_ADD_MEMBERSHIP,
            (&raw const group_id).cast(),
            std::mem::size_of::<u32>() as libc::socklen_t,
        )
    } < 0
    {
        return Err(std::io::Error::last_os_error());
    }

    let sin_timeout = libc::timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    // SAFETY: `sin_timeout` tiene el tamaño exacto de `libc::timeval`.
    let _ = unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&raw const sin_timeout).cast(),
            std::mem::size_of::<libc::timeval>() as libc::socklen_t,
        )
    };
    // SAFETY: `fcntl(F_GETFL)` / `F_SETFL` con `O_NONBLOCK` sobre un fd propio.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(fd)
}

/// Escucha las notificaciones ACPI de `samsung-galaxybook` por netlink (`acpi_event`)
/// para responder a `Fn+F1` (Ajustes) y `Fn+F12` (Fn lock) en modelos donde el
/// firmware no manda códigos de teclado por `atkbd`.
#[cfg(feature = "udev")]
pub fn vigilar_acpi_galaxybook(state: &mut BookosComp) {
    use smithay::reexports::calloop::generic::Generic;
    use smithay::reexports::calloop::{Interest, Mode, PostAction};
    use std::os::fd::AsRawFd;

    if !std::path::Path::new("/sys/bus/platform/drivers/samsung-galaxybook").exists() {
        return;
    }
    let fd = match abrir_socket_acpi_netlink() {
        Ok(fd) => fd,
        Err(err) => {
            tracing::warn!("sin aviso ACPI de Galaxy Book: {err}");
            return;
        }
    };

    let mut ultimo_ajustes: Option<std::time::Instant> = None;
    let registrado = state.loop_handle.insert_source(
        Generic::new(fd, Interest::READ, Mode::Level),
        move |_, fd, state| {
            let mut buf = [0u8; 4096];
            loop {
                // SAFETY: `buf` es escribible de 4096 bytes y `fd` es válido.
                let n = unsafe {
                    libc::recv(
                        fd.as_raw_fd(),
                        buf.as_mut_ptr().cast(),
                        buf.len(),
                        libc::MSG_DONTWAIT,
                    )
                };
                if n == 0 {
                    return Ok(PostAction::Remove);
                }
                if n < 0 {
                    let err = std::io::Error::last_os_error();
                    if err.kind() == std::io::ErrorKind::WouldBlock {
                        return Ok(PostAction::Continue);
                    }
                    tracing::warn!("se dejó de oír acpi_event de Galaxy Book: {err}");
                    return Ok(PostAction::Remove);
                }
                let bloqueado = state.shell.as_ref().is_some_and(|s| s.esta_bloqueado());
                if state.modo.kiosko() || bloqueado || state.salvapantallas.activo() {
                    continue;
                }
                for evento in parsear_eventos_acpi_netlink(&buf[..n as usize]) {
                    match evento {
                        EventoAcpiGalaxyBook::AbrirAjustes => {
                            if ultimo_ajustes.is_some_and(|t| {
                                t.elapsed() < std::time::Duration::from_millis(400)
                            }) {
                                continue;
                            }
                            ultimo_ajustes = Some(std::time::Instant::now());
                            crate::keybinds::ejecutar(
                                state,
                                crate::keybinds::Accion::Lanzar("bookos-settings".into()),
                            );
                        }
                        EventoAcpiGalaxyBook::FnLock(activo) => {
                            ejecutar(state, Tecla::FnLock(Some(activo)));
                        }
                    }
                }
            }
        },
    );
    if let Err(err) = registrado {
        tracing::warn!("sin aviso ACPI de Galaxy Book: {err}");
    }
}

/// Repinta la pila del panel en cuanto cambia el perfil de energía.
///
/// Cambiar el perfil no genera ningún uevent de `power_supply`, que es lo
/// que despierta al widget de la batería: el color tardaba hasta el siguiente
/// cambio de minuto en seguirlo. `platform_profile` sí avisa por `sysfs_notify`
/// al escribirse, así que basta un hilo dormido en `poll(POLLPRI)`, como el de
/// la luz del teclado.
#[cfg(feature = "udev")]
// añadido en la 0.2.2
pub fn vigilar_perfil_energia(state: &mut BookosComp) {
    use smithay::reexports::calloop::channel;
    let Ok(fichero) = std::fs::File::open("/sys/firmware/acpi/platform_profile")
        .or_else(|_| std::fs::File::open("/sys/class/platform-profile/platform-profile-0/profile"))
    else {
        return;
    };
    let (emisor, receptor) = channel::channel::<()>();
    let registrado = state
        .loop_handle
        .insert_source(receptor, |evento, _, state| {
            if let channel::Event::Msg(()) = evento {
                bookos_shell::bateria_perfil_cambiado();
                crate::backend::refresh_panel(state);
                state.needs_redraw = true;
            }
        });
    if let Err(err) = registrado {
        tracing::warn!("sin aviso del perfil de energía: {err}");
        return;
    }
    let lanzado = std::thread::Builder::new()
        .name("bookos-perfil-energia".into())
        .spawn(move || {
            use smithay::reexports::rustix::event::{PollFd, PollFlags, poll};
            let leer = |fichero: &std::fs::File| {
                let mut buf = [0u8; 32];
                let _ = smithay::reexports::rustix::io::pread(fichero, &mut buf, 0);
            };
            // sysfs exige una lectura antes de cada `poll`, o vuelve en seguida.
            leer(&fichero);
            loop {
                let mut fds = [PollFd::new(&fichero, PollFlags::PRI | PollFlags::ERR)];
                if poll(&mut fds, None).is_err() {
                    return;
                }
                leer(&fichero);
                if emisor.send(()).is_err() {
                    return;
                }
            }
        });
    if let Err(err) = lanzado {
        tracing::warn!("sin aviso del perfil de energía: {err}");
    }
}

// Una sola cola mantiene el orden de Alt+Tab sin esperar a PipeWire en el compositor.
pub(crate) fn foco_del_juego(pid: u32, enfocado: bool) {
    use std::sync::{OnceLock, mpsc};
    static COLA: OnceLock<mpsc::Sender<(u32, bool)>> = OnceLock::new();
    let cola = COLA.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut silenciados = std::collections::HashSet::new();
            for (pid, enfocado) in rx {
                if enfocado && silenciados.is_empty() {
                    continue;
                }
                if let Err(error) = audio_del_juego(pid, enfocado, &mut silenciados) {
                    tracing::warn!(%error, "no se pudo ajustar el sonido de Rocket League");
                }
            }
        });
        tx
    });
    if cola.send((pid, enfocado)).is_err() {
        tracing::warn!("se detuvo el control de sonido de Rocket League");
    }
}

fn audio_del_juego(
    pid: u32,
    enfocado: bool,
    silenciados: &mut std::collections::HashSet<(u32, u64)>,
) -> anyhow::Result<()> {
    use std::process::Command;
    let salida = Command::new("pactl")
        .args(["-f", "json", "list", "sink-inputs"])
        .output()?;
    anyhow::ensure!(salida.status.success(), "pactl no pudo listar los flujos");
    let flujos: Vec<serde_json::Value> = serde_json::from_slice(&salida.stdout)?;
    silenciados.retain(|&(_, id)| flujos.iter().any(|f| f["index"] == id));
    for flujo in flujos {
        let Some(id) = flujo["index"].as_u64() else {
            continue;
        };
        if !cambiar_silencio(&flujo, pid, enfocado, silenciados.contains(&(pid, id))) {
            continue;
        }
        let estado = Command::new("pactl")
            .args([
                "set-sink-input-mute",
                &id.to_string(),
                if enfocado { "0" } else { "1" },
            ])
            .status()?;
        anyhow::ensure!(estado.success(), "pactl rechazó el flujo {id}");
        if enfocado {
            silenciados.remove(&(pid, id));
        } else {
            silenciados.insert((pid, id));
        }
    }
    Ok(())
}

fn cambiar_silencio(flujo: &serde_json::Value, pid: u32, enfocado: bool, propio: bool) -> bool {
    let propiedades = &flujo["properties"];
    propiedades["application.name"] == "Rocket League"
        && propiedades["application.process.id"]
            .as_str()
            .and_then(|id| id.parse::<u32>().ok())
            == Some(pid)
        && if enfocado {
            propio
        } else {
            flujo["mute"] == false
        }
}

#[test]
fn al_volver_solo_se_reactiva_el_sonido_que_bookos_silencio() {
    let mut flujo = serde_json::json!({
        "properties": {"application.name": "Rocket League", "application.process.id": "42"},
        "mute": false
    });
    assert!(cambiar_silencio(&flujo, 42, false, false));
    assert!(!cambiar_silencio(&flujo, 43, false, false));
    flujo["mute"] = true.into();
    assert!(!cambiar_silencio(&flujo, 42, false, false));
    assert!(!cambiar_silencio(&flujo, 42, true, false));
    assert!(cambiar_silencio(&flujo, 42, true, true));
}

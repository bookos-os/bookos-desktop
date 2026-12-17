//! `bookos-extras`: paquete opcional de navegación táctil estilo Android/iOS
//! y cortina ampliada de notificaciones para BookOS.

mod config;
mod fisica;
mod gestos;
mod paleta;
mod protocolo;
mod ui;

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::fs::File;
use std::os::fd::FromRawFd;
use std::time::{Duration, Instant};

use smithay_client_toolkit::reexports::calloop::generic::Generic;
use smithay_client_toolkit::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay_client_toolkit::reexports::calloop::{
    EventLoop, Interest, LoopHandle, Mode, PostAction, RegistrationToken,
};
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use wayland_client::{Connection, QueueHandle, globals::registry_queue_init};

use crate::config::Config;
use crate::gestos::{EfectoLocal, MotorGestos};
use crate::protocolo::{Evento, LectorEventos, Peticion};
use crate::ui::{AccionUi, UiState};

/// Las órdenes enable/disable/toggle ya envían SIGUSR1. Tratarlo como una
/// fuente de E/S evita sondear un indicador incluso cuando no hay actividad.
fn fuente_recarga() -> std::io::Result<File> {
    // SAFETY: sigemptyset inicializa el conjunto; SIGUSR1 es válido.
    let mut mask = std::mem::MaybeUninit::<libc::sigset_t>::uninit();
    let mask = unsafe {
        if libc::sigemptyset(mask.as_mut_ptr()) != 0
            || libc::sigaddset(mask.as_mut_ptr(), libc::SIGUSR1) != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        mask.assume_init()
    };
    // SAFETY: -1 pide un descriptor nuevo. File es su único dueño.
    let fd = unsafe { libc::signalfd(-1, &mask, libc::SFD_CLOEXEC | libc::SFD_NONBLOCK) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let file = unsafe { File::from_raw_fd(fd) };
    // Antes de publicar el PID o inicializar Wayland/UI: los hilos que se
    // creen después heredarán la máscara; las señales pendientes activan el fd.
    let err = unsafe { libc::pthread_sigmask(libc::SIG_BLOCK, &mask, std::ptr::null_mut()) };
    if err != 0 {
        return Err(std::io::Error::from_raw_os_error(err));
    }
    Ok(file)
}

fn leer_recarga(mut fd: &File) -> std::io::Result<bool> {
    let mut registro = [0; std::mem::size_of::<libc::signalfd_siginfo>()];
    loop {
        match fd.read(&mut registro) {
            Ok(n) if n == registro.len() => return Ok(true),
            Ok(_) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

/// Conectado: calloop puede dormir sin plazo. Desconectado: los eventos de
/// Wayland no posponen el próximo intento ni disparan intentos adicionales.
fn espera_reconexion(conectado: bool, plazo: &mut Option<Instant>, ahora: Instant) -> Option<Duration> {
    if conectado {
        *plazo = None;
        return None;
    }
    let siguiente = *plazo.get_or_insert_with(|| ahora + Duration::from_secs(1));
    Some(siguiente.saturating_duration_since(ahora))
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "bookos_extras=info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--help" | "-h") => {
            println!(
                "Uso: bookos-extras [daemon|status|enable|disable|toggle]\n\n\
                 Paquete opcional de navegación táctil estilo Android/iOS para BookOS.\n\
                   daemon    ejecuta el servicio de gestos y cortina de notificaciones\n\
                   status    muestra si la navegación táctil está activada\n\
                   enable    activa la navegación táctil y recarga el servicio\n\
                   disable   desactiva la navegación táctil y recarga el servicio\n\
                   toggle    alterna la navegación táctil y recarga el servicio"
            );
            Ok(())
        }
        Some("status") => {
            let cfg = config::cargar();
            println!(
                "bookos-extras: {}",
                if cfg.activo { "activado" } else { "desactivado" }
            );
            Ok(())
        }
        Some("enable") => {
            let mut cfg = config::cargar();
            cfg.activo = true;
            config::guardar(&cfg)?;
            config::notificar_recarga();
            println!("bookos-extras: activado");
            Ok(())
        }
        Some("disable") => {
            let mut cfg = config::cargar();
            cfg.activo = false;
            config::guardar(&cfg)?;
            config::notificar_recarga();
            println!("bookos-extras: desactivado");
            Ok(())
        }
        Some("toggle") => {
            let mut cfg = config::cargar();
            cfg.activo = !cfg.activo;
            config::guardar(&cfg)?;
            config::notificar_recarga();
            println!(
                "bookos-extras: {}",
                if cfg.activo { "activado" } else { "desactivado" }
            );
            Ok(())
        }
        None | Some("daemon") => ejecutar_demonio(),
        Some(otro) => anyhow::bail!("subcomando desconocido: {otro} (usa --help)"),
    }
}

const LIMITE_COLA_ESCRITURA: usize = 512 * 1024;

#[derive(Default)]
struct ColaEscritura {
    bytes: VecDeque<u8>,
}

impl ColaEscritura {
    fn encolar(&mut self, datos: &[u8]) -> Result<(), ()> {
        if self.bytes.len().saturating_add(datos.len()) > LIMITE_COLA_ESCRITURA {
            return Err(());
        }
        self.bytes.extend(datos);
        Ok(())
    }

    fn drenar(&mut self, writer: &mut impl Write) -> std::io::Result<bool> {
        while !self.bytes.is_empty() {
            let (front, _) = self.bytes.as_slices();
            match writer.write(front) {
                Ok(0) => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::WriteZero,
                        "escritura nula hacia compositor",
                    ));
                }
                Ok(n) => {
                    self.bytes.drain(..n);
                }
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
                Err(err) => return Err(err),
            }
        }
        Ok(true)
    }

    fn limpiar(&mut self) {
        self.bytes.clear();
    }
}

struct App {
    cfg: Config,
    motor: MotorGestos,
    ui: UiState,
    qh: QueueHandle<UiState>,
    handle: LoopHandle<'static, App>,
    escritor: Option<UnixStream>,
    cola: ColaEscritura,
    read_token: Option<RegistrationToken>,
    write_token: Option<RegistrationToken>,
    conectado: bool,
    timer_anim: Option<RegistrationToken>,
}

impl App {
    fn desconectar(&mut self, quitar_lectura: bool) {
        self.escritor = None;
        self.cola.limpiar();
        self.conectado = false;
        if quitar_lectura && let Some(t) = self.read_token.take() {
            self.handle.remove(t);
        } else {
            self.read_token = None;
        }
        if let Some(t) = self.write_token.take() {
            self.handle.remove(t);
        }
        // El compositor cancela el toque cuando cae su conexión. Cuando ya no
        // hay socket, ni sus IDs ni las acciones pendientes siguen vigentes.
        self.motor = MotorGestos::default();
        self.ui.descartar_sesion_remota();
        if let Some(t) = self.timer_anim.take() {
            self.handle.remove(t);
        }
    }

    fn asegurar_fuente_escritura(&mut self) {
        if self.write_token.is_some() {
            return;
        }
        let Some(stream) = self.escritor.as_ref() else {
            return;
        };
        let Ok(escritor_async) = stream.try_clone() else {
            self.desconectar(true);
            return;
        };
        let fuente = Generic::new(escritor_async, Interest::WRITE, Mode::Level);
        match self.handle.insert_source(fuente, |_, stream, app| {
            match app.cola.drenar(&mut &**stream) {
                Ok(true) => {
                    app.write_token = None;
                    Ok(PostAction::Remove)
                }
                Ok(false) => Ok(PostAction::Continue),
                Err(err) => {
                    tracing::warn!("error drenando hacia compositor: {err}");
                    app.write_token = None;
                    app.desconectar(true);
                    Ok(PostAction::Remove)
                }
            }
        }) {
            Ok(token) => self.write_token = Some(token),
            Err(err) => {
                tracing::warn!("no se pudo registrar drenaje de escritura: {err}");
                self.desconectar(true);
            }
        }
    }

    fn enviar(&mut self, peticion: &Peticion) {
        let Some(stream) = self.escritor.as_mut() else {
            return;
        };
        let Ok(mut linea) = serde_json::to_string(peticion) else {
            return;
        };
        linea.push('\n');
        if self.cola.encolar(linea.as_bytes()).is_err() {
            tracing::warn!("cola de escritura saturada hacia compositor, desconectando");
            self.desconectar(true);
            return;
        }
        match self.cola.drenar(stream) {
            Ok(true) => {
                if let Some(t) = self.write_token.take() {
                    self.handle.remove(t);
                }
            }
            Ok(false) => self.asegurar_fuente_escritura(),
            Err(err) => {
                tracing::warn!("error escribiendo al compositor: {err}");
                self.desconectar(true);
            }
        }
    }

    fn enviar_config(&mut self) {
        let pet = Peticion::Config {
            activo: self.cfg.activo,
            margen_borde: self.cfg.margen_borde,
            gesto_inferior_horizontal: self.cfg.gesto_inferior_horizontal,
        };
        self.enviar(&pet);
        self.ui.actualizar_gestos_activos(self.cfg.activo);
        self.asegurar_timer_animacion();
    }

    fn recargar_config(&mut self) {
        self.cfg = config::cargar();
        self.enviar_config();
        tracing::info!(activo = self.cfg.activo, "configuración de bookos-extras recargada");
    }

    /// Arranca el reloj de animación (~120 Hz) SOLO mientras haya algún muelle activo.
    /// Al asentarse, se apaga por completo (HIG §16.3: reposo = cero trabajo).
    fn asegurar_timer_animacion(&mut self) {
        if self.timer_anim.is_some() || !self.ui.animando() {
            return;
        }
        match self
            .handle
            .insert_source(Timer::from_duration(Duration::from_millis(8)), |_, _, app| {
                app.ui.tick_animaciones();
                if app.ui.animando() {
                    TimeoutAction::ToDuration(Duration::from_millis(8))
                } else {
                    app.timer_anim = None;
                    TimeoutAction::Drop
                }
            })
        {
            Ok(token) => self.timer_anim = Some(token),
            Err(err) => tracing::warn!("no se pudo registrar animación de Extras: {err}"),
        }
    }

    fn procesar_evento(&mut self, evento: Evento) {
        let salida = match evento {
            Evento::Pantalla {
                ancho,
                alto,
                escala,
                oscuro,
                efectos_reducidos,
            } => {
                self.ui
                    .actualizar_pantalla(ancho, alto, escala, oscuro, efectos_reducidos);
                return;
            }
            Evento::Notificaciones { lista, no_molestar } => {
                self.ui.actualizar_notificaciones(lista, no_molestar);
                return;
            }
            Evento::ToqueFuera => {
                self.ui.cerrar_cortina_animada(-1.8);
                self.asegurar_timer_animacion();
                return;
            }
            Evento::ToqueInicio {
                slot,
                x,
                y,
                ancho,
                alto,
                borde,
                panel_visible,
                exposicion_abierta,
                tiempo,
            } => self.motor.inicio(
                &self.cfg,
                slot,
                x,
                y,
                ancho,
                alto,
                borde,
                panel_visible,
                exposicion_abierta,
                tiempo,
            ),
            Evento::ToqueMueve {
                slot,
                x,
                y,
                tiempo,
            } => self.motor.mueve(slot, x, y, tiempo),
            Evento::ToqueFin { slot, tiempo } => self.motor.fin(slot, tiempo, false),
            Evento::ToqueCancelar { slot, tiempo } => self.motor.fin(slot, tiempo, true),
        };

        self.aplicar_salida(salida);
    }

    fn aplicar_salida(&mut self, salida: crate::gestos::SalidaGesto) {
        for pet in salida.peticiones {
            self.enviar(&pet);
        }
        // Una escritura anterior puede haber cerrado el socket y retirado
        // las superficies. No reabrirlas con los efectos de ese gesto viejo.
        if !self.conectado {
            return;
        }
        for ef in salida.locales {
            match ef {
                EfectoLocal::CortinaProgreso(p) => self.ui.cortina_progreso(&self.qh, p),
                EfectoLocal::CortinaSoltar {
                    progreso,
                    velocidad,
                    cancelada,
                } => self.ui.cortina_soltar(&self.qh, progreso, velocidad, cancelada),
                EfectoLocal::IndicadorFlotante {
                    lado,
                    y,
                    desplazamiento_x,
                    progreso,
                    armado,
                } => self
                    .ui
                    .indicador_flotante(&self.qh, lado, y, desplazamiento_x, progreso, armado),
                EfectoLocal::IndicadorSoltar { disparado } => self.ui.indicador_soltar(disparado),
            }
        }
        self.asegurar_timer_animacion();
    }

    fn drenar_acciones_ui(&mut self) {
        while let Some(accion) = self.ui.acciones_pendientes.pop_front() {
            match accion {
                AccionUi::AlternarGestos => {
                    self.cfg.activo = !self.cfg.activo;
                    let _ = config::guardar(&self.cfg);
                    self.enviar_config();
                }
                AccionUi::AlternarNoMolestar => {
                    self.enviar(&Peticion::AlternarNoMolestar);
                }
                AccionUi::AbrirAjustesNotificaciones => {
                    self.ui.cerrar_cortina_animada(-1.8);
                    self.enviar(&Peticion::AbrirAjustesNotificaciones);
                }
                AccionUi::CerrarNotificacion(id) => {
                    self.enviar(&Peticion::CerrarNotificacion { id });
                }
                AccionUi::LimpiarNotificaciones => {
                    self.enviar(&Peticion::LimpiarNotificaciones);
                }
                AccionUi::InvocarAccion(id, clave) => {
                    if clave == "default" || clave == "inline-reply" {
                        self.ui.cerrar_cortina_animada(-1.8);
                    }
                    self.enviar(&Peticion::InvocarAccionNotificacion { id, clave });
                }
            }
        }
        self.asegurar_timer_animacion();
    }
}

fn conectar_compositor(loop_handle: &LoopHandle<'static, App>, app: &mut App) -> bool {
    let Some(ruta) = protocolo::ruta_socket() else {
        return false;
    };
    let Ok(stream) = UnixStream::connect(&ruta) else {
        return false;
    };
    if stream.set_nonblocking(true).is_err() {
        return false;
    }
    let Ok(escritor) = stream.try_clone() else {
        return false;
    };
    let fuente = Generic::new(stream, Interest::READ, Mode::Level);
    let mut lector = LectorEventos::default();
    let res = loop_handle.insert_source(fuente, move |_, stream, app| {
        let lectura = lector.leer_disponibles(&**stream, |evento| {
            app.procesar_evento(evento);
            app.conectado
        });
        if matches!(lectura, Ok(true)) {
            return Ok(PostAction::Continue);
        }
        if let Err(err) = lectura {
            tracing::debug!("lectura de Extras cerrada: {err}");
        }
        if app.conectado {
            app.desconectar(false);
        }
        tracing::info!("desconectado de bookos-comp; esperando reconexión");
        Ok(PostAction::Remove)
    });
    let Ok(read_token) = res else {
        return false;
    };
    app.read_token = Some(read_token);
    app.escritor = Some(escritor);
    app.cola.limpiar();
    app.conectado = true;
    app.enviar_config();
    app.enviar(&Peticion::PedirNotificaciones);
    if app.conectado {
        tracing::info!(ruta = %ruta.display(), "conectado a bookos-comp");
    }
    app.conectado
}

fn ejecutar_demonio() -> anyhow::Result<()> {
    let recarga = fuente_recarga()?;
    let _ = std::fs::write(config::ruta_pid(), std::process::id().to_string());

    let cfg = config::cargar();
    let conn = Connection::connect_to_env()?;
    let (globals, event_queue) = registry_queue_init::<UiState>(&conn)?;
    let qh = event_queue.handle();
    let ui = UiState::nuevo(&globals, &qh, cfg.activo)?;

    let mut event_loop: EventLoop<App> = EventLoop::try_new()?;
    let handle = event_loop.handle();

    handle
        .insert_source(WaylandSource::new(conn, event_queue), |_, queue, app| {
            queue.dispatch_pending(&mut app.ui)
        })
        .map_err(|e| anyhow::anyhow!("WaylandSource: {e}"))?;

    let mut app = App {
        cfg,
        motor: MotorGestos::default(),
        ui,
        qh,
        handle: handle.clone(),
        escritor: None,
        cola: ColaEscritura::default(),
        read_token: None,
        write_token: None,
        conectado: false,
        timer_anim: None,
    };

    conectar_compositor(&handle, &mut app);

    handle
        .insert_source(Generic::new(recarga, Interest::READ, Mode::Level), |_, fd, app| {
            if leer_recarga(fd)? {
                app.recargar_config();
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| anyhow::anyhow!("SIGUSR1: {e}"))?;

    let mut plazo = None;
    loop {
        let espera = espera_reconexion(app.conectado, &mut plazo, Instant::now());
        if espera == Some(Duration::ZERO) {
            plazo = None;
            conectar_compositor(&handle, &mut app);
            continue;
        }
        event_loop.dispatch(espera, &mut app)?;
        app.drenar_acciones_ui();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conectado_duerme_sin_timer_y_desconexion_conserva_el_plazo() {
        let t = Instant::now();
        let seg = Duration::from_secs(1);
        let mut plazo = None;
        assert_eq!(espera_reconexion(true, &mut plazo, t), None);
        assert_eq!(espera_reconexion(false, &mut plazo, t), Some(seg));
        assert_eq!(espera_reconexion(false, &mut plazo, t + seg / 2), Some(seg / 2));
        assert_eq!(espera_reconexion(false, &mut plazo, t + seg), Some(Duration::ZERO));
        assert_eq!(espera_reconexion(true, &mut plazo, t + seg), None);
        assert_eq!(espera_reconexion(false, &mut plazo, t + seg * 10), Some(seg));
    }

    #[test]
    fn sigusr1_despierta_calloop_sin_timer() {
        // raise dirige la señal al hilo de esta prueba, no a otros hilos.
        let fd = fuente_recarga().expect("fuente SIGUSR1");
        assert!(!leer_recarga(&fd).unwrap());
        let mut bucle: EventLoop<bool> = EventLoop::try_new().unwrap();
        bucle.handle().insert_source(Generic::new(fd, Interest::READ, Mode::Level), |_, fd, ok| {
            *ok = leer_recarga(fd)?;
            Ok(PostAction::Continue)
        }).unwrap();
        assert_eq!(unsafe { libc::raise(libc::SIGUSR1) }, 0);
        let mut recibido = false;
        bucle.dispatch(Some(Duration::from_secs(1)), &mut recibido).unwrap();
        assert!(recibido);
    }

    #[test]
    fn cola_escritura_reintenta_tras_would_block_y_parcial() {
        struct Escritor {
            salida: Vec<u8>,
            paso: usize,
        }
        impl Write for Escritor {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.paso += 1;
                match self.paso {
                    1 => {
                        let n = buf.len().min(5);
                        self.salida.extend_from_slice(&buf[..n]);
                        Ok(n)
                    }
                    2 => Err(std::io::Error::from(std::io::ErrorKind::WouldBlock)),
                    _ => {
                        self.salida.extend_from_slice(buf);
                        Ok(buf.len())
                    }
                }
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut cola = ColaEscritura::default();
        cola.encolar(b"{\"tipo\":\"atras\"}\n").unwrap();
        let mut escritor = Escritor {
            salida: Vec::new(),
            paso: 0,
        };
        assert!(!cola.drenar(&mut escritor).unwrap());
        cola.encolar(b"{\"tipo\":\"adelante\"}\n").unwrap();
        assert!(cola.drenar(&mut escritor).unwrap());
        assert_eq!(
            String::from_utf8(escritor.salida).unwrap(),
            "{\"tipo\":\"atras\"}\n{\"tipo\":\"adelante\"}\n"
        );
    }
}

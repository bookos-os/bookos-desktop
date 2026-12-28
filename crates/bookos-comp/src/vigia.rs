//! Que un cuelgue no deje el escritorio inservible.
//!
//! Tres averías distintas, medidas en el equipo de Evelyn en diciembre de 2026:
//!
//! - **La GPU se cuelga** (23 veces en 30 días, siempre por un juego, Xwayland o
//!   Blender). `xe` anula al culpable a los 5 s y Mesa rehace sola el contexto
//!   de los demás, así que aquí no se reconstruye el renderizador. Lo que falta
//!   es poder pedir el reinicio a mano: [`reiniciar_graficos`].
//! - **El compositor deja de responder.** Nadie más puede repintar ni cambiar de
//!   TTY, y la única salida era el botón de apagado. [`arrancar`] lo vigila.
//! - **Se acaba la memoria.** Es lo que de verdad congelaba el escritorio: hasta
//!   20,8 s en un fotograma mientras el kernel buscaba a quién matar. De eso se
//!   ocupa [`aislar`].
// añadido en la 0.2.4

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use smithay::desktop::Window;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::calloop::{channel, ping};
use smithay::utils::SERIAL_COUNTER;
use smithay::wayland::shell::PingError;

use crate::state::BookosComp;

const UNIDAD: &str = "bookos-gpu-reset.service";

/// Cada cuánto se pregunta al bucle si sigue vivo.
const RONDA: Duration = Duration::from_secs(10);
/// Lo que se espera cada respuesta antes de contar un tramo en blanco.
const TRAMO: Duration = Duration::from_secs(5);
/// A los 10 s: `xe` ya tuvo sus 5 s para deshacerse del trabajo colgado.
const TRAMOS_REINICIO: u32 = 2;
/// Al minuto. Abortar cierra las aplicaciones, así que tiene que quedar lejos de
/// cualquier apuro que se pase solo: el peor medido fueron 20,8 s.
const TRAMOS_ABORTO: u32 = 12;

/// Lo que vale la primera pulsación del atajo para que la segunda reinicie la
/// GPU.
const REPETIR: Duration = Duration::from_secs(8);

/// Qué se lleva por delante reiniciar la GPU de este equipo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alcance {
    /// Intel: Mesa rehace el contexto y el escritorio sigue. Se pierde lo que
    /// estuviera a medias.
    Conserva,
    /// AMD: se pierde la memoria de vídeo, y radeonsi aborta todo proceso sin
    /// contexto robusto (`amdgpu_ctx_set_sw_reset_status`), el compositor
    /// incluido.
    CierraSesion,
    /// nouveau, nvidia y las GPU virtuales no tienen forma de pedirlo.
    SoloPantalla,
}

/// Con varias GPU manda la peor: `bookos-gpu-reset` las reinicia todas.
fn alcance_de(drivers: &[String]) -> Alcance {
    let hay = |nombres: [&str; 2]| drivers.iter().any(|d| nombres.contains(&d.as_str()));
    if hay(["amdgpu", "radeon"]) {
        Alcance::CierraSesion
    } else if hay(["xe", "i915"]) {
        Alcance::Conserva
    } else {
        Alcance::SoloPantalla
    }
}

pub fn alcance() -> Alcance {
    let drivers: Vec<String> = std::fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| std::fs::read_link(e.path().join("device/driver")).ok())
        .filter_map(|d| Some(d.file_name()?.to_string_lossy().into_owned()))
        .collect();
    alcance_de(&drivers)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Medida {
    ReiniciarGpu,
    Abortar,
}

fn medida(tramos: u32) -> Option<Medida> {
    match tramos {
        TRAMOS_REINICIO => Some(Medida::ReiniciarGpu),
        TRAMOS_ABORTO => Some(Medida::Abortar),
        _ => None,
    }
}

/// ¿Está todo parado por falta de memoria? El `full avg10` de
/// `/proc/pressure/memory` es el porcentaje de los últimos 10 s en que ningún
/// proceso avanzó por esperarla.
fn sin_memoria(presion: &str) -> bool {
    presion
        .lines()
        .find_map(|l| l.strip_prefix("full avg10="))
        .and_then(|l| l.split_whitespace().next())
        .and_then(|n| n.parse::<f32>().ok())
        .is_some_and(|n| n > 10.0)
}

/// Pregunta y espera, hasta que el bucle desaparece. Se cuentan tramos y no
/// tiempo transcurrido: al reanudar un proceso parado con SIGSTOP o `gdb`
/// habría pasado de golpe el plazo entero y se abortaría un compositor sano.
fn vigilar(
    preguntar: &ping::Ping,
    respuestas: &Receiver<()>,
    (ronda, tramo): (Duration, Duration),
    ahogado: impl Fn() -> bool,
    mut actuar: impl FnMut(Medida),
) {
    loop {
        std::thread::sleep(ronda);
        preguntar.ping();
        let mut tramos = 0;
        loop {
            match respuestas.recv_timeout(tramo) {
                Ok(()) => break,
                Err(RecvTimeoutError::Disconnected) => return,
                // Sin memoria no hay nada que arreglar en la GPU, y abortar
                // tiraría la sesión justo antes de que el kernel la libere.
                Err(RecvTimeoutError::Timeout) if ahogado() => {}
                Err(RecvTimeoutError::Timeout) => {
                    tramos += 1;
                    if let Some(medida) = medida(tramos) {
                        actuar(medida);
                    }
                }
            }
        }
    }
}

/// Pone el vigilante del hilo principal. Solo en la sesión real: anidado, un
/// compositor colgado se cierra desde el anfitrión.
pub fn arrancar(state: &mut BookosComp) -> anyhow::Result<()> {
    let (preguntar, fuente) = ping::make_ping()?;
    let (contestar, respuestas) = std::sync::mpsc::channel();
    state
        .loop_handle
        .insert_source(fuente, move |_, _, _| {
            let _ = contestar.send(());
        })
        .map_err(|err| anyhow::anyhow!("insert_source(vigía): {err}"))?;
    std::thread::Builder::new()
        .name("bookos-vigia".into())
        .spawn(move || {
            vigilar(
                &preguntar,
                &respuestas,
                (RONDA, TRAMO),
                || std::fs::read_to_string("/proc/pressure/memory").is_ok_and(|p| sin_memoria(&p)),
                |medida| match medida {
                    // Si va a cerrar la sesión, mejor esperar a `Abortar`: aún
                    // puede recuperarse sola.
                    Medida::ReiniciarGpu if alcance() != Alcance::Conserva => {
                        tracing::error!("el compositor no responde");
                    }
                    Medida::ReiniciarGpu => {
                        tracing::error!("el compositor no responde; se reinicia la GPU");
                        // En otro hilo: si `systemctl` tampoco vuelve, este
                        // tiene que seguir contando.
                        std::thread::spawn(|| {
                            if let Err(err) = reiniciar_gpu() {
                                tracing::error!("no se pudo reiniciar la GPU: {err}");
                            }
                        });
                    }
                    Medida::Abortar => {
                        // `abort` y no `exit`: deja un volcado con la pila del
                        // hilo atascado (`coredumpctl`), y el código distinto de
                        // cero abre la recuperación de `bookos-session`.
                        tracing::error!("el compositor sigue sin responder; se aborta");
                        std::process::abort();
                    }
                },
            );
        })?;
    Ok(())
}

/// Espera a que la unidad termine. Tarda lo que el reinicio; nunca desde el
/// hilo principal.
fn reiniciar_gpu() -> Result<(), String> {
    let salida = std::process::Command::new("systemctl")
        // Sin contraseña o nada: el diálogo de polkit lo pinta este compositor.
        .args(["--no-ask-password", "start", UNIDAD])
        .output()
        .map_err(|err| err.to_string())?;
    if salida.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&salida.stderr).trim().to_owned())
    }
}

fn rehacer_pantallas(state: &mut BookosComp) {
    if let Some(rehacer) = state.rehacer_pantallas.take() {
        rehacer(state);
        state.rehacer_pantallas = Some(rehacer);
    }
}

/// Meta+Ctrl+Mayús+B: rehace la pantalla y, repetido, reinicia la GPU.
///
/// En dos pasos porque reiniciar anula lo que la GPU tuviera a medias: con
/// Rocket League abierto y sano, el atajo lo dejaba colgado (24/12/2026).
/// Rehacer la pantalla no le quita nada a nadie y vale para cualquier driver.
pub fn reiniciar_graficos(state: &mut BookosComp) {
    let alcance = alcance();
    let repetido = state
        .reinicio_gpu_armado
        .take()
        .is_some_and(|t| t.elapsed() < REPETIR);
    // Anidado no pasa de aquí: la GPU es la del escritorio anfitrión.
    let anidado = state.rehacer_pantallas.is_none();
    if !repetido || anidado || alcance == Alcance::SoloPantalla {
        tracing::info!(?alcance, "se rehace la pantalla a petición");
        rehacer_pantallas(state);
        let texto = match alcance {
            Alcance::Conserva => bookos_shell::t(
                "Repite para reiniciar la GPU",
                "Press again to restart the GPU",
            ),
            Alcance::CierraSesion => bookos_shell::t(
                "Repite para reiniciar la GPU y cerrar sesión",
                "Press again to restart the GPU and log out",
            ),
            Alcance::SoloPantalla => bookos_shell::t("Pantalla restablecida", "Display refreshed"),
        };
        if alcance != Alcance::SoloPantalla {
            state.reinicio_gpu_armado = Some(std::time::Instant::now());
        }
        crate::notificaciones::mostrar_osd(state, "pantalla", None, Some(texto.into()));
        return;
    }
    let (aviso, fuente) = channel::channel();
    let puesto = state.loop_handle.insert_source(fuente, |evento, _, state| {
        let channel::Event::Msg(resultado) = evento else {
            return;
        };
        // También si la GPU no se dejó reiniciar: la pantalla puede estar
        // atascada por su cuenta, y rehacerla no cierra nada.
        rehacer_pantallas(state);
        let texto = match resultado {
            Ok(()) => bookos_shell::t("Gráficos reiniciados", "Graphics restarted"),
            Err(err) => {
                tracing::warn!("no se pudo reiniciar la GPU: {err}");
                bookos_shell::t(
                    "No se pudieron reiniciar los gráficos",
                    "Couldn’t restart graphics",
                )
            }
        };
        crate::notificaciones::mostrar_osd(state, "pantalla", None, Some(texto.into()));
    });
    if let Err(err) = puesto {
        tracing::error!("no se pudo escuchar el reinicio de la GPU: {err}");
        return;
    }
    tracing::info!("reinicio de los gráficos pedido");
    pedir_reinicio(move |resultado| {
        let _ = aviso.send(resultado);
    });
}

/// Reinicia la GPU en un hilo y entrega el resultado.
pub fn pedir_reinicio(al_acabar: impl FnOnce(Result<(), String>) + Send + 'static) {
    std::thread::spawn(move || al_acabar(reiniciar_gpu()));
}

/// Lo que se espera a una aplicación antes de darla por colgada. Es el doble de
/// lo que tarda `xe` en anular un trabajo atascado: ese apuro se pasa solo.
const PACIENCIA_APP: Duration = Duration::from_secs(10);

/// Pregunta a la aplicación de `window` si sigue viva y, si calla, deja una
/// línea para BookOS Diagnósticos. No la cierra ni avisa: solo queda constancia.
///
/// Se llama al enfocarla y al pulsarla, no cada cierto tiempo: es cuando a
/// alguien le importa que conteste, y así no se despierta a nadie en reposo.
pub fn preguntar(state: &BookosComp, window: &Window) {
    // Xwayland no tiene `xdg_wm_base`; `None` también con el cliente ya muerto.
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    let app = crate::ventanas::pid_de(state, window)
        .and_then(crate::audio_compartir::binario_de_pid)
        // Los programas ajenos no se apuntan: Diagnósticos no los muestra.
        .filter(|app| app.starts_with("bookos-"));
    let Some(app) = app else { return };
    let cliente = toplevel.client();
    let serial = SERIAL_COUNTER.next_serial();
    // Falla si ya hay una pregunta sin contestar: una app colgada se apunta una
    // sola vez por muchos clics que se le den.
    if cliente.send_ping(serial).is_err() {
        return;
    }
    let puesto = state.loop_handle.insert_source(
        Timer::from_duration(PACIENCIA_APP),
        move |_, _, _| {
            // Volver a preguntar es la forma de saber si contestó: smithay no
            // enseña la pregunta pendiente más que en este error.
            if matches!(
                cliente.send_ping(SERIAL_COUNTER.next_serial()),
                Err(PingError::PingAlreadyPending(s)) if s == serial
            ) {
                let ahora = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                eprintln!("bookos-colgada {ahora} {app}");
            }
            TimeoutAction::Drop
        },
    );
    if let Err(err) = puesto {
        tracing::warn!("no se pudo vigilar la aplicación: {err}");
    }
}

/// Saca una aplicación recién lanzada del grupo de la sesión y le da el suyo
/// dentro de `app.slice`, bajo el tope de memoria de `user@.service`
/// (`session/bookos-memoria.conf`).
///
/// Compartiendo grupo con el compositor, una que se desbocara agotaba la RAM
/// del equipo entero y paraba también a quien pinta la pantalla. Con el tope, el
/// kernel mata dentro de ese grupo y el resto no se entera.
///
/// Se mueve ya arrancada, como hace Plasma, y no con `systemd-run` delante: si
/// systemd falla, la aplicación se abre igual.
pub fn aislar(pid: u32, cmd: Option<&str>) {
    let unidad = nombre_scope(cmd, pid);
    std::thread::spawn(move || {
        use zbus::zvariant::Value;
        let propiedades: Vec<(&str, Value)> = vec![
            ("PIDs", Value::from(vec![pid])),
            ("Slice", Value::from("app.slice")),
            // Que muera el proceso que se pasó y no la terminal entera con él.
            ("OOMPolicy", Value::from("continue")),
            ("CollectMode", Value::from("inactive-or-failed")),
        ];
        let auxiliares: Vec<(&str, Vec<(&str, Value)>)> = Vec::new();
        let resultado = zbus::blocking::Connection::session().and_then(|conexion| {
            conexion.call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "StartTransientUnit",
                &(&unidad, "fail", propiedades, auxiliares),
            )
        });
        if let Err(err) = resultado {
            // Lo normal con una orden que ya terminó.
            tracing::debug!(
                unidad,
                "la aplicación se queda en el grupo de la sesión: {err}"
            );
        }
    });
}

/// `app-<nombre>-<pid>.scope`: la forma que Ajustes sabe leer en su lista de
/// memoria por aplicación.
fn nombre_scope(cmd: Option<&str>, pid: u32) -> String {
    let nombre: String = cmd
        .and_then(|c| c.split_whitespace().next())
        .and_then(|p| p.rsplit('/').next())
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        .collect();
    let nombre = if nombre.is_empty() { "app" } else { &nombre };
    format!("app-{nombre}-{pid}.scope")
}

#[cfg(test)]
mod tests {
    use super::*;
    use smithay::reexports::calloop::EventLoop;

    const CORTO: Duration = Duration::from_millis(5);

    #[test]
    fn un_bucle_atascado_pide_el_reinicio_y_despues_aborta() {
        let (preguntar, _fuente) = ping::make_ping().expect("eventfd");
        let (contestar, respuestas) = std::sync::mpsc::channel();
        let mut contestar = Some(contestar);
        let mut medidas = Vec::new();
        vigilar(
            &preguntar,
            &respuestas,
            (CORTO, CORTO),
            || false,
            |m| {
                medidas.push(m);
                if m == Medida::Abortar {
                    contestar = None;
                }
            },
        );
        assert_eq!(medidas, [Medida::ReiniciarGpu, Medida::Abortar]);
    }

    #[test]
    fn sin_memoria_no_se_toca_nada() {
        let (preguntar, _fuente) = ping::make_ping().expect("eventfd");
        let (contestar, respuestas) = std::sync::mpsc::channel::<()>();
        let contestar = std::cell::RefCell::new(Some(contestar));
        let vueltas = std::cell::Cell::new(0);
        let ahogado = || {
            vueltas.set(vueltas.get() + 1);
            if vueltas.get() > TRAMOS_ABORTO * 2 {
                contestar.take();
            }
            true
        };
        vigilar(&preguntar, &respuestas, (CORTO, CORTO), ahogado, |m| {
            panic!("no debía actuar: {m:?}")
        });
    }

    #[test]
    fn un_bucle_que_contesta_no_provoca_nada() {
        let mut bucle: EventLoop<u32> = EventLoop::try_new().expect("bucle");
        let (preguntar, fuente) = ping::make_ping().expect("eventfd");
        let (contestar, respuestas) = std::sync::mpsc::channel();
        let ficha = bucle
            .handle()
            .insert_source(fuente, move |_, _, vistas| {
                *vistas += 1;
                let _ = contestar.send(());
            })
            .expect("fuente");
        let hilo = std::thread::spawn(move || {
            let mut medidas = Vec::new();
            vigilar(
                &preguntar,
                &respuestas,
                (CORTO, Duration::from_millis(500)),
                || false,
                |m| medidas.push(m),
            );
            medidas
        });
        let mut vistas = 0;
        while vistas < 5 {
            bucle.dispatch(None, &mut vistas).expect("vuelta");
        }
        bucle.handle().remove(ficha);
        assert!(hilo.join().expect("vigía").is_empty());
    }

    #[test]
    fn el_alcance_del_reinicio_sale_del_driver() {
        let de = |d: &[&str]| alcance_de(&d.iter().map(|d| d.to_string()).collect::<Vec<_>>());
        assert_eq!(de(&["xe"]), Alcance::Conserva);
        assert_eq!(de(&["i915", "nvidia"]), Alcance::Conserva);
        assert_eq!(de(&["amdgpu"]), Alcance::CierraSesion);
        assert_eq!(de(&["i915", "amdgpu"]), Alcance::CierraSesion);
        assert_eq!(de(&["nouveau"]), Alcance::SoloPantalla);
        assert_eq!(de(&["virtio-pci"]), Alcance::SoloPantalla);
        assert_eq!(de(&[]), Alcance::SoloPantalla);
    }

    #[test]
    fn la_presion_de_memoria_se_lee_del_formato_del_kernel() {
        let calma = "some avg10=0.00 avg60=0.03 avg300=0.01 total=4324503\n\
                     full avg10=0.00 avg60=0.03 avg300=0.01 total=2997047\n";
        assert!(!sin_memoria(calma));
        assert!(sin_memoria(
            &calma.replace("full avg10=0.00", "full avg10=63.21")
        ));
        // Que unos pocos esperen no es que esté todo parado.
        assert!(!sin_memoria(
            &calma.replace("some avg10=0.00", "some avg10=80.00")
        ));
        assert!(!sin_memoria(""));
    }

    #[test]
    #[ignore = "necesita el systemd de usuario de la sesión"]
    fn aislar_mueve_el_proceso_a_app_slice() {
        let mut hijo = std::process::Command::new("sleep")
            .arg("20")
            .spawn()
            .expect("sleep");
        aislar(hijo.id(), Some("sleep 20"));
        let esperado = format!("/app.slice/app-sleep-{}.scope", hijo.id());
        let movido = (0..40).any(|_| {
            std::thread::sleep(Duration::from_millis(50));
            std::fs::read_to_string(format!("/proc/{}/cgroup", hijo.id()))
                .is_ok_and(|c| c.trim_end().ends_with(&esperado))
        });
        hijo.kill().expect("matar sleep");
        hijo.wait().expect("recoger sleep");
        assert!(movido, "sigue en el grupo de la sesión");
    }

    #[test]
    fn el_grupo_de_cada_app_lleva_su_nombre() {
        assert_eq!(
            nombre_scope(Some("firefox --new-window"), 7),
            "app-firefox-7.scope"
        );
        assert_eq!(
            nombre_scope(Some("/opt/Vesktop/vesktop %U"), 8),
            "app-vesktop-8.scope"
        );
        assert_eq!(nombre_scope(Some("'mi app'"), 9), "app-mi-9.scope");
        assert_eq!(nombre_scope(None, 10), "app-app-10.scope");
    }
}

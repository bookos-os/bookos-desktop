//! Compositor Wayland de BookOS.
//!
//! Hito H1: arranca, publica el socket, muestra clientes xdg-shell y no gasta
//! CPU cuando no pasa nada.

mod accesibilidad;
mod ajustes;
mod inhibir;
mod apariencia;
mod archivos;
mod arranque;
mod atenuacion;
mod audio_compartir;
mod autenticar;
mod backend;
mod banda;
mod brillo;
mod brillo_auto;
mod captura;
mod cierre;
mod conmutador;
mod cuentagotas;
mod cursor;
mod decoracion;
mod desenfoque;
mod fuente_cristal;
#[cfg(feature = "udev")]
mod drminfo;
mod emision;
mod emojis;
mod escritorios;
mod extras;
mod fondo;
mod fundido;
mod esquinas;
mod genio;
#[cfg(feature = "udev")]
mod cinco_dedos;
mod gestor_archivos;
mod gestos;
mod gtk;
mod handlers;
mod input;
mod keybinds;
mod locale1;
mod luz_nocturna;
mod metricas;
mod miniatura_captura;
mod multimedia;
mod multitarea;
mod multitarea_tactil;
mod raya;
mod notificaciones;
mod pantallas;
mod polkit;
mod portal;
mod portapapeles;
mod publicar;
mod pw;
mod salvapantallas;
mod selftest;
mod shell;
mod state;
mod tactil;
mod teclado;
mod teclas_accesibles;
mod teclas;
mod ventanas;
mod vigia;
mod xwayland;

use smithay::reexports::calloop::EventLoop;
use smithay::reexports::wayland_server::Display;

use crate::state::{BookosComp, Modo};

// 0.1.0
// modified 0.1.1 -- modo --kiosko, umbral de mmap fijo (70,4 → 52,3 MB anónimos) y ayuda con los atajos nuevos
fn main() -> anyhow::Result<()> {
    // Los búferes del shell y del fondo son reservas de 1 a 21 MB que van y
    // vienen (abrir el launchpad son 30 MB). glibc sube solo su umbral de mmap
    // hasta 32 MB en cuanto se libera la primera, y desde ahí todas salen del
    // heap de `brk`, que no encoge mientras quede algo vivo por encima. Con el
    // umbral fijo cada una es un mmap propio y vuelve al sistema al soltarla.
    // Medido en anidado tras abrir y cerrar launchpad, centro y buscador:
    // 70,4 MB anónimos sin esto, 52,3 con ello. A 128 KiB daba lo mismo (51,7)
    // y metía en mmap la máscara que el panel reserva en cada pintado.
    // SAFETY: mallopt solo toca parámetros del asignador y aún no hay hilos.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 1 << 20) };

    init_tracing();

    // Los argumentos se leen **antes** de construir nada. `--drm-info` y
    // `--help` tienen que poder ejecutarse sin abrir el socket Wayland ni crear
    // un asiento; si no, consultar el hardware tendría efectos secundarios.
    let mut fullscreen = false;
    let mut modo = Modo::Escritorio;
    let mut client = None;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--fullscreen" | "-f" => fullscreen = true,
            "--kiosko" => modo = Modo::Kiosko { salida: None, greeter: false },
            "--greeter" => modo = Modo::Kiosko { salida: None, greeter: true },
            #[cfg(feature = "udev")]
            "--drm-info" => return drminfo::run(),
            #[cfg(not(feature = "udev"))]
            "--drm-info" => anyhow::bail!("--drm-info requiere una compilación con udev"),
            "--cursor-info" => return cursor::info(),
            // Igual que --drm-info, pero para el otro lado del escritorio: qué
            // está leyendo el panel ahora mismo. Sirve para saber si un estado
            // no se ve porque no se dibuja o porque esta máquina no lo tiene.
            "--panel-info" => {
                println!("{:#?}", bookos_shell::PanelData::read());
                return Ok(());
            }
            "--help" | "-h" => {
                println!(
                    "Uso: bookos-comp [--fullscreen] [--kiosko | --greeter] [programa]\n\n\
                       --fullscreen, -f   ocupa toda la pantalla (previsualizar el DE)\n\
                       --kiosko           solo el programa, a pantalla completa: sin escritorio,\n\
                                          atajos ni gestos; termina con él y con su código\n\
                       --greeter          modo quiosco para la pantalla de acceso con relevo KMS\n\
                       --drm-info         enumera GPU y pantallas y sale (no toca nada)\n\
                       --panel-info       enseña los estados que lee el panel y sale\n\
                       --cursor-info      dice qué fichero resuelve cada cursor y sale\n\
                       programa           cliente que lanzar dentro (p. ej. konsole)\n\n\
                     Atajos (mantén Meta un segundo para verlos en pantalla):\n  \
                       Meta               abrir o cerrar el launchpad\n  \
                       Meta+Espacio       buscar aplicaciones, comandos y estados\n  \
                       Meta+Z / Meta+X    menú de BookOS / centro de control\n  \
                       Meta+E             archivos\n  \
                       Meta+Return        abrir un terminal (BOOKOS_TERMINAL, bookos-shell por defecto)\n  \
                       Ctrl+Alt+T         lo mismo\n  \
                       Meta+.             abrir o cerrar el selector de emojis\n  \
                       Meta+,             abrir o cerrar el historial del portapapeles\n  \
                       Meta+Alt+A         asistente, si está instalado; mantenida, habla hasta soltarla\n  \
                       Alt+Tab            elegir aplicación por icono\n  \
                       Meta+Tab           elegir ventana por previsualización\n  \
                       Meta+Q / F / H     cerrar / maximizar o restaurar / minimizar la ventana\n  \
                       Meta+flechas       encajar en media pantalla; otra flecha, en un cuarto\n  \
                       Meta+Alt+T         siempre encima\n  \
                       Alt+F3             menú de la ventana\n  \
                       Meta+W             vista de escritorios\n  \
                       Meta+1..5          ir a ese escritorio\n  \
                       Meta+Ctrl+←/→      escritorio anterior o siguiente (con Mayús, llevar la ventana)\n  \
                       Meta+Ctrl+D        ver el escritorio\n  \
                       Impr, Meta+Mayús+S captura de pantalla\n  \
                       Meta+Alt+C         cuentagotas: copiar el color de la pantalla\n  \
                       Meta+P             pantallas y proyección\n  \
                       Meta+L             bloquear\n  \
                       Meta+Esc           apagar, reiniciar o suspender\n  \
                       Ctrl+Alt+Supr      cerrar sesión\n  \
                       Meta+Alt+B         el panel: esquivar ventanas o siempre visible\n  \
                       Meta+Alt+D         lo mismo para el dock\n  \
                       Meta+Alt+O         apagar solo las pantallas, sin suspender\n  \
                       Meta+Alt+S         poner el salvapantallas; cualquier tecla lo quita\n  \
                       Meta+Alt+Mayús+S   lo mismo, con el otro estilo (estela o rebote)\n  \
                       Meta+arrastrar     mover la ventana (botón derecho: redimensionar)\n  \
                       arrastrar al borde encaja: los lados dan mitades y las esquinas cuartos\n\n\
                     Solo en sesión real (TTY):\n  \
                       Ctrl+Alt+F1..F12   cambiar de terminal virtual\n  \
                       Meta+Ctrl+Mayús+B  reiniciar los gráficos\n  \
                       Meta+Alt+Retroceso terminar el compositor\n\n\
                     Salir del modo pantalla completa: cierra la ventana con la tecla\n\
                     de tu compositor anfitrión, o mata el proceso desde otra TTY."
                );
                return Ok(());
            }
            other => client = Some(other.to_string()),
        }
    }
    if modo.kiosko() && client.is_none() {
        anyhow::bail!("--kiosko necesita el programa que alojar");
    }

    // Dentro de una sesión gráfica solo tiene sentido el backend anidado; en un
    // TTY, solo el real. Elegirlo solo evita el error más típico al probar.
    //
    // Se mira antes de crear el estado, porque el backend anidado necesita el
    // WAYLAND_DISPLAY del anfitrión y nosotros publicamos el nuestro al
    // construir `BookosComp`. Ese orden ya provocó un bloqueo: winit acababa
    // conectándose a nuestro propio socket y esperándose a sí mismo. La
    // variable nunca se toca en el entorno del proceso; a los clientes se les
    // pasa con `Command::env`.
    let anidado =
        std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();

    let mut event_loop: EventLoop<BookosComp> = EventLoop::try_new()?;
    let display: Display<BookosComp> = Display::new()?;
    // Con los 4 KB de fábrica, libwayland expulsa a la aplicación que se atasca
    // un momento mientras se mueve el ratón: la Tienda se cerraba al cambiar de
    // canal («Data too big for buffer (4088 + 20 > 4096)»). Es un tope y no una
    // reserva: el búfer solo crece en quien no está leyendo.
    display.handle().set_default_max_buffer_size(1024 * 1024);
    let mut state = BookosComp::new(&mut event_loop, display, modo)?;
    // Antes de arrancar el backend: XWayland tarda en estar listo y así el
    // servidor va calentando mientras se inicializa la GPU, en vez de sumar su
    // arranque al primer programa X11 que se lance. El kiosko aloja un
    // programa Wayland conocido: no lo necesita.
    if !modo.kiosko() {
        xwayland::arrancar(&mut state);
    }

    if anidado {
        #[cfg(feature = "winit")]
        backend::winit::run(&mut event_loop, &mut state, client, fullscreen)?;
        #[cfg(not(feature = "winit"))]
        {
            let _ = fullscreen;
            anyhow::bail!("compilado sin soporte para el backend anidado (feature `winit`)");
        }
    } else {
        #[cfg(feature = "udev")]
        backend::udev::run(&mut event_loop, &mut state, client)?;
        #[cfg(not(feature = "udev"))]
        anyhow::bail!("compilado sin soporte para el backend DRM/KMS (feature `udev`)");
    }
    // El código del programa alojado es el del compositor: la unidad que
    // lanzó el kiosko tiene que saber si el asistente falló.
    if let Modo::Kiosko {
        salida: Some(codigo),
        ..
    } = state.modo
        && codigo != 0
    {
        std::process::exit(codigo);
    }
    Ok(())
}

// 0.1.0
fn init_tracing() {
    use tracing_subscriber::EnvFilter;
    // usvg avisa por cada `marker-start: none` de los SVG de Breeze — decenas de
    // líneas por icono, y no es un problema nuestro ni suyo: el icono se
    // rasteriza bien. Se silencian por debajo de error, pero RUST_LOG sigue
    // mandando si algún día hace falta verlas.
    const DEFAULT: &str = "info,usvg=error,resvg=error";
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

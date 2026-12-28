mod ipc;
mod protocolo;
mod sistema;
mod usuarios;
mod vista;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bookos_shell::bloqueo::Peticion;
use bookos_shell::tema::{self, Transicion};
use bookos_shell::{Battery, Icono, Link, Network, Shell, Superficies};
use iced::{Point, Size, Subscription, Task, Theme};

use protocolo::{AuthMessageType, ErrorType, Request, Response};
use sistema::{EstadoBateria, EstadoWifi, Idioma, RedWifi};
use usuarios::Persona;

const SACUDIDA: Duration = Duration::from_millis(520);
/// Lo que hay que mover el ratón, en lógicos, para que sea arrastre y no clic.
const UMBRAL_ARRASTRE: f32 = 10.0;
/// Lo que se arrastra, en lógicos, para pasar una cuenta.
const PASO_ARRASTRE: f32 = 116.0;
/// Un touchpad manda decenas de avisos por gesto: tras un paso, la rueda calla
/// este rato para que un gesto sea una cuenta y no cinco.
const PAUSA_RUEDA: Duration = Duration::from_millis(260);

// 0.1.1
// modified 0.2.4 -- el prototipo comparte el fondo sin abrir otro compositor
fn main() -> anyhow::Result<()> {
    let mut previa = false;
    let mut prototipo_relevo = false;
    let relevo_entorno = std::env::var_os("BOOKOS_GREETER_RELEVO").is_some();
    let compositor_escala = std::env::var_os("BOOKOS_COMPOSITOR_ESCALA").is_some();
    let listo_ruta = std::env::var_os("BOOKOS_GREETER_LISTO").map(PathBuf::from);
    let mut sesion = "/usr/local/bin/bookos-session".to_string();
    let mut argumentos = std::env::args().skip(1);
    while let Some(argumento) = argumentos.next() {
        match argumento.as_str() {
            "--preview" => previa = true,
            "--prototipo-relevo" if cfg!(debug_assertions) => prototipo_relevo = true,
            "--session" => {
                sesion = argumentos
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("Falta la ruta de sesión"))?;
                anyhow::ensure!(
                    std::path::Path::new(&sesion).is_absolute(),
                    "La sesión debe tener una ruta absoluta"
                );
            }
            "--help" | "-h" => {
                println!(
                    "Uso: bookos-greeter [--preview] [--session /ruta/bookos-session]\n\nSin --preview requiere Greetd y su variable GREETD_SOCK.\nLa vista previa no autentica ni inicia sesiones."
                );
                return Ok(());
            }
            _ => anyhow::bail!("Argumento desconocido: {argumento}"),
        }
    }
    anyhow::ensure!(
        !prototipo_relevo || !previa,
        "El prototipo requiere el socket de prueba"
    );
    let fondo_relevo = if prototipo_relevo {
        Some(PathBuf::from(
            std::env::var_os("BOOKOS_PROTO_RELEVO_FONDO")
                .ok_or_else(|| anyhow::anyhow!("Falta el fondo del prototipo"))?,
        ))
    } else {
        None
    };
    let socket = if previa {
        None
    } else {
        let variable = if prototipo_relevo {
            "BOOKOS_PROTO_RELEVO_SOCKET"
        } else {
            "GREETD_SOCK"
        };
        let ruta = std::env::var_os(variable)
            .ok_or_else(|| anyhow::anyhow!("Falta {variable}; usa --preview para ver la interfaz"))?;
        anyhow::ensure!(
            std::path::Path::new(&sesion).is_file(),
            "No existe el programa de sesión: {sesion}"
        );
        Some(PathBuf::from(ruta))
    };
    let mut ventana = iced::window::Settings {
        size: Size::new(1280.0, 800.0),
        position: iced::window::Position::Centered,
        decorations: previa,
        exit_on_close_request: previa,
        fullscreen: prototipo_relevo,
        ..Default::default()
    };
    if prototipo_relevo {
        ventana.platform_specific.application_id = "org.bookos.PrototipoRelevo".into();
    }
    iced::application(
        move || {
            let mut personas = if let Some(fondo) = &fondo_relevo {
                let mut persona =
                    Persona::nueva("prueba", "Prueba", None, &usuarios::raiz_publicada());
                // Softbuffer presenta XRGB en Wayland. Usar el mismo fondo
                // en ambas vistas evita que el alfa descartado se vea negro.
                persona.apariencia.fondo = Some(fondo.clone());
                vec![persona]
            } else {
                usuarios::leer()
            };
            if previa {
                // Con una sola cuenta la fila no tiene vecinas que mover.
                for nombre in ["Laura", "Álvaro"]
                    .iter()
                    .skip(personas.len().saturating_sub(1))
                {
                    personas.push(Persona::nueva(
                        &nombre.to_lowercase(),
                        nombre,
                        None,
                        &usuarios::raiz_publicada(),
                    ));
                }
            }
            let (mut acceso, inicio) = Acceso::nuevo(socket.clone(), sesion.clone(), personas);
            acceso.prototipo_relevo = prototipo_relevo;
            acceso.relevo = prototipo_relevo || relevo_entorno;
            acceso.listo_ruta = listo_ruta.clone();
            if compositor_escala {
                acceso.escala_fijada = true;
                acceso.escala = 1.0;
            }
            (acceso, inicio)
        },
        Acceso::actualizar,
        Acceso::vista,
    )
    .title(|a: &Acceso| {
        a.idioma
            .t("BookOS · Iniciar sesión", "BookOS · Sign in")
            .to_string()
    })
    .theme(tema_iced)
    .subscription(Acceso::suscripcion)
    .window(ventana)
    .run()?;
    Ok(())
}


// 0.1.1
fn tema_iced(_: &Acceso) -> Theme {
    Theme::custom(
        "BookOS",
        iced::theme::Palette {
            background: vista::FONDO,
            text: iced::Color::WHITE,
            primary: tema::acento(),
            success: tema::verde(),
            warning: tema::amarillo(),
            danger: tema::rojo(),
        },
    )
}

// 0.1.1
fn entrada(
    evento: iced::Event,
    estado: iced::event::Status,
    _: iced::window::Id,
) -> Option<Mensaje> {
    use iced::keyboard::{Event as Tecla, Key, key::Named};
    use iced::{Event, mouse, touch};
    let libre = estado == iced::event::Status::Ignored;
    match evento {
        Event::Mouse(mouse::Event::CursorMoved { position }) => {
            Some(Mensaje::Puntero(Some(position)))
        }
        Event::Mouse(mouse::Event::CursorLeft) => Some(Mensaje::Puntero(None)),
        Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) if libre => {
            Some(Mensaje::Pulsar(None))
        }
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => Some(Mensaje::Soltar),
        Event::Mouse(mouse::Event::WheelScrolled { delta }) if libre => {
            // Una muesca de rueda es un paso entero; el touchpad se acumula.
            let (x, y, paso) = match delta {
                mouse::ScrollDelta::Lines { x, y } => (x, y, 16.0),
                mouse::ScrollDelta::Pixels { x, y } => (x, y, 1.0),
            };
            Some(Mensaje::Rueda(
                -paso * if x.abs() > y.abs() { x } else { y },
            ))
        }
        Event::Touch(touch::Event::FingerPressed { position, .. }) if libre => {
            Some(Mensaje::Pulsar(Some(position)))
        }
        Event::Touch(touch::Event::FingerMoved { position, .. }) => {
            Some(Mensaje::Puntero(Some(position)))
        }
        Event::Touch(touch::Event::FingerLifted { .. } | touch::Event::FingerLost { .. }) => {
            Some(Mensaje::Soltar)
        }
        Event::Keyboard(Tecla::KeyPressed {
            key,
            modifiers,
            text,
            ..
        }) => {
            if let Key::Named(Named::CapsLock) = key {
                return Some(Mensaje::AlternarMayusculas);
            }
            if modifiers.alt() && modifiers.shift() {
                return Some(Mensaje::SiguienteTeclado);
            }
            match key {
                // El campo de texto se queda con Esc para soltar el foco; aquí
                // tiene que cancelar igual, o haría falta pulsarlo dos veces.
                Key::Named(Named::Escape) => Some(Mensaje::Cancelar),
                Key::Named(Named::Tab) if libre && modifiers.shift() => {
                    Some(Mensaje::FocoAnterior)
                }
                Key::Named(Named::Tab) if libre => Some(Mensaje::FocoSiguiente),
                Key::Named(Named::Enter) if libre => Some(Mensaje::Continuar),
                // El campo se queda las flechas aunque esté vacío, así que no se
                // mira `libre`: decide `actualizar`, que sabe si hay algo escrito.
                Key::Named(Named::ArrowLeft) => Some(Mensaje::Flecha(-1)),
                Key::Named(Named::ArrowRight) => Some(Mensaje::Flecha(1)),
                _ => text.map(|t| Mensaje::TeclaTexto(t.to_string(), modifiers.shift())),
            }
        }
        _ => None,
    }
}

/// Un aviso al empezar cada minuto. iced no trae temporizador con el ejecutor
/// de hilos, y despertar cada segundo para un reloj sin segundos sobra.
// 0.1.1
fn minutos() -> iced::futures::channel::mpsc::UnboundedReceiver<Mensaje> {
    let (envio, recepcion) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        loop {
            let segundos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() % 60);
            std::thread::sleep(Duration::from_secs(60 - segundos));
            if envio.unbounded_send(Mensaje::Tic).is_err() {
                return;
            }
        }
    });
    recepcion
}

/// Lo que deja `pam_bookos_huella` sobre la huella y lo que pregunta. Están
/// repetidos de `crates/bookos-pam-huella`: el módulo es una biblioteca de C
/// (`cdylib`) y no se puede usar como dependencia.
const ESTADO_HUELLA: &str = "/run/bookos-huella/estado";
pub(crate) const PREGUNTA_HUELLA: &str = "Contraseña o huella";

/// Vigila lo que el módulo PAM dice de la huella mientras greetd pregunta la
/// contraseña. Cada 100 ms y no con inotify: es un fichero que cambia dos o
/// tres veces por intento, y el chip ya tarda ~50 ms en decir que casa.
// añadido en la 0.2.0
fn huella() -> iced::futures::channel::mpsc::UnboundedReceiver<Mensaje> {
    let (envio, recepcion) = iced::futures::channel::mpsc::unbounded();
    std::thread::spawn(move || {
        let mut visto = String::new();
        // Se acaba cuando iced suelta la suscripción y con ella el receptor.
        while !envio.is_closed() {
            if let Ok(ahora) = std::fs::read_to_string(ESTADO_HUELLA)
                && ahora != visto
            {
                visto = ahora;
                if envio
                    .unbounded_send(Mensaje::Huella(visto.clone()))
                    .is_err()
                {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    recepcion
}

#[derive(Clone, Copy, Debug)]
enum Operacion {
    Autenticar,
    Iniciar,
    Cancelar,
}

enum Estado {
    Usuario,
    Pregunta { texto: String, tipo: TipoEntrada },
    Aviso(String),
    Ocupado(Operacion),
}

#[derive(PartialEq, Eq)]
enum FaseCarga {
    EsperandoDibujo,
    Dibujada,
    ArranquePendiente,
    Cediendo,
}

struct CargaSesion {
    desde: Instant,
    fase: FaseCarga,
    /// Cuándo confirmó PAM. Desde ahí el fondo se oscurece hasta negro (o se
    /// retira el velo en modo relevo), y el VT no se cede hasta completarse.
    confirmado: Option<Instant>,
}

impl CargaSesion {
    /// Avance tras confirmar PAM, de 0 a 1.
    // añadido en la 0.2.4
    fn progreso_confirmado(&self, ahora: Instant) -> f32 {
        self.confirmado.map_or(0.0, |desde| {
            if tema::efectos_reducidos() {
                1.0
            } else {
                tema::C_ENTRADA.eval(tema::avance(
                    ahora.saturating_duration_since(desde),
                    tema::D_PAGINA,
                ))
            }
        })
    }

    // añadido en la 0.2.4
    fn puede_ceder(&self, ahora: Instant) -> bool {
        self.confirmado.is_some() && self.progreso_confirmado(ahora) >= 1.0
    }
}

#[derive(Clone, Copy)]
enum TipoEntrada {
    Visible,
    Secreta,
}

#[derive(Clone)]
enum Respuesta {
    Confirmado,
    Pregunta { texto: String, tipo: TipoEntrada },
    Aviso(String),
    Rechazo { auth: bool, detalle: String },
}

impl From<Response> for Respuesta {
    // 0.1.1
    fn from(respuesta: Response) -> Self {
        match respuesta {
            Response::Success => Self::Confirmado,
            Response::AuthMessage {
                auth_message_type,
                auth_message,
            } => match auth_message_type {
                AuthMessageType::Secret => Self::Pregunta {
                    texto: auth_message,
                    tipo: TipoEntrada::Secreta,
                },
                AuthMessageType::Visible => Self::Pregunta {
                    texto: auth_message,
                    tipo: TipoEntrada::Visible,
                },
                AuthMessageType::Info | AuthMessageType::Error => Self::Aviso(auth_message),
            },
            Response::Error {
                error_type,
                description,
            } => Self::Rechazo {
                auth: matches!(error_type, ErrorType::AuthError),
                detalle: description,
            },
        }
    }
}

/// Qué tarjeta emergente de la esquina superior derecha está abierta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Idioma,
    Bateria,
    Red,
    Energia,
}

#[derive(Clone)]
enum Mensaje {
    /// Lo que dice `pam_bookos_huella` del lector: `coincide` o
    /// `no-coincide N`.
    Huella(String),
    Usuario(String),
    Respuesta(String),
    Continuar,
    Cancelar,
    FocoAnterior,
    FocoSiguiente,
    Recibido(Operacion, Result<Respuesta, String>),
    Elegir(usize),
    /// Sale de «Otro usuario» y vuelve a la cuenta que estaba elegida.
    VolverALaFila,
    Flecha(i32),
    Rueda(f32),
    Puntero(Option<Point>),
    /// Con el ratón no trae el sitio: es el último `Puntero`.
    Pulsar(Option<Point>),
    Soltar,
    /// Qué cuentas tienen la sesión abierta.
    Abiertas(Vec<String>),
    /// Si se pudo saltar a la sesión abierta de esa cuenta.
    SesionRecuperada(String, bool),
    /// El fondo sin velo, para el relevo.
    FondoLimpio(Option<usuarios::Fondo>),
    Pantalla(Size),
    Fondo(usize, (u32, u32), Option<usuarios::Fondo>),
    Densidad(f32),
    AbrirPanel(Option<Panel>),
    ElegirTeclado(String),
    SiguienteTeclado,
    ElegirIdioma(Idioma),
    AlternarMostrarClave,
    AlternarMayusculas,
    TeclaTexto(String, bool),
    PerfilEnergia(String),
    BateriaActualizada(EstadoBateria),
    WifiEstado(EstadoWifi),
    WifiAlternar(bool),
    WifiRefrescar,
    WifiElegir(usize),
    WifiClave(String),
    WifiConectar,
    WifiCancelarClave,
    WifiDesconectar,
    Energia(Peticion),
    ConfirmarFoco(bool),
    ConfirmarEnergia(bool),
    /// El error de systemctl, si lo hubo.
    EnergiaHecha(Option<String>),
    Tic,
    Fotograma,
    FotogramaCarga(Instant),
}

#[cfg(test)]
mod tests;

impl std::fmt::Debug for Mensaje {
    // 0.1.1
    fn fmt(&self, formato: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Iced puede incluir los mensajes en diagnósticos; nunca volcamos la
        // respuesta a PAM ni la contraseña Wi-Fi, aunque se dibujen como puntos.
        formato.write_str(match self {
            Self::Usuario(_) => "Usuario",
            Self::Respuesta(_) => "Respuesta reservada",
            Self::WifiClave(_) => "Clave Wi-Fi reservada",
            Self::TeclaTexto(..) => "Tecla reservada",
            Self::Continuar => "Continuar",
            Self::Cancelar => "Cancelar",
            Self::FocoAnterior => "Foco anterior",
            Self::FocoSiguiente => "Foco siguiente",
            Self::Recibido(..) => "Respuesta de greetd",
            _ => "Interfaz",
        })
    }
}

/// La fila de cuentas, agarrada con el ratón o el dedo.
struct Arrastre {
    x: f32,
    /// Dónde estaba la fila al agarrarla, en cuentas.
    posicion: f32,
    movido: bool,
    /// Los últimos puntos, para saber con qué velocidad se suelta.
    rastro: Vec<(Instant, f32)>,
}

/// Qué partes de la pantalla van con tinta oscura porque la foto es clara ahí.
#[derive(Clone, Copy, Default)]
struct Tintas {
    reloj: bool,
    estado: bool,
    acceso: bool,
    esquina: bool,
}

/// Posición, tamaño, radio y velo de un cristal ya recortado.
type ClaveVidrio = ((i32, i32), (u32, u32), u32, [u8; 4]);

struct Acceso {
    cliente: Option<ipc::Cliente>,
    prototipo_relevo: bool,
    relevo: bool,
    listo_ruta: Option<PathBuf>,
    sesion: String,
    personas: Vec<Persona>,
    usuario: String,
    respuesta: String,
    mostrar_respuesta: bool,
    caps_lock: bool,
    estado: Estado,
    error: Option<String>,
    /// El nombre se escribe a mano en vez de elegirse de la lista.
    manual: bool,
    /// Ya se contestó a PAM en esta conversación. Un rechazo después de eso es
    /// una contraseña mala y se vuelve a preguntar; uno antes es que la cuenta
    /// no puede entrar, y repetirlo sería un bucle.
    respondido: bool,
    /// Hay una petición a greetd sin contestar. Nunca hay dos: con la segunda
    /// en cola, no se sabría de cuál es cada respuesta.
    en_vuelo: bool,
    /// Se cambió de cuenta con una petición en vuelo: su respuesta es de la
    /// cuenta anterior y se tira.
    caducada: bool,
    /// La cuenta elegida de la fila.
    señalada: usize,
    /// De quién son el tema y el fondo que se ven.
    de: usize,
    /// Qué cuenta está en el centro. A medio camino, un número con decimales.
    fila: Transicion,
    arrastre: Option<Arrastre>,
    puntero: Point,
    rueda: f32,
    rueda_en: Option<Instant>,
    abiertas: Vec<String>,
    menu: Transicion,
    pulgar: Transicion,
    wifi_switch: Transicion,
    idioma_pulgar: Transicion,
    menu_desde: Option<(Instant, bool)>,
    panel_abierto: Option<Panel>,
    panel_visible: Option<Panel>,
    confirmacion: Option<(Peticion, bool)>,
    ultimo_escritos: usize,
    comprobando_desde: Option<Instant>,
    carga_sesion: Option<CargaSesion>,
    hora: String,
    fecha: String,
    pila: Option<Battery>,
    bateria: Option<(Icono, String, iced::Color)>,
    tintas: Tintas,
    bateria_detalle: EstadoBateria,
    red: Option<Network>,
    wifi_estado: EstadoWifi,
    wifi_cargando: bool,
    wifi_conectar_a: Option<String>,
    wifi_clave: String,
    wifi_error: Option<String>,
    idioma: Idioma,
    teclado_base: String,
    teclado_codigo: String,
    teclado: Option<String>,
    ultima_tecla: Option<(String, bool, Instant)>,
    /// Tamaño de la ventana en las unidades de iced: píxeles en cage.
    pantalla: Size,
    /// Por cuánto se multiplica cada medida de la vista.
    ///
    /// No es el `scale_factor` de iced a propósito: con él, tiny-skia pinta
    /// todo a través de una transformación y pierde el camino rápido de copia.
    /// Medido a 2880×1800, el fondo solo costaba 28 ms por fotograma.
    escala: f32,
    escala_fijada: bool,
    /// Píxeles por unidad de iced: 1 en cage, 2 en una ventana de vista previa
    /// dentro de una sesión a escala 2.
    densidad: f32,
    fondo: Option<usuarios::Fondo>,
    fondo_pedido: Option<(usize, (u32, u32))>,
    /// De qué cuenta es el fondo puesto: solo se funde al cambiar de cuenta, no
    /// al rehacerlo a otro tamaño.
    fondo_de: usize,
    /// El fondo de antes, mientras el nuevo aparece encima. El fundido no empieza
    /// hasta que la fila se para: mezclar dos fondos a 2880×1800 cuesta 56 ms por
    /// fotograma (medido) y la fila iría a tirones.
    fondo_previo: Option<(usuarios::Fondo, Option<Instant>)>,
    fondo_limpio: Option<usuarios::Fondo>,
    vidrios: std::cell::RefCell<Vec<(ClaveVidrio, iced::widget::image::Handle)>>,
    entrada_desde: Instant,
    cambio_desde: Instant,
    /// Cuándo volvió el formulario tras la carga (contraseña mal, otra
    /// pregunta de PAM): repite la entrada escalonada y quita el atenuado,
    /// sin el velo negro del arranque, que sería un fogonazo.
    vuelta_desde: Option<Instant>,
    /// Lo negra que estaba la pantalla al empezar a volver.
    negro_al_volver: f32,
    fallo_desde: Option<Instant>,
    flecha: Icono,
    huella: Icono,
    wifi: Icono,
    encendido: Icono,
    tecla: Icono,
    ojo: Icono,
    ojo_tachado: Icono,
    comprobado: Icono,
}

impl Acceso {
    // 0.1.1
    // modified 0.2.4 -- la vuelta solo puede empezar después de una carga
    fn nuevo(
        socket: Option<PathBuf>,
        sesion: String,
        personas: Vec<Persona>,
    ) -> (Self, Task<Mensaje>) {
        let ahora = Instant::now();
        bookos_shell::marca::aplicar_canal(bookos_shell::marca::Canal::leer());
        let previa = socket.is_none();
        let idioma = Idioma::detectar();
        let teclado_base = sistema::teclado_inicial();
        let mut acceso = Self {
            cliente: socket.map(ipc::Cliente::nuevo),
            prototipo_relevo: false,
            relevo: false,
            listo_ruta: None,
            sesion,
            manual: personas.is_empty(),
            personas,
            usuario: String::new(),
            respuesta: String::new(),
            mostrar_respuesta: false,
            caps_lock: false,
            estado: Estado::Usuario,
            error: None,
            respondido: false,
            en_vuelo: false,
            caducada: false,
            señalada: 0,
            de: 0,
            fila: Transicion::nueva(0.0, tema::M_SUAVE),
            arrastre: None,
            puntero: Point::ORIGIN,
            rueda: 0.0,
            rueda_en: None,
            abiertas: if previa {
                Vec::new()
            } else {
                sistema::sesiones_abiertas()
            },
            menu: Transicion::nueva(0.0, tema::M_SUAVE),
            pulgar: Transicion::nueva(1.0, tema::M_SEGMENTADO),
            wifi_switch: Transicion::nueva(1.0, tema::M_RAPIDO),
            idioma_pulgar: Transicion::nueva(
                if matches!(idioma, Idioma::En) { 1.0 } else { 0.0 },
                tema::M_SEGMENTADO,
            ),
            menu_desde: None,
            panel_abierto: None,
            panel_visible: None,
            confirmacion: None,
            ultimo_escritos: 0,
            comprobando_desde: None,
            carga_sesion: None,
            hora: Shell::hora_bloqueo(),
            fecha: idioma.fecha_hoy(),
            pila: None,
            bateria: None,
            tintas: Tintas::default(),
            bateria_detalle: EstadoBateria {
                dato: None,
                tope: None,
                perfil: "balanced".into(),
                perfiles_disponibles: vec![
                    "power-saver".into(),
                    "balanced".into(),
                    "performance".into(),
                ],
            },
            red: None,
            wifi_estado: if previa {
                EstadoWifi {
                    encendida: true,
                    cable: false,
                    ssid_actual: Some("BookOS-5G".into()),
                    redes: vec![
                        RedWifi {
                            ssid: "BookOS-5G".into(),
                            senal: 92,
                            activa: true,
                            segura: true,
                            guardada: true,
                        },
                        RedWifi {
                            ssid: "Invitados".into(),
                            senal: 68,
                            activa: false,
                            segura: true,
                            guardada: false,
                        },
                        RedWifi {
                            ssid: "Cafetería".into(),
                            senal: 45,
                            activa: false,
                            segura: false,
                            guardada: false,
                        },
                    ],
                    error: None,
                }
            } else {
                EstadoWifi::default()
            },
            wifi_cargando: false,
            wifi_conectar_a: None,
            wifi_clave: String::new(),
            wifi_error: None,
            idioma,
            teclado: Some(teclado_base.to_uppercase()),
            teclado_codigo: teclado_base.clone(),
            teclado_base,
            ultima_tecla: None,
            pantalla: Size::new(1280.0, 800.0),
            escala: 1.0,
            escala_fijada: previa,
            densidad: 1.0,
            fondo: None,
            fondo_pedido: None,
            fondo_de: 0,
            fondo_previo: None,
            fondo_limpio: None,
            vidrios: std::cell::RefCell::default(),
            entrada_desde: ahora,
            vuelta_desde: None,
            negro_al_volver: 0.0,
            cambio_desde: ahora,
            fallo_desde: None,
            flecha: bookos_shell::icono::desde_svg(bookos_shell::bloqueo::FLECHA),
            huella: bookos_shell::icono::desde_svg(bookos_shell::bloqueo::HUELLA),
            wifi: bookos_shell::icono::desde_svg(bookos_shell::bloqueo::WIFI),
            encendido: bookos_shell::icono::desde_svg(bookos_shell::bloqueo::ENCENDIDO),
            tecla: bookos_shell::icono::propio("teclado")
                .unwrap_or_else(|| bookos_shell::icono::desde_svg(vista::TECLADO)),
            ojo: bookos_shell::icono::propio("ojo")
                .unwrap_or_else(|| bookos_shell::icono::desde_svg(vista::TECLADO)),
            ojo_tachado: bookos_shell::icono::propio("ojo-tachado")
                .unwrap_or_else(|| bookos_shell::icono::desde_svg(vista::TECLADO)),
            comprobado: bookos_shell::icono::propio("comprobado")
                .unwrap_or_else(|| bookos_shell::icono::desde_svg(bookos_shell::bloqueo::FLECHA)),
        };
        acceso.leer_estado();
        acceso.vestir(0);
        let ventana = iced::window::latest().and_then(|id| {
            Task::batch([
                iced::window::size(id).map(Mensaje::Pantalla),
                iced::window::scale_factor(id).map(Mensaje::Densidad),
            ])
        });
        let inicio = if acceso.personas.is_empty() {
            iced::widget::operation::focus("usuario")
        } else {
            let ultima = (!previa)
                .then(sistema::leer_ultimo_usuario)
                .flatten()
                .and_then(|u| acceso.personas.iter().position(|p| p.cuenta == u))
                .unwrap_or(0);
            acceso.fila.fijar(ultima as f32);
            acceso.elegir(ultima)
        };
        (acceso, Task::batch([ventana, inicio]))
    }

    // 0.1.1
    // modificado en la 0.2.0 -- vigila la huella mientras pregunta pam_bookos_huella
    fn suscripcion(&self) -> Subscription<Mensaje> {
        let mut todas = vec![
            iced::event::listen_with(entrada),
            iced::window::resize_events().map(|(_, tamano)| Mensaje::Pantalla(tamano)),
            Subscription::run(minutos),
        ];
        if self.cliente.is_some()
            && matches!(&self.estado, Estado::Pregunta { texto, .. } if texto == PREGUNTA_HUELLA)
        {
            todas.push(Subscription::run(huella));
        }
        if let Some(carga) = &self.carga_sesion {
            if carga.fase != FaseCarga::Dibujada || !tema::efectos_reducidos() {
                todas.push(iced::window::frames().map(Mensaje::FotogramaCarga));
            }
        } else if self.animando() {
            todas.push(iced::window::frames().map(|_| Mensaje::Fotograma));
        }
        Subscription::batch(todas)
    }

    // 0.1.1
    // modified 0.2.4 -- mantiene los fotogramas hasta que entra el último elemento
    fn animando(&self) -> bool {
        let reducidos = tema::efectos_reducidos();
        self.fila.animando()
            || self.menu.animando()
            || self.pulgar.animando()
            || self.wifi_switch.animando()
            || self.idioma_pulgar.animando()
            || (!reducidos
                && (self
                    .menu_desde
                    .is_some_and(|(t, _)| t.elapsed() < tema::D_POPOVER)
                    || self.entrada_desde.elapsed()
                        < Duration::from_millis(180) + tema::D_PAGINA
                    || self.cambio_desde.elapsed() < tema::D_PAGINA
                    || self.fondo_previo.is_some()
                    || self.vuelta_desde.is_some_and(|t| {
                        t.elapsed() < Duration::from_millis(180) + tema::D_PAGINA
                    })
                    || self
                        .comprobando_desde
                        .is_some_and(|t| t.elapsed() < bookos_shell::bloqueo::D_OLA)
                    || self.fallo_desde.is_some_and(|d| d.elapsed() < SACUDIDA)))
    }

    /// La fila atiende al ratón, la rueda y las flechas.
    // añadido en la 0.2.4
    fn fila_viva(&self) -> bool {
        !self.manual
            && self.carga_sesion.is_none()
            && self.confirmacion.is_none()
            && self.panel_abierto.is_none()
    }

    /// La cuenta elegida ya tiene la sesión abierta en otro terminal.
    // añadido en la 0.2.4
    fn sesion_abierta(&self) -> bool {
        !self.manual
            && self
                .personas
                .get(self.señalada)
                .is_some_and(|p| self.abiertas.contains(&p.cuenta))
    }

    /// Se puede escribir la contraseña: o PAM la ha pedido, o está a punto.
    /// Abrir la conversación tarda, y lo tecleado mientras no se puede perder.
    // añadido en la 0.2.4
    fn escribible(&self) -> bool {
        match self.estado {
            Estado::Pregunta { .. } => true,
            Estado::Ocupado(Operacion::Autenticar) => {
                !self.manual && !self.respondido && self.carga_sesion.is_none()
            }
            _ => false,
        }
    }

    // 0.1.1
    fn leer_estado(&mut self) {
        self.pila = Battery::read(false);
        self.red = Network::read();
        self.tintar();
    }

    /// Mira lo clara que es la foto detrás de cada texto suelto.
    // añadido en la 0.2.4
    fn tintar(&mut self) {
        if let Some(fondo) = &self.fondo {
            let (w, h) = (self.pantalla.width.max(1.0), self.pantalla.height.max(1.0));
            let en = |x: f32, y: f32, ancho: f32, alto: f32| {
                fondo.pide_tinta_oscura([x / w, y / h, ancho / w, alto / h])
            };
            let u = self.escala;
            self.tintas = Tintas {
                reloj: {
                    let (x, y, ancho, alto) = self.zona_reloj();
                    en(x, y, ancho, alto)
                },
                estado: en(w - 260.0 * u, 0.0, 260.0 * u, 56.0 * u),
                acceso: en(
                    w / 2.0 - 200.0 * u,
                    self.centro_fila() + 36.0 * u,
                    400.0 * u,
                    170.0 * u,
                ),
                esquina: en(38.0 * u, h - 76.0 * u, 200.0 * u, 44.0 * u),
            };
        }
        self.bateria = self
            .pila
            .as_ref()
            .map(|b| bookos_shell::bloqueo::bateria_foto(b, self.tintas.estado));
    }

    // 0.1.1
    fn fijar_teclado(&mut self, codigo: String) {
        self.teclado_codigo = codigo.trim().to_lowercase();
        self.teclado = (!self.teclado_codigo.is_empty()).then(|| self.teclado_codigo.to_uppercase());
    }

    /// Pone el tema y el acento de una persona. El fondo llega después.
    // 0.1.1
    // modificado en la 0.2.4 -- el acceso debe respetar el material y su excepción de accesibilidad
    fn vestir(&mut self, de: usize) {
        self.de = de;
        let Some(persona) = self.personas.get(de) else {
            return;
        };
        tema::aplicar(persona.apariencia.tema);
        tema::aplicar_acento(persona.apariencia.acento);
        tema::aplicar_efectos_reducidos(persona.apariencia.efectos_reducidos);
        tema::aplicar_alto_contraste(persona.apariencia.alto_contraste);
        tema::aplicar_cristal(persona.apariencia.superficies == Superficies::Cristal);
        tema::aplicar_transparencia_cristal(persona.apariencia.cristal_transparencia);
        if let Some(teclado) = &persona.apariencia.teclado {
            self.fijar_teclado(teclado.clone());
        }
    }

    // 0.1.1
    // modificado en la 0.2.4 -- con el velo y el cristal de esa cuenta
    fn pedir_fondo(&mut self) -> Task<Mensaje> {
        let px = (
            (self.pantalla.width * self.densidad).round() as u32,
            (self.pantalla.height * self.densidad).round() as u32,
        );
        let pedido = (self.de, px);
        if self.fondo_pedido == Some(pedido) || px.0 == 0 || px.1 == 0 {
            return Task::none();
        }
        self.fondo_pedido = Some(pedido);
        self.cargar_fondo(px, true, move |fondo| {
            Mensaje::Fondo(pedido.0, pedido.1, fondo)
        })
    }

    /// En el relevo la sesión recoge la pantalla con el fondo tal cual, así que
    /// el último fotograma no puede llevar el velo. Se pide al enviar la
    /// contraseña para tenerlo cuando PAM conteste.
    // añadido en la 0.2.4
    fn pedir_fondo_limpio(&self) -> Task<Mensaje> {
        match self.fondo_pedido {
            Some((_, px)) if self.relevo => self.cargar_fondo(px, false, Mensaje::FondoLimpio),
            _ => Task::none(),
        }
    }

    // añadido en la 0.2.4 -- sale de `pedir_fondo`, que ya no es el único que carga
    fn cargar_fondo(
        &self,
        px: (u32, u32),
        velo: bool,
        mensaje: impl Fn(Option<usuarios::Fondo>) -> Mensaje + Send + 'static,
    ) -> Task<Mensaje> {
        let apariencia = self.personas.get(self.de).map(|p| &p.apariencia);
        let tema_de = apariencia.map_or_else(tema::actual, |a| a.tema);
        let automatico = apariencia.is_some_and(|a| a.acento == tema::Acento::Automatico);
        // El de serie va también detrás del publicado: un SVG o un fichero
        // roto no pueden dejar la pantalla de acceso en negro.
        let rutas = [
            apariencia.and_then(|a| a.fondo.clone()),
            usuarios::fondo_por_defecto(tema_de),
        ];
        let encaje = apariencia.map_or(bookos_shell::EncajeFondo::Rellenar, |a| a.fondo_encaje);
        let densidad = self.densidad;
        let acabado = usuarios::Acabado {
            claro: tema_de == tema::Tema::Claro,
            velo,
            cristal: (velo && tema::cristal()).then(tema::adaptacion_cristal),
            px: self.escala * densidad,
        };
        Task::perform(
            async move {
                rutas.iter().flatten().find_map(|ruta| {
                    usuarios::cargar_fondo(ruta, px, densidad, automatico, encaje, acabado)
                })
            },
            mensaje,
        )
    }

    // 0.1.1
    // modificado en la 0.2.4 -- la fila cambia al momento y PAM la sigue: solo se
    // abre conversación con la última cuenta en la que se para
    fn elegir(&mut self, i: usize) -> Task<Mensaje> {
        self.error = None;
        self.respuesta.clear();
        self.respondido = false;
        self.mostrar_respuesta = false;
        self.cambio_desde = Instant::now();
        let Some(persona) = self.personas.get(i) else {
            self.manual = true;
            self.usuario.clear();
            return Task::batch([
                self.soltar_conversacion(),
                iced::widget::operation::focus("usuario"),
            ]);
        };
        self.manual = false;
        self.usuario = persona.cuenta.clone();
        self.señalada = i;
        self.fila.ir_a(i as f32);
        self.vestir(i);
        let fondo = self.pedir_fondo();
        if self.cliente.is_none() {
            self.estado = Estado::Pregunta {
                texto: self
                    .idioma
                    .t(
                        "Vista previa: no se comprueba la contraseña.",
                        "Preview mode: password is not checked.",
                    )
                    .into(),
                tipo: TipoEntrada::Secreta,
            };
            return Task::batch([fondo, iced::widget::operation::focus("respuesta")]);
        }
        // Con la sesión ya abierta no se crea otra, que se pelearía con ella por
        // el bus, el audio y los ajustes. Tampoco se salta sola: pasar por
        // encima en la fila no puede cambiar de terminal.
        let acceso = if self.sesion_abierta() {
            self.soltar_conversacion()
        } else {
            self.autenticar()
        };
        Task::batch([
            fondo,
            acceso,
            self.mirar_sesiones(),
            iced::widget::operation::focus("respuesta"),
        ])
    }

    // añadido en la 0.2.4
    fn mirar_sesiones(&self) -> Task<Mensaje> {
        if self.cliente.is_none() {
            return Task::none();
        }
        Task::perform(
            async { sistema::sesiones_abiertas() },
            Mensaje::Abiertas,
        )
    }

    /// Cierra la conversación con PAM sin esperar a que greetd conteste.
    // añadido en la 0.2.4
    fn soltar_conversacion(&mut self) -> Task<Mensaje> {
        let habia = !matches!(self.estado, Estado::Usuario);
        self.estado = Estado::Usuario;
        if self.en_vuelo {
            self.caducada = true;
            return Task::none();
        }
        if habia {
            self.cancelar_callando()
        } else {
            Task::none()
        }
    }

    // añadido en la 0.2.4
    fn cancelar_callando(&mut self) -> Task<Mensaje> {
        let Some(cliente) = &self.cliente else {
            return Task::none();
        };
        self.en_vuelo = true;
        Task::perform(
            cliente.enviar(Request::CancelSession, self.idioma),
            |resultado| Mensaje::Recibido(Operacion::Cancelar, resultado.map(Respuesta::from)),
        )
    }

    /// Va a la sesión abierta de la cuenta elegida. Su bloqueo pide la
    /// contraseña.
    // añadido en la 0.2.4 -- antes lo hacía `elegir`, en síncrono
    fn volver_a_la_sesion(&self) -> Task<Mensaje> {
        let cuenta = self.usuario.clone();
        Task::perform(
            async move {
                let hecho = std::process::Command::new("/usr/local/bin/bookos-cambiar-usuario")
                    .args(["--solo-sesion", &cuenta])
                    .status()
                    .is_ok_and(|estado| estado.success());
                (cuenta, hecho)
            },
            |(cuenta, hecho)| Mensaje::SesionRecuperada(cuenta, hecho),
        )
    }

    // 0.1.1
    // modificado en la 0.2.4 -- espera a que greetd conteste lo de la cuenta anterior
    fn autenticar(&mut self) -> Task<Mensaje> {
        self.carga_sesion = None;
        self.respondido = false;
        if self.en_vuelo {
            self.caducada = true;
            self.error = None;
            self.estado = Estado::Ocupado(Operacion::Autenticar);
            return Task::none();
        }
        self.enviar(
            Operacion::Autenticar,
            Request::CreateSession {
                username: self.usuario.trim().into(),
            },
        )
    }

    fn mostrar_carga_sesion(&mut self) -> &mut CargaSesion {
        self.carga_sesion.get_or_insert_with(|| CargaSesion {
            desde: Instant::now(),
            fase: FaseCarga::EsperandoDibujo,
            confirmado: None,
        })
    }

    // modified 0.2.4 -- una cuenta simulada no debe quedar como último usuario real
    fn iniciar_sesion(&mut self) -> Task<Mensaje> {
        if !self.prototipo_relevo && !self.usuario.trim().is_empty() {
            let _ = sistema::guardar_preferencias_greeter(
                &self.teclado_codigo,
                self.idioma.locale(),
                Some(self.usuario.trim()),
            );
        }
        let peticion =
            ipc::iniciar_sesion(&self.sesion, &self.teclado_codigo, self.idioma.locale());
        self.enviar(Operacion::Iniciar, peticion)
    }

    // 0.1.1
    fn enviar(&mut self, operacion: Operacion, peticion: Request) -> Task<Mensaje> {
        let Some(cliente) = &self.cliente else {
            match operacion {
                Operacion::Cancelar => {
                    self.error = None;
                    self.volver();
                }
                Operacion::Autenticar | Operacion::Iniciar => {
                    self.error = Some(
                        self.idioma
                            .t(
                                "Vista previa: la autenticación está desactivada.",
                                "Preview mode: authentication is disabled.",
                            )
                            .into(),
                    );
                    self.fallo_desde = Some(Instant::now());
                }
            }
            return Task::none();
        };
        self.estado = Estado::Ocupado(operacion);
        self.error = None;
        self.en_vuelo = true;
        Task::perform(cliente.enviar(peticion, self.idioma), move |resultado| {
            Mensaje::Recibido(operacion, resultado.map(Respuesta::from))
        })
    }

    /// Devuelve el formulario animado si se estaba viendo la carga.
    // añadido en la 0.2.4
    fn soltar_carga(&mut self) {
        if let Some(carga) = self.carga_sesion.take() {
            self.vuelta_desde = Some(Instant::now());
            // Con PAM sin confirmar el fondo no llegó a oscurecerse.
            self.negro_al_volver = if self.relevo {
                0.0
            } else {
                carga.progreso_confirmado(Instant::now())
            };
        }
        self.fondo_limpio = None;
    }

    /// Cuánto queda del negro de la carga al volver el formulario.
    // añadido en la 0.2.4
    fn atenuado_de_vuelta(&self) -> f32 {
        match self.vuelta_desde {
            Some(desde) if !tema::efectos_reducidos() => {
                self.negro_al_volver
                    * (1.0 - tema::C_ENTRADA.eval(tema::avance(desde.elapsed(), tema::D_PAGINA)))
            }
            _ => 0.0,
        }
    }

    // 0.1.1
    // modified 0.2.4 -- evita que reaparezca de golpe tras el fallo
    fn volver(&mut self) {
        self.estado = Estado::Usuario;
        self.soltar_carga();
        self.mostrar_respuesta = false;
        self.ultimo_escritos = 0;
        self.comprobando_desde = None;
        self.cambio_desde = Instant::now();
    }

    // 0.1.1
    fn aplicar_traduccion_teclado(&mut self, valor: &mut String) {
        if self.teclado_base == self.teclado_codigo {
            return;
        }
        let Some((tecla, shift, cuando)) = self.ultima_tecla.take() else {
            return;
        };
        if cuando.elapsed() > Duration::from_millis(80) || !valor.ends_with(&tecla) {
            return;
        }
        if let Some(traducida) =
            sistema::traducir_caracter(&tecla, &self.teclado_base, &self.teclado_codigo, shift)
        {
            let nuevo_largo = valor.len().saturating_sub(tecla.len());
            valor.truncate(nuevo_largo);
            valor.push_str(&traducida);
        }
    }

    // 0.1.1
    fn abrir_o_cerrar_panel(&mut self, panel: Option<Panel>) -> Task<Mensaje> {
        let destino = if self.panel_abierto == panel {
            None
        } else {
            panel
        };
        let antes = self.panel_abierto;
        self.panel_abierto = destino;
        if let Some(p) = destino {
            self.panel_visible = Some(p);
            self.menu.ir_a(1.0);
            if antes.is_none() {
                self.menu_desde = Some((Instant::now(), true));
            }
            match p {
                Panel::Bateria => {
                    return Task::perform(
                        async { sistema::leer_bateria(true) },
                        Mensaje::BateriaActualizada,
                    );
                }
                Panel::Red if self.cliente.is_some() => {
                    self.wifi_cargando = true;
                    return Task::perform(
                        async { sistema::leer_wifi(false) },
                        Mensaje::WifiEstado,
                    );
                }
                _ => {}
            }
        } else {
            self.wifi_conectar_a = None;
            self.wifi_clave.clear();
            self.wifi_error = None;
            self.menu.ir_a(0.0);
            if antes.is_some() {
                self.menu_desde = Some((Instant::now(), false));
            }
        }
        Task::none()
    }

    /// Coloca la fila según el puntero que la arrastra.
    // añadido en la 0.2.4
    fn arrastrar(&mut self) {
        let (x, u) = (self.puntero.x, self.escala);
        let ultima = self.personas.len().saturating_sub(1) as f32;
        let Some(arrastre) = &mut self.arrastre else {
            return;
        };
        let ahora = Instant::now();
        if !arrastre.movido {
            let corrido = x - arrastre.x;
            if corrido.abs() < UMBRAL_ARRASTRE * u {
                return;
            }
            arrastre.movido = true;
            // Sin descontar el umbral, la fila daría un salto al arrancar.
            arrastre.x += UMBRAL_ARRASTRE * u * corrido.signum();
        }
        arrastre
            .rastro
            .retain(|(t, _)| ahora.duration_since(*t) < Duration::from_millis(80));
        arrastre.rastro.push((ahora, x));
        let libre = arrastre.posicion - (x - arrastre.x) / (PASO_ARRASTRE * u);
        let dentro = libre.clamp(0.0, ultima);
        self.fila.fijar(dentro + (libre - dentro) * 0.3);
    }

    /// Suelta la fila: si se arrastró, cae en la cuenta a la que iba con el
    /// impulso que llevaba; si no, era un clic.
    // añadido en la 0.2.4
    fn soltar_fila(&mut self) -> Task<Mensaje> {
        let Some(arrastre) = self.arrastre.take() else {
            return Task::none();
        };
        if !arrastre.movido {
            let radio = 6.0 * self.escala;
            let pulsada = self.fila_puesta().into_iter().find(|a| {
                let (dx, dy) = (
                    self.puntero.x - a.centro,
                    self.puntero.y - self.centro_fila(),
                );
                dx.hypot(dy) <= a.lado / 2.0 + radio
            });
            return match pulsada {
                Some(a) if a.cual != self.señalada => self.elegir(a.cual),
                Some(_) => iced::widget::operation::focus("respuesta"),
                None => Task::none(),
            };
        }
        let velocidad = match (arrastre.rastro.first(), arrastre.rastro.last()) {
            (Some((t0, x0)), Some((t1, x1))) if t1 > t0 => {
                (x1 - x0) / t1.duration_since(*t0).as_secs_f32()
            }
            _ => 0.0,
        };
        let paso = PASO_ARRASTRE * self.escala;
        let ultima = self.personas.len().saturating_sub(1) as f32;
        let destino = (self.fila.valor() - velocidad * 0.2 / paso)
            .round()
            .clamp(0.0, ultima) as usize;
        if destino == self.señalada {
            self.fila.ir_a(destino as f32);
            return Task::none();
        }
        self.elegir(destino)
    }

    /// Pasa a la cuenta de al lado.
    // 0.1.1
    // modificado en la 0.2.4 -- la elige, en vez de solo señalarla
    fn mover(&mut self, paso: i32) -> Task<Mensaje> {
        let ultima = self.personas.len().saturating_sub(1);
        let destino = self
            .señalada
            .saturating_add_signed(paso as isize)
            .min(ultima);
        if !self.fila_viva() || destino == self.señalada {
            return Task::none();
        }
        self.elegir(destino)
    }

    fn recalcular_escala(&mut self) {
        if self.escala_fijada || self.densidad > 1.01 {
            self.escala = 1.0;
            return;
        }
        // cage no escala la salida: sin esto, en un panel de
        // 2880×1800 todo sale a la mitad de su tamaño. Manda la
        // escala con la que corre BookOS, que el compositor publica
        // aunque esté en automático; si no hay ninguna —nadie ha
        // entrado todavía—, 900 lógicos de alto, que en este panel
        // da el 2,0 que el compositor deduce por DPI.
        self.escala = self
            .personas
            .first()
            .and_then(|p| p.apariencia.escala)
            .map_or(((self.pantalla.height / 900.0) * 4.0).round() / 4.0, |e| e as f32)
            .clamp(1.0, 3.0);
    }

    // 0.1.1
    // modified 0.2.4 -- otra pregunta de PAM también devuelve el formulario con fundido
    fn actualizar(&mut self, mensaje: Mensaje) -> Task<Mensaje> {
        let quieta = !self.fila.animando() && self.arrastre.is_none();
        match &mut self.fondo_previo {
            Some((_, Some(desde))) if desde.elapsed() >= tema::D_TEMA => {
                self.fondo_previo = None;
            }
            Some((_, desde @ None)) if quieta => *desde = Some(Instant::now()),
            _ => {}
        }
        match mensaje {
            Mensaje::FotogramaCarga(ahora) => {
                if let Some(carga) = self.carga_sesion.as_mut()
                    && ahora >= carga.desde
                {
                    match carga.fase {
                        FaseCarga::EsperandoDibujo => {
                            carga.fase = FaseCarga::Dibujada;
                        }
                        FaseCarga::ArranquePendiente => {
                            if carga.puede_ceder(ahora) {
                                // Pinta y presenta un fotograma limpio completo antes de
                                // iniciar sesión y ceder el framebuffer.
                                carga.fase = FaseCarga::Cediendo;
                            }
                        }
                        FaseCarga::Cediendo => {
                            carga.fase = FaseCarga::Dibujada;
                            return self.iniciar_sesion();
                        }
                        FaseCarga::Dibujada => {}
                    }
                }
            }
            Mensaje::FocoAnterior if self.confirmacion.is_none() => {
                return iced::widget::operation::focus_previous();
            }
            Mensaje::FocoSiguiente if self.confirmacion.is_none() => {
                return iced::widget::operation::focus_next();
            }
            Mensaje::TeclaTexto(texto, shift) => {
                self.ultima_tecla = Some((texto, shift, Instant::now()));
            }
            // La huella casó: se contesta vacío solo para soltar la conversación.
            // Lo que abre la sesión es lo que vio el módulo en fprintd, no
            // esta respuesta.
            Mensaje::Huella(estado)
                if estado == "coincide"
                    && self.cliente.is_some()
                    && matches!(self.estado, Estado::Pregunta { .. }) =>
            {
                self.mostrar_carga_sesion();
                self.respondido = true;
                self.respuesta.clear();
                self.mostrar_respuesta = false;
                let contestar = self.enviar(
                    Operacion::Autenticar,
                    Request::PostAuthMessageResponse {
                        response: Some(String::new()),
                    },
                );
                return Task::batch([contestar, self.pedir_fondo_limpio()]);
            }
            Mensaje::Huella(estado) if estado.starts_with("no-coincide") => {
                self.error = Some(
                    self.idioma
                        .t("Huella no reconocida", "Fingerprint not recognized")
                        .into(),
                );
                self.fallo_desde = Some(Instant::now());
            }
            Mensaje::Huella(_) => {}
            Mensaje::AlternarMayusculas => {
                self.caps_lock = !self.caps_lock;
            }
            Mensaje::AlternarMostrarClave => {
                self.mostrar_respuesta = !self.mostrar_respuesta;
                return iced::widget::operation::focus("respuesta");
            }
            Mensaje::Usuario(mut valor) if matches!(self.estado, Estado::Usuario) => {
                self.aplicar_traduccion_teclado(&mut valor);
                self.usuario = valor;
            }
            Mensaje::Respuesta(mut valor) if self.escribible() => {
                self.aplicar_traduccion_teclado(&mut valor);
                self.respuesta = valor;
                // El aviso habla del intento anterior.
                self.error = None;
            }
            Mensaje::Continuar => {
                if let Some((_, aceptar)) = self.confirmacion {
                    return self.actualizar(Mensaje::ConfirmarEnergia(aceptar));
                }
                match &self.estado {
                    Estado::Usuario if self.sesion_abierta() => return self.volver_a_la_sesion(),
                    Estado::Usuario if !self.manual => return self.autenticar(),
                    Estado::Usuario if !self.usuario.trim().is_empty() => {
                        self.ultimo_escritos = 0;
                        self.comprobando_desde = Some(Instant::now());
                        return self.autenticar();
                    }
                    Estado::Pregunta { .. } => {
                        if self.cliente.is_some() {
                            self.mostrar_carga_sesion();
                        }
                        self.respondido = true;
                        self.mostrar_respuesta = false;
                        self.ultimo_escritos = self.respuesta.chars().count();
                        self.comprobando_desde = Some(Instant::now());
                        let response = Some(std::mem::take(&mut self.respuesta));
                        let contestar = self.enviar(
                            Operacion::Autenticar,
                            Request::PostAuthMessageResponse { response },
                        );
                        return Task::batch([contestar, self.pedir_fondo_limpio()]);
                    }
                    Estado::Usuario | Estado::Aviso(_) | Estado::Ocupado(_) => {}
                }
            }
            Mensaje::ConfirmarFoco(aceptar) if self.confirmacion.is_some() => {
                if let Some((_, actual)) = self.confirmacion.as_mut() {
                    *actual = aceptar;
                }
            }
            Mensaje::FocoAnterior | Mensaje::FocoSiguiente if self.confirmacion.is_some() => {
                if let Some((_, actual)) = self.confirmacion.as_mut() {
                    *actual = !*actual;
                }
            }
            Mensaje::Cancelar if self.carga_sesion.is_some() => {}
            Mensaje::Cancelar if self.confirmacion.is_some() => {
                self.confirmacion = None;
            }
            Mensaje::Cancelar if self.menu.destino() > 0.0 => {
                return self.abrir_o_cerrar_panel(None);
            }
            // Con una cuenta de la fila no hay adónde volver: Esc borra lo escrito.
            Mensaje::Cancelar if !self.manual => {
                self.respuesta.clear();
                self.error = None;
            }
            Mensaje::Cancelar if matches!(self.estado, Estado::Pregunta { .. }) => {
                self.respuesta.clear();
                self.mostrar_respuesta = false;
                return self.enviar(Operacion::Cancelar, Request::CancelSession);
            }
            Mensaje::Cancelar if matches!(self.estado, Estado::Aviso(_)) => {
                return Task::batch([
                    self.soltar_conversacion(),
                    iced::widget::operation::focus("usuario"),
                ]);
            }
            Mensaje::Cancelar | Mensaje::VolverALaFila
                if self.manual && self.carga_sesion.is_none() && !self.personas.is_empty() =>
            {
                return self.elegir(self.señalada);
            }
            Mensaje::Recibido(operacion, resultado) => {
                self.en_vuelo = false;
                if std::mem::take(&mut self.caducada) {
                    return if matches!(self.estado, Estado::Ocupado(Operacion::Autenticar)) {
                        self.autenticar()
                    } else {
                        self.cancelar_callando()
                    };
                }
                if matches!(operacion, Operacion::Cancelar)
                    && !matches!(self.estado, Estado::Ocupado(Operacion::Cancelar))
                {
                    return Task::none();
                }
                // Lo tecleado mientras se abría la conversación sirve de
                // contraseña, pero no de respuesta a otra cosa.
                let adelantado = std::mem::take(&mut self.respuesta);
                self.mostrar_respuesta = false;
                self.comprobando_desde = None;
                match resultado {
                    Ok(Respuesta::Confirmado) => match operacion {
                        Operacion::Autenticar => {
                            let carga = self.mostrar_carga_sesion();
                            carga.confirmado.get_or_insert_with(Instant::now);
                            // Greetd puede responder antes del siguiente vblank. Al
                            // ceder el VT, el fotograma limpio ya debe haberse enviado.
                            carga.fase = FaseCarga::ArranquePendiente;
                            return Task::none();
                        }
                        Operacion::Iniciar => {
                            if let Some(ruta) = &self.listo_ruta {
                                let _ = std::fs::write(ruta, b"ok");
                            }
                            return iced::exit();
                        }
                        Operacion::Cancelar => self.volver(),
                    },
                    Ok(Respuesta::Pregunta { texto, tipo }) => {
                        self.soltar_carga();
                        if !self.respondido && matches!(tipo, TipoEntrada::Secreta) {
                            self.respuesta = adelantado;
                        }
                        self.estado = Estado::Pregunta { texto, tipo };
                        return iced::widget::operation::focus("respuesta");
                    }
                    // greetd retiene la conversación de PAM hasta que se
                    // contesta un aviso. pam_fprintd avisa «pon el dedo» y no
                    // empieza a leer el lector hasta recibir respuesta: había
                    // que pulsar Intro para que la huella funcionase.
                    Ok(Respuesta::Aviso(aviso)) => {
                        let tarea = self.enviar(
                            Operacion::Autenticar,
                            Request::PostAuthMessageResponse { response: None },
                        );
                        self.estado = Estado::Aviso(aviso);
                        return tarea;
                    }
                    Ok(Respuesta::Rechazo { auth, detalle }) => {
                        let error = if auth && self.respondido {
                            self.idioma
                                .t("Contraseña incorrecta", "Incorrect password")
                                .into()
                        } else if auth {
                            self.idioma
                                .t(
                                    "No se pudo entrar. Inténtalo de nuevo.",
                                    "Couldn't sign in. Try again.",
                                )
                                .into()
                        } else {
                            format!(
                                "{}: {detalle}",
                                self.idioma
                                    .t("No se pudo iniciar la sesión", "Couldn't start session")
                            )
                        };
                        if self.respondido && matches!(operacion, Operacion::Autenticar) {
                            let tarea = self.autenticar();
                            self.error = Some(error);
                            self.fallo_desde = Some(Instant::now());
                            return tarea;
                        }
                        self.volver();
                        self.error = Some(error);
                    }
                    Err(error) => {
                        self.volver();
                        self.error = Some(error);
                    }
                }
                return iced::widget::operation::focus("usuario");
            }
            Mensaje::Elegir(i) if self.carga_sesion.is_none() => return self.elegir(i),
            Mensaje::Flecha(paso) if self.confirmacion.is_some() => {
                return self.actualizar(Mensaje::ConfirmarFoco(paso > 0));
            }
            Mensaje::Flecha(paso) if self.respuesta.is_empty() => return self.mover(paso),
            Mensaje::Rueda(cuanto) if self.fila_viva() => {
                if self.rueda_en.is_some_and(|t| t.elapsed() < PAUSA_RUEDA) {
                    self.rueda = 0.0;
                    return Task::none();
                }
                self.rueda += cuanto;
                if self.rueda.abs() >= 8.0 {
                    let paso = self.rueda.signum() as i32;
                    self.rueda = 0.0;
                    self.rueda_en = Some(Instant::now());
                    return self.mover(paso);
                }
            }
            Mensaje::Puntero(Some(punto)) => {
                self.puntero = punto;
                self.arrastrar();
            }
            Mensaje::Pulsar(donde) if self.fila_viva() => {
                if let Some(punto) = donde {
                    self.puntero = punto;
                }
                if (self.puntero.y - self.centro_fila()).abs() <= 60.0 * self.escala {
                    self.arrastre = Some(Arrastre {
                        x: self.puntero.x,
                        posicion: self.fila.valor(),
                        movido: false,
                        rastro: Vec::new(),
                    });
                }
            }
            Mensaje::Soltar | Mensaje::Puntero(None) => return self.soltar_fila(),
            Mensaje::Abiertas(abiertas) => {
                let antes = self.sesion_abierta();
                self.abiertas = abiertas;
                match (antes, self.sesion_abierta()) {
                    (false, true) if self.escribible() && self.respuesta.is_empty() => {
                        return self.soltar_conversacion();
                    }
                    (true, false) if matches!(self.estado, Estado::Usuario) => {
                        return self.autenticar();
                    }
                    _ => {}
                }
            }
            // Se cerró entre que se miró y se pulsó: se entra como siempre.
            Mensaje::SesionRecuperada(cuenta, false) => {
                self.abiertas.retain(|abierta| *abierta != cuenta);
                if self.usuario == cuenta && matches!(self.estado, Estado::Usuario) {
                    return self.autenticar();
                }
            }
            Mensaje::FondoLimpio(fondo) if self.carga_sesion.is_some() => {
                self.fondo_limpio = fondo;
            }
            Mensaje::Pantalla(tamano) => {
                self.pantalla = tamano;
                self.recalcular_escala();
                let densidad = iced::window::latest()
                    .and_then(|id| iced::window::scale_factor(id).map(Mensaje::Densidad));
                return Task::batch([densidad, self.pedir_fondo()]);
            }
            Mensaje::Densidad(densidad) => {
                self.densidad = densidad;
                self.recalcular_escala();
                return self.pedir_fondo();
            }
            Mensaje::Fondo(de, px, Some(fondo)) if self.fondo_pedido == Some((de, px)) => {
                let previo = self.fondo.replace(fondo);
                if self.fondo_de != de && !tema::efectos_reducidos() {
                    // Pasando deprisa, el que se ve sigue siendo el de antes.
                    let visto = match self.fondo_previo.take() {
                        Some((viejo, None)) => Some(viejo),
                        _ => previo,
                    };
                    self.fondo_previo = visto.map(|fondo| (fondo, None));
                }
                self.fondo_de = de;
                self.vidrios.borrow_mut().clear();
                self.tintar();
            }
            Mensaje::AbrirPanel(panel) => {
                return self.abrir_o_cerrar_panel(panel);
            }
            Mensaje::ElegirTeclado(codigo) => {
                self.fijar_teclado(codigo.clone());
                let locale = self.idioma.locale();
                let aplicar_sistema = self.cliente.is_some();
                return Task::perform(
                    async move {
                        let _ = sistema::guardar_preferencias_greeter(&codigo, locale, None);
                        if aplicar_sistema {
                            sistema::aplicar_teclado_sistema(&codigo);
                        }
                    },
                    |_| Mensaje::Fotograma,
                );
            }
            Mensaje::SiguienteTeclado => {
                let actual = sistema::DISTRIBUCIONES
                    .iter()
                    .position(|(c, _, _)| *c == self.teclado_codigo)
                    .unwrap_or(0);
                let sig = (actual + 1) % sistema::DISTRIBUCIONES.len();
                let codigo = sistema::DISTRIBUCIONES[sig].0.to_string();
                return self.actualizar(Mensaje::ElegirTeclado(codigo));
            }
            Mensaje::ElegirIdioma(idioma) => {
                self.idioma = idioma;
                self.fecha = idioma.fecha_hoy();
                self.idioma_pulgar.ir_a(match idioma {
                    Idioma::Es => 0.0,
                    Idioma::En => 1.0,
                });
                let codigo_teclado = self.teclado_codigo.clone();
                let locale = idioma.locale();
                let aplicar_sistema = self.cliente.is_some();
                return Task::perform(
                    async move {
                        let _ = sistema::guardar_preferencias_greeter(&codigo_teclado, locale, None);
                        if aplicar_sistema {
                            sistema::aplicar_idioma_sistema(locale);
                        }
                    },
                    |_| Mensaje::Fotograma,
                );
            }
            Mensaje::BateriaActualizada(detalle) => {
                if detalle.dato.is_some() {
                    self.pila = detalle.dato;
                    self.tintar();
                }
                self.bateria_detalle = detalle;
                self.pulgar.ir_a(self.indice_perfil());
            }
            Mensaje::PerfilEnergia(perfil) => {
                self.bateria_detalle.perfil = perfil.clone();
                self.pulgar.ir_a(self.indice_perfil());
                if self.cliente.is_none() {
                    return Task::none();
                }
                return Task::perform(
                    async move {
                        sistema::cambiar_perfil_energia(&perfil);
                        sistema::leer_bateria(true)
                    },
                    Mensaje::BateriaActualizada,
                );
            }
            Mensaje::WifiEstado(estado) => {
                self.wifi_cargando = false;
                if estado.cable {
                    self.red = Some(Network {
                        kind: Link::Cable,
                        up: true,
                    });
                } else {
                    self.red = Some(Network {
                        kind: Link::Wifi,
                        up: estado.encendida && estado.ssid_actual.is_some(),
                    });
                }
                self.wifi_switch.ir_a(estado.encendida as u8 as f32);
                self.wifi_estado = estado;
            }
            Mensaje::WifiAlternar(encender) => {
                self.wifi_estado.encendida = encender;
                self.wifi_switch.ir_a(encender as u8 as f32);
                self.wifi_conectar_a = None;
                self.wifi_clave.clear();
                self.wifi_error = None;
                if self.cliente.is_none() {
                    if !encender {
                        self.wifi_estado.ssid_actual = None;
                        for r in &mut self.wifi_estado.redes {
                            r.activa = false;
                        }
                    }
                    self.red = Some(Network {
                        kind: Link::Wifi,
                        up: encender && self.wifi_estado.ssid_actual.is_some(),
                    });
                    return Task::none();
                }
                self.wifi_cargando = true;
                return Task::perform(
                    async move {
                        match sistema::alternar_wifi(encender) {
                            Ok(estado) => estado,
                            Err(err) => EstadoWifi {
                                encendida: !encender,
                                error: Some(err),
                                ..sistema::leer_wifi(false)
                            },
                        }
                    },
                    Mensaje::WifiEstado,
                );
            }
            Mensaje::WifiRefrescar => {
                if self.cliente.is_none() {
                    return Task::none();
                }
                self.wifi_cargando = true;
                self.wifi_error = None;
                return Task::perform(
                    async { sistema::leer_wifi(true) },
                    Mensaje::WifiEstado,
                );
            }
            Mensaje::WifiElegir(i) => {
                let Some(red) = self.wifi_estado.redes.get(i).cloned() else {
                    return Task::none();
                };
                self.wifi_error = None;
                if red.activa {
                    return Task::none();
                }
                if red.segura && !red.guardada {
                    self.wifi_conectar_a = Some(red.ssid);
                    self.wifi_clave.clear();
                    return iced::widget::operation::focus("wifi_clave");
                }
                self.wifi_conectar_a = None;
                self.wifi_clave.clear();
                if self.cliente.is_none() {
                    for r in &mut self.wifi_estado.redes {
                        r.activa = r.ssid == red.ssid;
                    }
                    self.wifi_estado.ssid_actual = Some(red.ssid);
                    self.red = Some(Network {
                        kind: Link::Wifi,
                        up: true,
                    });
                    return Task::none();
                }
                self.wifi_cargando = true;
                let ssid = red.ssid;
                let idioma = self.idioma;
                return Task::perform(
                    async move {
                        match sistema::conectar_wifi(&ssid, None, idioma) {
                            Ok(estado) => estado,
                            Err(err) => EstadoWifi {
                                error: Some(err),
                                ..sistema::leer_wifi(false)
                            },
                        }
                    },
                    Mensaje::WifiEstado,
                );
            }
            Mensaje::WifiClave(mut valor) => {
                self.aplicar_traduccion_teclado(&mut valor);
                self.wifi_clave = valor;
            }
            Mensaje::WifiCancelarClave => {
                self.wifi_conectar_a = None;
                self.wifi_clave.clear();
                self.wifi_error = None;
            }
            Mensaje::WifiConectar => {
                let Some(ssid) = self.wifi_conectar_a.clone() else {
                    return Task::none();
                };
                let clave = std::mem::take(&mut self.wifi_clave);
                self.wifi_conectar_a = None;
                self.wifi_error = None;
                if self.cliente.is_none() {
                    for r in &mut self.wifi_estado.redes {
                        r.activa = r.ssid == ssid;
                        if r.activa {
                            r.guardada = true;
                        }
                    }
                    self.wifi_estado.ssid_actual = Some(ssid);
                    self.red = Some(Network {
                        kind: Link::Wifi,
                        up: true,
                    });
                    return Task::none();
                }
                self.wifi_cargando = true;
                let idioma = self.idioma;
                return Task::perform(
                    async move {
                        match sistema::conectar_wifi(&ssid, Some(&clave), idioma) {
                            Ok(estado) => estado,
                            Err(err) => EstadoWifi {
                                error: Some(err),
                                ..sistema::leer_wifi(false)
                            },
                        }
                    },
                    Mensaje::WifiEstado,
                );
            }
            Mensaje::WifiDesconectar => {
                if self.cliente.is_none() {
                    for r in &mut self.wifi_estado.redes {
                        r.activa = false;
                    }
                    self.wifi_estado.ssid_actual = None;
                    self.red = Some(Network {
                        kind: Link::Wifi,
                        up: false,
                    });
                    return Task::none();
                }
                self.wifi_cargando = true;
                return Task::perform(
                    async {
                        sistema::desconectar_wifi().unwrap_or_else(|_| sistema::leer_wifi(false))
                    },
                    Mensaje::WifiEstado,
                );
            }
            Mensaje::Energia(peticion) => {
                self.panel_abierto = None;
                self.menu.ir_a(0.0);
                self.menu_desde = Some((Instant::now(), false));
                if peticion.energia().is_some_and(|e| e.pide_confirmacion()) {
                    self.confirmacion = Some((peticion, false));
                    return Task::none();
                }
                return self.ejecutar_energia(peticion);
            }
            Mensaje::ConfirmarEnergia(aceptar) => {
                let Some((peticion, _)) = self.confirmacion.take() else {
                    return Task::none();
                };
                if aceptar {
                    return self.ejecutar_energia(peticion);
                }
            }
            Mensaje::EnergiaHecha(fallo) => {
                self.error = fallo;
            }
            Mensaje::Tic => {
                self.hora = Shell::hora_bloqueo();
                self.fecha = self.idioma.fecha_hoy();
                self.leer_estado();
                return self.mirar_sesiones();
            }
            _ => {}
        }
        Task::none()
    }

    fn ejecutar_energia(&mut self, peticion: Peticion) -> Task<Mensaje> {
        let orden = match peticion {
            Peticion::Apagar => "poweroff",
            Peticion::Reiniciar => "reboot",
            Peticion::Suspender => "suspend",
            Peticion::Hibernar => "hibernate",
            Peticion::CerrarSesion | Peticion::CambiarUsuario => return Task::none(),
        };
        if self.cliente.is_none() {
            self.error = Some(format!(
                "{}: «systemctl {orden}».",
                self.idioma
                    .t("Vista previa: no se ejecuta", "Preview mode: skipped")
            ));
            return Task::none();
        }
        let fallo = self.idioma.t("No se pudo ejecutar", "Couldn't run");
        // Se espera a systemctl para enseñar su error: con spawn() a secas
        // un rechazo de polkit acababa en el stderr de cage y el botón
        // parecía no hacer nada.
        Task::perform(
            async move {
                match std::process::Command::new("systemctl")
                    .args(["--no-ask-password", orden])
                    .output()
                {
                    Ok(salida) if salida.status.success() => None,
                    Ok(salida) => Some(format!(
                        "systemctl {orden}: {}",
                        String::from_utf8_lossy(&salida.stderr).trim()
                    )),
                    Err(error) => Some(format!("{fallo} systemctl {orden}: {error}")),
                }
            },
            Mensaje::EnergiaHecha,
        )
    }

    /// Índice visible del perfil de energía activo dentro de la cápsula.
    fn indice_perfil(&self) -> f32 {
        let claves: Vec<&str> = ["power-saver", "balanced", "performance"]
            .into_iter()
            .filter(|c| {
                self.bateria_detalle.perfiles_disponibles.is_empty()
                    || self
                        .bateria_detalle
                        .perfiles_disponibles
                        .iter()
                        .any(|p| p == c)
            })
            .collect();
        claves
            .iter()
            .position(|c| *c == self.bateria_detalle.perfil)
            .unwrap_or(0) as f32
    }

    /// Velo negro de entrada al abrir el greeter: enlaza sin corte con
    /// Plymouth o con `tty1` en negro.
    fn velo_entrada(&self) -> f32 {
        self.velo_entrada_para(self.entrada_desde.elapsed(), tema::efectos_reducidos())
    }

    fn velo_entrada_para(&self, transcurrido: Duration, reducidos: bool) -> f32 {
        if reducidos {
            return 0.0;
        }
        let t = tema::fraccion(transcurrido, tema::D_PAGINA);
        (1.0 - tema::C_ENTRADA.eval(t)).clamp(0.0, 1.0)
    }

    /// Avance escalonado de entrada [reloj, nombre, estado, campo] igual que
    /// `bloqueo.rs`. El nombre va aparte porque cambia con cada cuenta: el campo
    /// es el mismo y no tiene por qué parpadear.
    // modified 0.2.4 -- conserva el escalonado cuando reaparece el formulario
    fn entradas(&self) -> [f32; 4] {
        if tema::efectos_reducidos() {
            return [1.0; 4];
        }
        let eval = |desde: Instant, retraso_ms: u64| {
            let pasado = desde
                .elapsed()
                .saturating_sub(Duration::from_millis(retraso_ms));
            tema::C_ENTRADA.eval(tema::avance(pasado, tema::D_PAGINA))
        };
        let vuelta = |retraso_ms| {
            self.vuelta_desde
                .map_or(1.0, |desde| eval(desde, retraso_ms))
        };
        [
            eval(self.entrada_desde, 0).min(vuelta(0)),
            eval(self.cambio_desde, 0)
                .min(eval(self.entrada_desde, 90))
                .min(vuelta(90)),
            eval(self.entrada_desde, 180).min(vuelta(180)),
            eval(self.entrada_desde, 90).min(vuelta(90)),
        ]
    }

    /// Avance del menú desplegable de arriba a la derecha con la misma curva
    /// `D_POPOVER` + `C_MUELLE_POPOVER` que `bloqueo.rs`.
    fn menu_avance(&self) -> f32 {
        match self.menu_desde {
            Some((desde, abriendo)) if !tema::efectos_reducidos() => {
                let t = tema::fraccion(desde.elapsed(), tema::D_POPOVER);
                if t >= 1.0 {
                    if abriendo { 1.0 } else { 0.0 }
                } else if abriendo {
                    tema::C_MUELLE_POPOVER.eval(t)
                } else {
                    1.0 - tema::C_ENTRADA.eval(t)
                }
            }
            _ => self.menu.valor(),
        }
    }
}

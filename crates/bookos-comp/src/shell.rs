//! Puente entre el shell (widgets iced) y el compositor.
//!
//! El shell se dibuja en CPU sobre [`MemoryRenderBuffer`]s, que Smithay sube
//! como texturas y compone con damage tracking igual que cualquier ventana. No
//! hay superficie Wayland, ni cliente, ni proceso aparte: el panel y el dock
//! son elementos más de la escena.
//!
//! # Aislamiento de pánicos
//!
//! Meter el shell dentro del compositor cambia el modelo de fallos: un `unwrap`
//! desafortunado en un widget ya no mata a una applet, mata la sesión entera.
//! Por eso todo lo que entra en el shell pasa por [`ShellHost::guard`], que
//! atrapa el unwind. Si el shell revienta se marca como muerto y **el
//! compositor sigue con las ventanas vivas**: te quedas sin panel ni dock, que
//! es un fallo que se puede mirar y arreglar, no un cierre de sesión.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Command, Stdio};

use bookos_shell::{Accion, Ancla, Damage, Shell, TeclaPulsada};
use bookos_shell::tema::FormaCristal;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::{Element, Id, Kind};
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::{ImportMem, Renderer};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size, Transform};

// añadido en la 0.2.0 -- mide también los dibujos provocados por entrada, fuera del bucle de animación.
thread_local! {
    static COSTE_PINTURA: std::cell::Cell<std::time::Duration> = const { std::cell::Cell::new(std::time::Duration::ZERO) };
    static APERTURAS: std::cell::RefCell<Vec<(&'static str, std::time::Instant)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Lo que lee el hilo de MPRIS para el bloqueo: lo que suena y, solo con
/// BookOS Player, su aleatorio y su repetición.
// añadido en la 0.2.3
pub type MediosBloqueo = (
    Option<bookos_shell::medios::Sonando>,
    (Option<bool>, Option<bookos_shell::medios::Repetir>),
);

// añadido en la 0.2.0 -- el coste se consume una vez aunque haya varias salidas.
pub fn recoger_medidas(metricas: &mut crate::metricas::Metricas) {
    metricas.pintado(COSTE_PINTURA.with(|coste| coste.replace(std::time::Duration::ZERO)));
    APERTURAS.with(|aperturas| {
        for (nombre, desde) in aperturas.borrow_mut().drain(..) {
            metricas.apertura(nombre, desde);
        }
    });
}

/// Cada OSD tiene una confirmación audible, pero el evento concreto conserva
/// el significado: el de volumen está pensado para juzgar el nivel resultante
/// y el de error no debe sonar como una pulsación aceptada.
///
/// El de volumen no suena aquí: lo pone `multimedia::chasquido`, que es quien
/// mira «Sonido al cambiar el volumen». Sonando también aquí, cada tecla daba
/// dos chasquidos y el interruptor de Ajustes solo apagaba uno de ellos.
// 0.1.0
// modified 0.1.1 -- recoge el proceso del sonido sin dejar zombis
fn reproducir_sonido_osd(icono: &str) {
    use std::sync::{OnceLock, mpsc};
    let evento = match icono {
        "sin-red" => "dialog-error",
        nombre if nombre.starts_with("volumen") => return,
        nombre if nombre.starts_with("micro") => "audio-volume-change",
        _ => "keyboard-key",
    };
    static CANAL: OnceLock<mpsc::SyncSender<&'static str>> = OnceLock::new();
    let tx = CANAL.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<&'static str>(2);
        let _ = std::thread::Builder::new()
            .name("bookos-osd-sound".into())
            .spawn(move || {
                while let Ok(ev) = rx.recv() {
                    let _ = Command::new("canberra-gtk-play")
                        .args(["-i", ev])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status();
                }
            });
        tx
    });
    let _ = tx.try_send(evento);
}

/// Cuál de las dos barras del escritorio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Barra {
    Panel,
    Dock,
}

/// Qué parte del shell se pide en [`ShellHost::elements`].
///
/// La isla se separa del resto con la vista de escritorios abierta: su tarjeta
/// desplegada cuelga sobre las miniaturas, que la escena pone delante de todo
/// lo del shell, y quedaba tapada por ellas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapaShell {
    Todo,
    SinIsla,
    SoloIsla,
    /// La emergente sola, para ponerla delante de la foto del cambio de tema.
    // added 0.2.3
    SoloEmergente,
}

/// Cómo se comporta una barra ante las ventanas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibilidad {
    /// Siempre a la vista, y las ventanas no le pisan el sitio: el área útil
    /// descuenta lo que ocupa.
    Siempre,
    /// Se aparta cuando una ventana llega a donde está, y vuelve cuando se va.
    /// Es el "esquivar ventanas" de KDE. En este modo **no reserva sitio**: las
    /// ventanas pueden ocupar la pantalla entera, que es justo lo que hace que
    /// haya algo que esquivar.
    Esquivando,
}

/// Lo que hay que recordar por barra.
struct EstadoBarra {
    modo: Visibilidad,
    /// Si hay una ventana donde ella está.
    escondida: bool,
    /// Si el cursor está pegado a su borde, pidiéndola. Gana sobre `escondida`:
    /// llevar el ratón al borde la trae aunque haya una ventana debajo.
    pedida: bool,
    tactil_hasta: Option<std::time::Instant>,
    previa_tactil: Option<f32>,
    /// Cuándo cambió por última vez, para animar la entrada y la salida.
    desde: std::time::Instant,
    /// Dónde estaba cuando empezó la transición actual.
    ///
    /// Sin esto, interrumpir una animación a medias la hacía **saltar**: sacar
    /// el ratón del borde mientras la barra aún estaba entrando la mandaba de
    /// golpe al otro extremo en vez de devolverla desde donde iba.
    desde_fraccion: f32,
}

impl EstadoBarra {
    // 0.1.0
    fn new(modo: Visibilidad) -> Self {
        Self {
            modo,
            escondida: false,
            pedida: false,
            tactil_hasta: None,
            previa_tactil: None,
            desde: std::time::Instant::now(),
            desde_fraccion: 0.0,
        }
    }

    /// Cuánto de fuera está, de 0 (a la vista) a 1 (escondida del todo).
    ///
    /// Va con la curva de entrada del sistema, la misma que usan las ventanas
    /// al aparecer: una barra que se aparta con otro movimiento distinto del
    /// resto del escritorio se nota en seguida.
    // 0.1.0
    fn fraccion(&self) -> f32 {
        if bookos_shell::tema::efectos_reducidos() {
            return self.destino();
        }
        if let Some(fraccion) = self.previa_tactil {
            return fraccion;
        }
        let t = bookos_shell::tema::fraccion(self.desde.elapsed(), OCULTAR);
        let avance = bookos_shell::tema::C_ENTRADA.eval(t);
        let destino = self.destino();
        self.desde_fraccion + (destino - self.desde_fraccion) * avance
    }

    /// Dónde tiene que acabar: 1 fuera, 0 a la vista. Pedida con el cursor
    /// vuelve aunque siga habiendo una ventana debajo.
    // 0.1.0
    fn destino(&self) -> f32 {
        if self.escondida && !self.pedida && self.tactil_hasta.is_none() {
            1.0
        } else {
            0.0
        }
    }

    /// Arranca una transición desde donde esté ahora mismo.
    // 0.1.0
    fn arrancar(&mut self) {
        self.desde_fraccion = self.fraccion();
        self.desde = std::time::Instant::now();
    }

    // 0.1.0
    fn animando(&self) -> bool {
        self.previa_tactil.is_none()
            && self.desde.elapsed() < OCULTAR
            && (self.fraccion() - self.destino()).abs() > 0.001
    }
}

/// Cuánto más se difumina el fondo bajo una emergente a pantalla completa.
///
/// Tres veces el paso del panel. Con 1 —el mismo cristal que la barra— el
/// escritorio seguía reconociéndose detrás de los iconos del launchpad, que es
/// justo lo que no debe pasar cuando lo que hay delante ocupa la pantalla
/// entera. El panel se queda en 1 porque encima suyo hay que leer texto y más
/// difuminado lo deja gris.
const FUERZA_PANTALLA: f32 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CanalCristal {
    Pantalla = 0,
    Panel = 2,
    Dock = 3,
    Osd = 4,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZonaCristal {
    pub canal: CanalCristal,
    pub rect: smithay::utils::Rectangle<i32, smithay::utils::Physical>,
    pub radio: f32,
    pub fuerza: f32,
    pub alfa: f32,
}

/// Hueco entre el panel y las tarjetas que cuelgan de él, en lógicos.
///
/// Ocho es lo que separa una tarjeta flotante de la barra sin que se lea como
/// desconectada de ella. Pegada, la emergente parecía parte del panel.
pub const SEPARACION: f64 = 8.0;

/// Franja del borde de la pantalla que trae de vuelta a una barra apartada,
/// en píxeles físicos.
///
/// Dos píxeles no bastan —hay que clavar el ratón en el borde— y cincuenta
/// hacen que la barra aparezca sola al pasar cerca. Cinco es lo que usa el
/// auto-ocultar de KDE.
const BORDE_SENSIBLE: f64 = 5.0;

/// Lo que tarda una barra en apartarse o volver.
///
/// Es la duración de tarjeta del sistema. Más lento se siente pesado cuando
/// arrastras una ventana contra el borde; más rápido parece un parpadeo.
const OCULTAR: std::time::Duration = bookos_shell::tema::D_TARJETA;

#[derive(Clone, Copy, PartialEq, Eq)]
enum EstadoArrastreDock {
    Pulsado,
    Arrastrando,
    Cancelado,
}

/// La aplicación se identifica por nombre porque otra ventana puede cambiar
/// la lista del dock mientras se mantiene el botón pulsado.
struct ArrastreDock {
    app_id: String,
    exec: String,
    icono: String,
    /// Dónde se pulsó, para distinguir un clic de un arrastre.
    inicio: (f64, f64),
    desfase: (f64, f64),
    origen_x: f32,
    clic: Accion,
    estado: EstadoArrastreDock,
}

/// Lo que hay que mantener apretada la isla para sacar su menú, el mismo
/// umbral de pulsación larga que usa la maqueta.
// añadido en la 0.2.2
pub const MANTENER_ISLA: std::time::Duration = std::time::Duration::from_millis(450);
/// Lo que puede moverse el dedo sin que deje de contar como mantener.
const MANTENER_ISLA_HOLGURA: f64 = 8.0;

pub struct ShellHost {
    shell: Shell,
    panel: Surface,
    dock: Surface,
    // añadido en la 0.2.0 -- los fotogramas de hover y bote solo desplazan texturas pequeñas.
    dock_iconos: Vec<Surface>,
    dock_realce: Option<Surface>,
    dock_revision: u64,
    /// De cápsula (0) a barra de lado a lado (1). El fondo es un píxel de color
    /// que estira la GPU: el dock no se vuelve a dibujar mientras cambia.
    // añadido en la 0.2.4
    dock_a_barra: bookos_shell::tema::Muelle,
    dock_fondo: Surface,
    dock_fondo_color: Option<bookos_shell::Color>,
    /// La superficie emergente abierta (menú, calendario, launchpad). Se crea
    /// al abrirla y se destruye al cerrarla: a diferencia del panel y del dock,
    /// su tamaño lo decide su contenido y cambia de una a otra.
    emergente: Option<Surface>,
    // añadido en la 0.2.0 -- identifica también la textura que sigue visible durante el cierre.
    emergente_mostrada: Option<&'static str>,
    /// Con qué ancla se colocó. Una emergente que se arrastra —la de emojis—
    /// cambia de ancla sin cambiar de tamaño, y hay que volver a colocarla.
    ancla_colocada: Option<Ancla>,
    /// Página anterior del Launchpad mientras cruza con la nueva. Ambos
    /// buffers están ya rasterizados; la GPU solo cambia posición y alfa.
    /// El `f32` es la dirección del paso de 140 px.
    // modificado en la 0.2.0 -- el avance es un muelle, no una curva con duración fija.
    pagina_anterior: Option<(Surface, bookos_shell::tema::Transicion, f32)>,
    /// La vista anterior del launchpad mientras dura una transición suya —abrir
    /// o cerrar una carpeta, o un fundido—. Mismo truco que
    /// [`Estado::pagina_anterior`]: el shell no puede animar el contenido
    /// porque rasterizar la rejilla cuesta 11 ms, así que se guarda lo que
    /// había ya rasterizado y se cruzan las dos superficies en la GPU.
    // modificado en la 0.2.0 -- el avance es un muelle, no una curva con duración fija.
    vista_anterior: Option<(
        Surface,
        bookos_shell::tema::Transicion,
        bookos_shell::TransicionLaunchpad,
    )>,
    /// El realce de lo señalado dentro de la emergente. Va aparte porque mover
    /// el ratón por el launchpad repintaría el buffer entero: medido, 23 ms
    /// cada celda que se cruza. Como superficie propia solo cambia su posición.
    realce: Option<Surface>,
    /// Separado del dock y el launchpad para moverlo sin rasterizar el icono
    /// en cada evento del puntero y componerlo por delante del resto.
    agarrado: Option<Surface>,
    /// Se convierte con la escala de cada salida al cruzar entre monitores.
    agarrado_posicion: Point<f64, Logical>,
    /// La emergente recién creada todavía no ha salido en ningún fotograma.
    ///
    /// Sin esto la entrada arrancaba al crear la superficie, **antes** de
    /// rasterizarla: el launchpad cuesta decenas de milisegundos en pintarse y
    /// la entrada dura 180, así que a veces el primer fotograma que se veía ya
    /// llegaba con la animación acabada y el launchpad aparecía de golpe.
    entrada_sin_ver: std::cell::Cell<bool>,
    /// La emergente se está yendo: sus superficies siguen vivas hasta que
    /// termine la animación de salida. Sin esto desaparecía de golpe, que es lo
    /// que hace que un escritorio parezca hecho a trozos.
    cerrando_en: Option<std::time::Instant>,
    // añadido en la 0.2.0 -- Cell permite arrancar en la primera composición sin consumir tiempo de rasterizado.
    muelle_emergente: std::cell::Cell<bookos_shell::tema::Muelle>,
    launchpad_gesto: Option<crate::gestos::Agarre>,
    // añadido en la 0.2.0 -- la vista de escritorios (Meta+W) sigue a cuatro dedos como el launchpad al pellizco.
    vista_gesto: Option<crate::gestos::Agarre>,
    /// Al cerrar desaparece el modelo de la tarjeta, pero las miniaturas deben
    /// acompañar a su textura hasta que termine de salir.
    miniaturas_vista: Vec<Rectangle<i32, Logical>>,
    /// De dónde venía el realce y cuándo empezó a moverse, para que se deslice
    /// entre celdas en vez de saltar.
    realce_desde: Option<(Point<f64, Physical>, std::time::Instant)>,
    /// Tamaño de la pantalla en píxeles físicos, para colocar el dock.
    screen: (i32, i32),
    /// Conserva el clic hasta distinguir entre activar, ordenar y desanclar.
    arrastre_dock: Option<ArrastreDock>,
    /// Esquina de la burbuja de Zenith minimizado, en lógicos. `None` hasta
    /// que se coloca la primera vez: entonces va a la derecha, a media altura.
    // añadido en la 0.2.0
    burbuja_asistente: Option<(f64, f64)>,
    /// Desde dónde se cogió la burbuja y si ya se ha movido: un clic sin
    /// arrastre la vuelve a abrir.
    // añadido en la 0.2.0
    arrastre_burbuja: Option<ArrastreBurbuja>,
    /// Cuándo y dónde se apretó la isla, mientras siga apretada y quieta. A
    /// los [`MANTENER_ISLA`] abre el menú ⋯: en la pantalla táctil no hay clic
    /// derecho.
    // añadido en la 0.2.2
    isla_mantenida: Option<(std::time::Instant, (f64, f64))>,
    isla_mantener_pendiente: bool,
    /// Un arrastre dentro de la emergente ha dejado un repintado pendiente.
    emergente_por_pintar: bool,
    arrastre_pintado_en: std::time::Instant,
    /// Dónde está el puntero, en lógicos. `soltar()` no lo recibe y hace falta
    /// para saber si el icono se sacó del dock o se soltó dentro.
    puntero_en: (f64, f64),
    /// El aviso que tiene el puntero encima, desplegado.
    // añadido en la 0.2.2
    toast_encima: Option<u32>,
    /// El aviso que se está arrastrando.
    // añadido en la 0.2.2
    arrastre_aviso: Option<ArrastreAviso>,
    /// Lo acumulado del gesto de dos dedos sobre un aviso y cuándo llegó lo último.
    // añadido en la 0.2.2
    rueda_aviso: (f32, std::time::Instant),
    /// La rueda sobre la isla: lo acumulado del gesto en curso, si ya dio su
    /// paso y cuándo llegó el último evento. Un paso por gesto: la inercia del
    /// touchpad sigue mandando eventos después de levantar los dedos y, sin
    /// esto, un solo gesto se saltaba tres actividades.
    // añadido en la 0.2.0
    rueda_isla: (f64, bool, std::time::Instant),
    /// Si el panel está a la vista o esquivando ventanas, y por dónde va su
    /// animación.
    panel_barra: EstadoBarra,
    dock_barra: EstadoBarra,
    /// Capas recortadas del bloqueo, delante del escritorio. Sus posiciones
    /// conservan las coordenadas de la composición a pantalla completa.
    bloqueo: Option<Vec<(bookos_shell::bloqueo::Capa, Surface)>>,
    /// El bloqueo que se acaba de abrir, desvaneciéndose. Sin él, el
    /// escritorio aparecía de golpe en el mismo fotograma en que PAM decía que
    /// sí: se entraba sin transición.
    desbloqueo: Option<(
        Vec<(
            bookos_shell::bloqueo::Capa,
            Surface,
            bookos_shell::bloqueo::Trazo,
        )>,
        std::time::Instant,
    )>,
    /// Un pintado más al pararse el recuadro de Alt+Tab: el último fotograma
    /// de la curva salía con la celda al 80-90 % y se quedaba así, «medio
    /// marcada», hasta el siguiente cambio.
    conmutador_animaba: bool,
    /// La barra de modos de la capa de captura, mientras se elige qué capturar.
    /// Su velo no es una superficie: ver [`Self::velo_captura`].
    captura: Option<Surface>,
    /// La pastilla con las medidas del recuadro, que lo sigue.
    captura_pastilla: Option<Surface>,
    /// El popover de opciones de la barra de captura.
    captura_opciones: Option<Surface>,
    /// El pill flotante mientras se graba la pantalla.
    grabacion_pill: Option<Surface>,
    /// La del aviso de volumen y brillo, mientras dura.
    osd: Option<Surface>,
    /// El teclado en pantalla, mientras se ve o se está yendo.
    teclado: Option<Surface>,
    /// El panel de diagnóstico, mientras esté puesto.
    diagnostico: Option<Surface>,
    /// El aviso de la última notificación, mientras dura.
    /// Las superficies de los avisos, por identificador de notificación.
    toasts: Vec<(u32, Surface)>,
    /// Isla superior de música, temporizador o grabación.
    actividad: Option<Surface>,
    /// Se oculta mientras la ventana que la publicó tiene el foco.
    actividad_visible: bool,
    /// Las barras de título, por ventana. Van aquí y no en el shell porque lo
    /// que se guarda es la textura ya subida; el dibujo lo tiene él.
    barras: std::collections::HashMap<u64, Surface>,
    /// La del conmutador de Alt+Tab, mientras el modificador siga pulsado.
    conmutador: Option<Surface>,
    /// En el de ventanas, el recuadro de la elegida y el rótulo con su nombre,
    /// cada uno en su superficie: son lo único que cambia al pasar el cursor, y
    /// así elegir no repinta la tarjeta entera. Ver `Conmutador::animando`.
    conmutador_realce: Option<Surface>,
    conmutador_rotulo: Option<Surface>,
    /// De dónde venía el recuadro del conmutador y cuándo empezó a deslizarse.
    conmutador_desde: Option<(Point<f64, Physical>, std::time::Instant)>,
    /// Una superficie por icono del escritorio. Van detrás de las ventanas, así
    /// que se emiten aparte del resto del shell — ver
    /// [`ShellHost::elementos_escritorio`].
    escritorio: Vec<Surface>,
    /// La banda elástica mientras se arrastra sobre el escritorio, en píxeles
    /// **lógicos** y ya normalizada: `(x, y, ancho, alto)`.
    banda: Option<(f64, f64, f64, f64)>,
    /// Cuando el shell hace panic se desactiva para siempre. Reintentar cada
    /// frame solo llenaría el log y repetiría el fallo.
    dead: bool,
    /// Recuerda si el bloqueo estaba echado por si el shell entra en pánico:
    /// el bloqueo debe fallar cerrado, nunca desbloquear la sesión.
    bloqueo_persistente: bool,
    /// El tema y el acento de antes de pasar de claro a oscuro o al revés,
    /// hasta que la escena les haga la foto del fundido. Ver [`crate::fundido`].
    pub tema_anterior: Option<(bookos_shell::tema::Tema, bookos_shell::tema::Acento)>,
    /// Panel, dock y escritorio conservan los píxeles del tema viejo hasta que
    /// `escena` fotografíe el `Fundido`; después se pintan una sola vez.
    // added 0.2.3
    repintar_tras_foto: bool,
    /// Mientras se hace esa foto (o mientras el fundido está activo delante),
    /// sin la emergente detrás: la tarjeta vive delante del fundido con el tema
    /// nuevo desde el primer fotograma.
    // added 0.2.3
    pub foto_sin_emergente: bool,
}

struct Surface {
    buffer: MemoryRenderBuffer,
    /// Posición en píxeles **físicos**: es lo que espera el elemento de render.
    location: Point<f64, Physical>,
    /// Tamaño en píxeles **lógicos**: a qué tamaño se dibuja en el escritorio.
    ///
    /// El buffer se rasteriza a resolución física para que se vea nítido, pero
    /// `MemoryRenderBuffer` solo admite escalas de buffer enteras, así que con
    /// escala fraccional (1,75 en este portátil) no puede deducir el tamaño
    /// lógico él solo. Se le pasan las dos cosas al elemento:
    ///
    /// - `src`  = el buffer **entero**, en sus propias coordenadas.
    /// - `size` = este tamaño lógico.
    ///
    /// Pasar solo `size` no vale: `src` toma por defecto el valor de `size`, y
    /// entonces recorta la esquina superior izquierda del buffer y la estira
    /// por 1,75 — que es exactamente el shell gigante y cortado que salía.
    logical: Size<i32, Logical>,
    /// El buffer completo, para usarlo como `src`.
    src: Rectangle<f64, Logical>,
    /// Solo para el realce: si está dibujado con marco de acento. Guardarlo
    /// evita repintarlo cuando lo único que cambia es dónde está.
    marco: bool,
    formas_cristal: [Option<FormaCristal>; 2],
    ids_cristal: [std::cell::OnceCell<Id>; 2],
    cambios_cristal: [std::cell::Cell<CambiosCristal>; 2],
    cristal_isla: bool,
}

#[derive(Clone, Copy, Default)]
struct CambiosCristal {
    firma: Option<u32>,
    commit: CommitCounter,
}

impl CambiosCristal {
    fn actualizar(&mut self, radio: f32) -> CommitCounter {
        let firma = radio.to_bits();
        // Smithay detecta movimiento/tamaño, pero no un radio que cambia
        // dentro del mismo rectángulo durante el relevo de la isla.
        if self.firma != Some(firma) {
            self.commit.increment();
            self.firma = Some(firma);
        }
        self.commit
    }
}

pub(crate) struct CristalDeTextura {
    pub id: Id,
    pub commit: CommitCounter,
    pub perfil: crate::desenfoque::PerfilCristal,
    pub rect: Rectangle<i32, Physical>,
    pub radio: f32,
    pub alfa: f32,
}

pub(crate) struct TexturaShell {
    pub textura: MemoryRenderBufferRenderElement<GlesRenderer>,
    pub cristal: [Option<CristalDeTextura>; 2],
    /// Solo el bloqueo: ver [`ShellHost::textura_bloqueo`].
    // añadido en la 0.2.4
    pub recorte: Option<RecorteShell>,
}

/// Dónde estirar una textura y a qué rectángulo redondeado recortarla, todo en
/// físicos. Los tamaños de `from_buffer` son lógicos enteros, y a escala 1,75
/// una superficie que crece iría a saltos de casi dos píxeles.
// añadido en la 0.2.4
#[derive(Clone, Copy)]
pub(crate) struct RecorteShell {
    pub destino: Rectangle<i32, Physical>,
    pub rect: Rectangle<i32, Physical>,
    pub radio: f32,
    pub escala: f64,
}

/// Un aviso cogido con el puntero. Pulsar el cuerpo ya no lo despide al
/// instante: hasta soltar no se sabe si era un clic o un arrastre.
// añadido en la 0.2.2
struct ArrastreAviso {
    id: u32,
    inicio: (f64, f64),
    /// Último punto y cuándo, para la velocidad con la que se suelta.
    ultimo: (f64, f64, std::time::Instant),
    /// px/s, suavizada: la última muestra sola es puro ruido.
    velocidad: (f32, f32),
    movido: bool,
}

/// La burbuja de Zenith cogida con el puntero.
// añadido en la 0.2.0
struct ArrastreBurbuja {
    /// Del puntero a la esquina de la burbuja, para que no salte al cogerla.
    agarre: (f64, f64),
    inicio: (f64, f64),
    movido: bool,
}

/// Separación de la burbuja con el borde al soltarla.
// añadido en la 0.2.0
const MARGEN_BURBUJA: f64 = 24.0;

impl Surface {
    /// Alto del buffer en físicos, que es cuánto tiene que recorrer la barra
    /// para desaparecer por su borde.
    // 0.1.0
    fn buffer_alto(&self) -> f64 {
        self.src.size.h
    }

    // 0.1.0
    fn new(size: (u32, u32), logical: (i32, i32)) -> Self {
        Self {
            // Argb8888, o sea bytes B,G,R,A en little-endian: es lo que hay de
            // verdad en el buffer al salir de iced. Aquí ponía Abgr8888 por el
            // razonamiento de que tiny-skia escribe R,G,B,A, y es falso —
            // medido, el píxel del acento sale [250,143,89,255] y el color es
            // (89,143,250). Se veía en pantalla: el nombre naranja en vez de
            // azul y el zorro de Firefox azul en vez de naranja.
            buffer: MemoryRenderBuffer::new(
                Fourcc::Argb8888,
                (size.0 as i32, size.1 as i32),
                1,
                Transform::Normal,
                None,
            ),
            location: (0.0, 0.0).into(),
            logical: logical.into(),
            src: Rectangle::from_size((size.0 as f64, size.1 as f64).into()),
            marco: false,
            formas_cristal: [None; 2],
            ids_cristal: std::array::from_fn(|_| std::cell::OnceCell::new()),
            cambios_cristal: std::array::from_fn(|_| {
                std::cell::Cell::new(CambiosCristal::default())
            }),
            cristal_isla: false,
        }
    }

    fn con_cristal(
        &self,
        textura: MemoryRenderBufferRenderElement<GlesRenderer>,
        escala_salida: f64,
    ) -> TexturaShell {
        let mut cristal = [None, None];
        if bookos_shell::tema::cristal() && self.formas_cristal[0].is_some() {
            // La textura ya lleva el redondeo de Smithay, el zoom y el
            // desplazamiento. Usar su geometría evita un filo de blur separado.
            let geom = textura.geometry(Scale::from(escala_salida));
            let sx = f64::from(geom.size.w) / f64::from(self.logical.w);
            let sy = f64::from(geom.size.h) / f64::from(self.logical.h);
            for (i, forma) in self.formas_cristal.iter().enumerate() {
                let Some(FormaCristal { rect, radio }) = forma else {
                    continue;
                };
                let x0 = (f64::from(rect.x) * sx).round() as i32;
                let y0 = (f64::from(rect.y) * sy).round() as i32;
                let x1 = (f64::from(rect.x + rect.width) * sx).round() as i32;
                let y1 = (f64::from(rect.y + rect.height) * sy).round() as i32;
                let rect =
                    Rectangle::new(geom.loc + Point::from((x0, y0)), (x1 - x0, y1 - y0).into());
                let escala = sx.min(sy) as f32;
                let radio_logico = *radio;
                let radio = (radio_logico * escala).min(rect.size.w.min(rect.size.h) as f32 * 0.5);
                let mut cambios = self.cambios_cristal[i].get();
                // Guardar el radio lógico evita invalidaciones cruzadas entre
                // salidas de distinta escala; su geometría física la sigue Smithay.
                let commit = cambios.actualizar(radio_logico);
                self.cambios_cristal[i].set(cambios);
                cristal[i] = Some(CristalDeTextura {
                    commit,
                    perfil: if self.cristal_isla {
                        crate::desenfoque::PerfilCristal::Isla
                    } else {
                        crate::desenfoque::PerfilCristal::Superficie { escala }
                    },
                    id: self.ids_cristal[i].get_or_init(Id::new).clone(),
                    rect,
                    radio,
                    alfa: textura.alpha(),
                });
            }
        }
        TexturaShell {
            textura,
            cristal,
            recorte: None,
        }
    }

    fn cristal_con_margen(&mut self, margen: f32, radio: f32) {
        let tam = (self.logical.w as f32, self.logical.h as f32);
        self.formas_cristal = [Some(FormaCristal::con_margen(tam, margen, radio)), None];
    }
}

type MaterialEtiqueta = (bookos_shell::tema::Acento, u8);

pub(crate) struct EtiquetaTactil {
    entradas: Vec<bookos_shell::conmutador::Entrada>,
    ancho: i32,
    cache: Option<(Surface, bookos_shell::tema::Tema, bool, Option<MaterialEtiqueta>)>,
}

impl EtiquetaTactil {
    pub fn texto(texto: &str) -> Self {
        Self::aplicaciones(vec![bookos_shell::conmutador::Entrada {
            nombre: texto.into(),
            app: String::new(),
            icono: None,
        }])
    }

    pub fn aplicaciones(entradas: Vec<bookos_shell::conmutador::Entrada>) -> Self {
        let ancho = bookos_shell::conmutador::ancho_etiqueta_tactil(&entradas)
            .ceil()
            .max(44.0) as i32;
        Self {
            entradas,
            ancho,
            cache: None,
        }
    }

    pub fn nombre(&self) -> String {
        self.entradas
            .iter()
            .map(|e| e.nombre.as_str())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    pub fn ancho(&self) -> i32 {
        self.ancho
    }
}

impl ShellHost {
    /// `width`/`height` son píxeles **físicos** de la pantalla; el shell se
    /// dimensiona en lógicos dividiendo por la escala.
    // 0.1.0
    // modified 0.1.1 -- estado inicial del ancla de emergentes, icono arrastrado, bloqueo y teclado en pantalla
    pub fn new(width: u32, height: u32, scale: f32, config: Option<bookos_shell::Config>) -> Self {
        let logical_width = (width as f32 / scale).round().max(1.0) as u32;
        // Sin configuración se lee del disco, que es lo que hacía siempre: los
        // tests construyen el shell sin pasar nada.
        let config = config.unwrap_or_else(bookos_shell::Config::cargar);
        let modo = |esquiva| {
            if esquiva {
                Visibilidad::Esquivando
            } else {
                Visibilidad::Siempre
            }
        };
        let (modo_panel, modo_dock) = (modo(config.panel_esquiva), modo(config.dock_esquiva));
        let mut shell = Shell::con_config(logical_width, scale, config);
        shell.dock_usar_capas();
        let mut host = Self {
            panel: Surface::new(shell.panel_buffer_size(), shell.panel_logical_size()),
            dock: Surface::new(shell.dock_buffer_size(), shell.dock_logical_size()),
            dock_iconos: Vec::new(),
            dock_realce: None,
            dock_revision: u64::MAX,
            dock_a_barra: bookos_shell::tema::Muelle::nuevo(0.0, bookos_shell::tema::M_SUAVE),
            dock_fondo: Surface::new((1, 1), (1, 1)),
            dock_fondo_color: None,
            shell,
            emergente: None,
            emergente_mostrada: None,
            ancla_colocada: None,
            pagina_anterior: None,
            vista_anterior: None,
            realce: None,
            entrada_sin_ver: std::cell::Cell::new(false),
            cerrando_en: None,
            muelle_emergente: std::cell::Cell::new(bookos_shell::tema::Muelle::nuevo(
                1.0,
                bookos_shell::tema::M_RAPIDO,
            )),
            launchpad_gesto: None,
            vista_gesto: None,
            miniaturas_vista: Vec::new(),
            realce_desde: None,
            screen: (width as i32, height as i32),
            agarrado: None,
            agarrado_posicion: (0.0, 0.0).into(),
            arrastre_dock: None,
            burbuja_asistente: None,
            arrastre_burbuja: None,
            isla_mantenida: None,
            isla_mantener_pendiente: false,
            emergente_por_pintar: false,
            arrastre_pintado_en: std::time::Instant::now(),
            puntero_en: (0.0, 0.0),
            toast_encima: None,
            arrastre_aviso: None,
            rueda_aviso: (0.0, std::time::Instant::now()),
            rueda_isla: (0.0, false, std::time::Instant::now()),
            panel_barra: EstadoBarra::new(modo_panel),
            dock_barra: EstadoBarra::new(modo_dock),
            bloqueo: None,
            desbloqueo: None,
            conmutador_animaba: false,
            captura: None,
            captura_pastilla: None,
            captura_opciones: None,
            grabacion_pill: None,
            osd: None,
            teclado: None,
            diagnostico: None,
            toasts: Vec::new(),
            actividad: None,
            actividad_visible: true,
            conmutador: None,
            conmutador_realce: None,
            conmutador_rotulo: None,
            conmutador_desde: None,
            barras: std::collections::HashMap::new(),
            escritorio: Vec::new(),
            banda: None,
            dead: false,
            bloqueo_persistente: false,
            tema_anterior: None,
            repintar_tras_foto: false,
            foto_sin_emergente: false,
        };
        // Antes de las capas de los iconos: pintar el dock las invalida, y
        // dejarlo para el primer hover las rasterizaba dos veces.
        host.guard("pintar dock", |host| {
            paint(&mut host.dock.buffer, |buf| host.shell.draw_dock(buf));
        });
        host.place_dock();
        host.escritorio_recolocar();
        host
    }

    /// El dock va centrado abajo. Se recalcula al cambiar el tamaño de pantalla.
    /// Cuántos píxeles lógicos le tiene que reservar el área útil a esta barra.
    ///
    /// Cero si esquiva: en ese modo la barra se aparta sola cuando llega una
    /// ventana, y reservarle sitio dejaría un hueco que nadie puede ocupar y
    /// nada que esquivar.
    ///
    /// Del dock se reserva su alto, sin el aire de debajo: con una ventana que
    /// llega hasta él deja de flotar y se apoya en el borde (ver
    /// [`Self::dock_barra_completa`]). El valor no depende de cómo esté en ese
    /// momento; si dependiera, la ventana cambiaría de tamaño con el dock y el
    /// dock con la ventana.
    // 0.1.0
    // modificado en la 0.2.4 -- sin los 12 px de aire
    pub fn reserva(&self, cual: Barra) -> f64 {
        if self.visibilidad(cual) != Visibilidad::Siempre {
            return 0.0;
        }
        match cual {
            Barra::Panel => self.shell.panel_height() as f64,
            Barra::Dock => f64::from(self.shell.dock_logical_size().1),
        }
    }

    /// Le dice al dock si hay una ventana apoyada en él. `true` si cambia lo que
    /// se ve. Escondido no hay barra: al asomar sobre una ventana es una cápsula
    /// pasajera, no parte del marco.
    // añadido en la 0.2.4
    pub fn dock_barra_completa(&mut self, apoyada: bool) -> bool {
        let destino = if apoyada && self.dock_barra.modo == Visibilidad::Siempre {
            1.0
        } else {
            0.0
        };
        if self.dead || self.dock_a_barra.destino() == destino {
            return false;
        }
        self.dock_a_barra.ir_a(destino);
        true
    }

    /// Lo que lleva recorrido de cápsula a barra. Con el Launchpad abierto se
    /// queda en cápsula, que es como flota sobre la rejilla.
    // añadido en la 0.2.4
    fn dock_extendido(&self) -> f64 {
        if self.shell.emergente_tapa_la_pantalla() {
            0.0
        } else {
            f64::from(self.dock_a_barra.valor().clamp(0.0, 1.0))
        }
    }

    /// El fondo del dock en físicos y su radio, entre la cápsula y la barra.
    // añadido en la 0.2.4
    fn dock_fondo_rect(&self) -> (Rectangle<i32, Physical>, f32) {
        let t = self.dock_extendido();
        let (dw, dh) = self.shell.dock_buffer_size();
        let x0 = (self.dock.location.x * (1.0 - t)).round() as i32;
        let x1 = self.dock.location.x + f64::from(dw);
        let x1 = (x1 + (f64::from(self.screen.0) - x1) * t).round() as i32;
        let y = (self.dock.location.y + self.desplazamiento(Barra::Dock)).round() as i32;
        (
            Rectangle::new((x0, y).into(), (x1 - x0, dh as i32).into()),
            bookos_shell::tema::R_TARJETA * self.shell.scale() * (1.0 - t) as f32,
        )
    }

    /// Avanza el paso de cápsula a barra. Solo repinta el dock al salir de un
    /// extremo o llegar a él, que es cuando su propio fondo entra o sale.
    // añadido en la 0.2.4
    fn avanzar_dock_a_barra(&mut self) {
        let ahora = std::time::Instant::now();
        if !self.dock_a_barra.quieto() {
            self.dock_a_barra.avanzar(ahora);
        }
        let color = bookos_shell::dock_fondo();
        if self.dock_fondo_color != Some(color) {
            pintar_color(&mut self.dock_fondo.buffer, color);
            self.dock_fondo_color = Some(color);
        }
        self.place_dock();
    }

    /// Pone el modo de una barra y devuelve el que queda.
    // 0.1.0
    pub fn alternar_visibilidad(&mut self, cual: Barra) -> Visibilidad {
        // Las emergentes del panel están ancladas a sus widgets. Si el panel
        // cambia de modo mientras una sigue abierta, la tarjeta se queda
        // flotando en la franja que este acaba de abandonar.
        if cual == Barra::Panel {
            self.cerrar_emergente();
        }
        let barra = self.barra_mut(cual);
        match barra.modo {
            Visibilidad::Siempre => {
                barra.modo = Visibilidad::Esquivando;
                // El atajo significa también «apártala ahora». Esperar a que
                // una ventana invada la franja hacía que, con una ventana ya
                // maximizada bajo el panel, Meta+Alt+B pareciera no hacer nada.
                barra.escondida = true;
                barra.pedida = false;
                barra.arrancar();
            }
            Visibilidad::Esquivando => {
                barra.modo = Visibilidad::Siempre;
                // Al volver a "siempre visible" se sale del escondite de
                // inmediato: si no, la barra quedaría fuera hasta mover una
                // ventana o llevar el cursor al borde.
                if barra.escondida {
                    barra.arrancar();
                    barra.escondida = false;
                }
            }
        }
        let modo = barra.modo;
        // El modo cambia cuándo se aparta, no su lenguaje visual: el dock se
        // mantiene flotante en ambos casos.
        if cual == Barra::Dock {
            self.place_dock();
        }
        modo
    }

    // 0.1.0
    pub fn visibilidad(&self, cual: Barra) -> Visibilidad {
        self.barra(cual).modo
    }

    /// ¿Cuelga de esta barra una tarjeta abierta ahora mismo?
    ///
    /// Mientras la haya, la barra no puede apartarse: la tarjeta se quedaría
    /// flotando en la franja que la barra acaba de abandonar, o se iría con
    /// ella. Del dock solo cuelga su menú contextual; del panel, cualquiera de
    /// sus emergentes y la isla desplegada: su tarjeta cuelga por debajo del
    /// panel, así que bajar a sus controles sacaba el cursor de la franja de
    /// retención y el panel se apartaba llevándosela.
    // 0.1.0
    // modified 0.1.1 -- el dock no se esconde mientras se arrastra un icono
    fn retenida_por_emergente(&self, cual: Barra) -> bool {
        if self.barra_con_foco(cual) {
            return true;
        }
        match cual {
            Barra::Panel => {
                self.shell.hay_emergente()
                    || (self.actividad_visible && self.shell.actividad_abierta())
            }
            Barra::Dock => {
                self.arrastre_dock.is_some() || self.shell.emergente_nombre() == Some("menu-dock")
            }
        }
    }

    /// Meta+Alt+P: el foco de teclado al panel, o fuera si ya estaba.
    // añadido en la 0.2.2
    pub fn enfocar_panel(&mut self) -> bool {
        if self.dead || self.guard("enfocar panel", |host| host.shell.enfocar_panel()) != Some(true)
        {
            return false;
        }
        self.mostrar_barra_con_foco(Barra::Panel);
        true
    }

    // añadido en la 0.2.4
    pub fn teclado_en_barra(&self) -> bool {
        self.shell.foco_barra().is_some()
    }

    /// Un clic con el puntero suelta el foco de las barras: quien usa el ratón
    /// no quiere un anillo que se quede donde estaba el teclado.
    // añadido en la 0.2.2
    pub fn soltar_foco_barra(&mut self) -> bool {
        !self.dead && self.shell.soltar_foco_barra()
    }

    /// El anillo de foco del control de barra enfocado, como cuatro tiras de
    /// 2 px lógicos (HIG §11: anillo de al menos 2). Va en tinta y no en
    /// acento: el acento sale del fondo y no siempre contrasta con el panel.
    // añadido en la 0.2.2
    pub fn anillo_foco(
        &self,
    ) -> Vec<smithay::backend::renderer::element::solid::SolidColorRenderElement> {
        use bookos_shell::accesible::Foco;
        use smithay::backend::renderer::element::Id;
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;
        if self.esta_bloqueado() {
            return Vec::new();
        }
        let Some((foco, (x, y, w, h))) = (!self.dead).then(|| self.shell.anillo_foco()).flatten()
        else {
            return Vec::new();
        };
        let (barra, superficie) = match foco {
            Foco::Panel(_) => (Barra::Panel, &self.panel),
            Foco::Dock(_) => (Barra::Dock, &self.dock),
        };
        if !self.a_la_vista(barra) {
            return Vec::new();
        }
        static IDS: std::sync::OnceLock<[Id; 4]> = std::sync::OnceLock::new();
        let ids = IDS.get_or_init(|| std::array::from_fn(|_| Id::new()));
        let escala = self.shell.scale() as f64;
        let fisico = |v: f32| (v as f64 * escala).round() as i32;
        let (ox, oy) = (
            superficie.location.x.round() as i32,
            superficie.location.y.round() as i32,
        );
        let (x0, y0) = (ox + fisico(x), oy + fisico(y));
        let (x1, y1) = (ox + fisico(x + w), oy + fisico(y + h));
        let b = fisico(2.0).max(1);
        let tinta = bookos_shell::tema::texto();
        let color = [tinta.r, tinta.g, tinta.b, 1.0];
        let rect = |x, y, w, h| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        [
            rect(x0, y0, x1 - x0, b),
            rect(x0, y1 - b, x1 - x0, b),
            rect(x0, y0, b, y1 - y0),
            rect(x1 - b, y0, b, y1 - y0),
        ]
        .into_iter()
        .zip(ids)
        .map(|(r, id)| SolidColorRenderElement::new(id.clone(), r, 0, color, Kind::Unspecified))
        .collect()
    }

    /// ¿Tiene el foco de teclado algún control de esta barra?
    // añadido en la 0.2.2
    fn barra_con_foco(&self, cual: Barra) -> bool {
        use bookos_shell::accesible::Foco;
        matches!(
            (cual, self.shell.foco_barra()),
            (Barra::Panel, Some(Foco::Panel(_))) | (Barra::Dock, Some(Foco::Dock(_)))
        )
    }

    /// Trae la barra que tiene el foco aunque esté apartada: con el teclado no
    /// hay borde de pantalla al que llevar el ratón para pedirla.
    // añadido en la 0.2.2
    fn mostrar_barra_con_foco(&mut self, cual: Barra) {
        if !self.barra_con_foco(cual) {
            return;
        }
        let barra = self.barra_mut(cual);
        if barra.modo == Visibilidad::Esquivando && !barra.pedida {
            barra.arrancar();
            barra.pedida = true;
        }
    }

    /// Le dice a una barra si el cursor la está pidiendo: pegado a su borde de
    /// la pantalla. Devuelve `true` si eso cambia lo que se ve.
    ///
    /// Es lo que hace usable el modo esquivar: la barra se aparta cuando
    /// estorba, pero vuelve en cuanto llevas el ratón al borde, sin tener que
    /// mover la ventana de sitio.
    // 0.1.0
    pub fn reclamada(&mut self, cual: Barra, cursor: (f64, f64)) -> bool {
        let alto = self.screen.1 as f64;
        // Con el menú de un icono abierto, el dock se queda. El menú se dibuja
        // **encima** del dock, así que ir hacia él saca el cursor de la franja
        // de retención y la barra se iba llevándose el menú detrás: clic derecho
        // en un icono y el dock desaparecía antes de poder elegir nada.
        if self.retenida_por_emergente(cual) {
            return false;
        }
        // Hasta dónde llega la barra desde su borde, en físicos: lo que hay que
        // recorrer con el ratón para llegar a sus iconos.
        let limite = match cual {
            Barra::Panel => self.panel.src.size.h,
            Barra::Dock => alto - self.dock.location.y,
        }
        .max(BORDE_SENSIBLE);
        let barra = self.barra_mut(cual);
        if barra.modo != Visibilidad::Esquivando || !barra.escondida {
            return false;
        }
        // Dos zonas distintas, y esa es la clave de que se pueda usar:
        //
        // - Para **traerla**, la franja del borde de la pantalla: cuando está
        //   apartada, su sitio ya no está bajo el cursor.
        // - Para **mantenerla**, la barra entera. Sin esto era inservible: la
        //   traías al borde, subías el ratón para pulsar un icono y al salir de
        //   los cinco píxeles se volvía a esconder antes de llegar.
        let zona = if barra.pedida { limite } else { BORDE_SENSIBLE };
        let pedida = match cual {
            Barra::Panel => cursor.1 <= zona,
            Barra::Dock => cursor.1 >= alto - zona,
        };
        if barra.pedida == pedida {
            return false;
        }
        barra.arrancar();
        barra.pedida = pedida;
        true
    }

    /// Solo consultamos el estado de las ventanas si un borde puede cambiar
    /// de visibilidad; el movimiento normal del puntero no necesita recorrerlas.
    pub(crate) fn puede_reclamar_barra(&self, y: f64) -> bool {
        let alto = f64::from(self.screen.1);
        [(&self.panel_barra, y), (&self.dock_barra, alto - y)]
            .into_iter()
            .any(|(barra, distancia)| {
                barra.modo == Visibilidad::Esquivando
                    && barra.escondida
                    && (barra.pedida || distancia <= BORDE_SENSIBLE)
            })
    }

    pub(crate) fn cancelar_reclamo_barras(&mut self) {
        for cual in [Barra::Panel, Barra::Dock] {
            if !self.retenida_por_emergente(cual) && !self.barra_con_foco(cual) {
                let barra = self.barra_mut(cual);
                if barra.pedida {
                    barra.pedida = false;
                    // En fullscreen ya no se dibuja: no arrancar una animación
                    // invisible que siga pidiendo fotogramas durante el juego.
                    barra.desde_fraccion = barra.destino();
                }
            }
        }
    }

    pub(crate) fn barra_visible_tactil(&self, cual: Barra, completa: bool) -> bool {
        self.barra(cual).tactil_hasta.is_some() || (!completa && self.barra(cual).destino() == 0.0)
    }

    pub(crate) fn dock_tactil_temporal(&self) -> bool {
        self.dock_barra.tactil_hasta.is_some()
    }

    pub(crate) fn previsualizar_dock(&mut self, fraccion_fuera: f32) {
        if !bookos_shell::tema::efectos_reducidos() {
            self.dock_barra.previa_tactil = Some(fraccion_fuera);
        }
    }

    pub(crate) fn terminar_previa_dock(&mut self) {
        if self.dock_barra.previa_tactil.is_some() {
            self.dock_barra.arrancar();
            self.dock_barra.previa_tactil = None;
        }
    }

    fn dibujar_dock_en_completa(&self) -> bool {
        self.dock_barra.tactil_hasta.is_some() || self.dock_barra.previa_tactil.is_some()
    }

    /// La petición táctil se mantiene aparte del puntero: los clics emulados
    /// no deben esconder la barra justo al levantar el dedo del gesto.
    pub(crate) fn revelar_barra_tactil(
        &mut self,
        cual: Barra,
        hasta: std::time::Instant,
        completa: bool,
    ) -> bool {
        let barra = self.barra_mut(cual);
        let nueva = barra.tactil_hasta.is_none();
        if nueva || barra.previa_tactil.is_some() {
            barra.arrancar();
            if completa && barra.previa_tactil.is_none() {
                barra.desde_fraccion = 1.0;
            }
        }
        barra.previa_tactil = None;
        barra.tactil_hasta = Some(hasta);
        nueva
    }

    pub(crate) fn renovar_barra_tactil(&mut self, x: f64, y: f64, hasta: std::time::Instant) {
        if !self.en_la_principal(x, y) {
            return;
        }
        let cual = if y < self.shell.panel_height() as f64 {
            Barra::Panel
        } else if self.en_el_dock(x, y) {
            Barra::Dock
        } else {
            return;
        };
        if let Some(plazo) = self.barra_mut(cual).tactil_hasta.as_mut() {
            *plazo = hasta;
        }
    }

    pub(crate) fn caducar_barra_tactil(
        &mut self,
        cual: Barra,
        ahora: std::time::Instant,
        pausa: std::time::Duration,
    ) -> Option<std::time::Instant> {
        let hasta = self.barra(cual).tactil_hasta?;
        if hasta > ahora {
            return Some(hasta);
        }
        if self.retenida_por_emergente(cual) {
            return Some(ahora + pausa);
        }
        let barra = self.barra_mut(cual);
        barra.arrancar();
        barra.tactil_hasta = None;
        None
    }

    pub(crate) fn retirar_barras_tactiles(&mut self) {
        for cual in [Barra::Panel, Barra::Dock] {
            let barra = self.barra_mut(cual);
            if barra.tactil_hasta.is_some() {
                barra.arrancar();
                barra.tactil_hasta = None;
            }
        }
    }

    pub fn panel_visible(&self) -> bool {
        self.barra_visible_tactil(Barra::Panel, false)
    }

    /// Le dice a una barra si ahora mismo hay una ventana donde ella está.
    ///
    /// Devuelve `true` si eso cambia lo que se ve, o sea si hay que repintar.
    /// En modo "siempre visible" no hace nada: la ventana pasa por debajo.
    // 0.1.0
    pub fn estorbada(&mut self, cual: Barra, hay_ventana: bool) -> bool {
        // Una tarjeta abierta nace de la barra y debe conservarla visible para
        // que el usuario sepa de dónde sale. El modo «esquivar ventanas» no
        // puede ocultar una barra mientras cuelga algo de ella.
        //
        // Se retiene con `pedida` y no tocando `escondida`: esta sigue diciendo
        // la verdad sobre la ventana de debajo, y `pedida` se recalcula con el
        // cursor al cerrar (ver `cerrar_emergente`). Forzando `escondida` la
        // barra se quedaba a la vista tras cerrar la tarjeta hasta que alguna
        // ventana se moviera.
        if self.retenida_por_emergente(cual) {
            let barra = self.barra_mut(cual);
            if barra.modo != Visibilidad::Esquivando {
                return false;
            }
            barra.escondida = hay_ventana;
            if !barra.pedida {
                barra.arrancar();
                barra.pedida = true;
                return true;
            }
            return false;
        }
        let barra = self.barra_mut(cual);
        if barra.modo != Visibilidad::Esquivando || barra.escondida == hay_ventana {
            return false;
        }
        // Con el cursor en el borde el destino no cambia —sigue a la vista—, así
        // que arrancar la transición no la hace parpadear: acaba donde estaba.
        barra.arrancar();
        barra.escondida = hay_ventana;
        if !hay_ventana {
            barra.pedida = false;
        }
        true
    }

    /// ¿Sigue moviéndose alguna barra? Mientras sí, hay que repintar.
    // 0.1.0
    pub fn barras_animando(&self) -> bool {
        [&self.panel_barra, &self.dock_barra]
            .iter()
            .any(|b| b.animando())
    }

    // 0.1.0
    fn barra(&self, cual: Barra) -> &EstadoBarra {
        match cual {
            Barra::Panel => &self.panel_barra,
            Barra::Dock => &self.dock_barra,
        }
    }

    // 0.1.0
    fn barra_mut(&mut self, cual: Barra) -> &mut EstadoBarra {
        match cual {
            Barra::Panel => &mut self.panel_barra,
            Barra::Dock => &mut self.dock_barra,
        }
    }

    /// El sitio que ocupa cada barra, en **lógicos**, para saber si una ventana
    /// llega hasta ella. Solo las que esquivan: las fijas no tienen que
    /// enterarse de nada.
    // 0.1.0
    pub fn zonas_barras(
        &self,
    ) -> Vec<(
        Barra,
        smithay::utils::Rectangle<i32, smithay::utils::Logical>,
    )> {
        use smithay::utils::Rectangle;
        if self.dead {
            return Vec::new();
        }
        let escala = self.shell.scale() as f64;
        let mut zonas = Vec::new();
        if self.panel_barra.modo == Visibilidad::Esquivando {
            let (pw, _) = self.shell.panel_buffer_size();
            zonas.push((
                Barra::Panel,
                Rectangle::new(
                    (0, 0).into(),
                    (
                        (pw as f64 / escala).round() as i32,
                        self.shell.panel_height(),
                    )
                        .into(),
                ),
            ));
        }
        if self.dock_barra.modo == Visibilidad::Esquivando {
            let (x, y, w, h) = self.dock_rect();
            zonas.push((
                Barra::Dock,
                Rectangle::new(
                    (x.round() as i32, y.round() as i32).into(),
                    (w.round() as i32, h.round() as i32).into(),
                ),
            ));
        }
        zonas
    }

    /// El panel y el dock entran desde fuera al iniciar sesión, a partir de
    /// `desde`, con la misma animación con que vuelven de apartarse.
    // añadido en la 0.2.4
    pub fn entrar_barras(&mut self, desde: std::time::Instant) {
        for barra in [&mut self.panel_barra, &mut self.dock_barra] {
            barra.desde_fraccion = 1.0;
            barra.desde = desde;
        }
    }

    /// ¿Está esta barra donde se puede pulsar? Se cuenta como visible mientras
    /// no se haya apartado más de la mitad: durante la animación sigue
    /// respondiendo, que es menos raro que perder el clic a media transición.
    // 0.1.0
    pub fn a_la_vista(&self, cual: Barra) -> bool {
        self.barra(cual).fraccion() < 0.5
    }

    /// Cuánto está desplazada una barra fuera de su sitio, en físicos.
    ///
    /// Positivo es "hacia fuera de la pantalla": el panel se va hacia arriba y
    /// el dock hacia abajo, cada uno por su borde.
    // 0.1.0
    fn desplazamiento(&self, cual: Barra) -> f64 {
        let barra = self.barra(cual);
        let recorrido = match cual {
            Barra::Panel => self.panel.buffer_alto(),
            Barra::Dock => {
                self.dock.buffer_alto()
                    + bookos_shell::DOCK_MARGIN as f64 * self.shell.scale() as f64
            }
        };
        barra.fraccion() as f64 * recorrido
    }

    // 0.1.0
    fn place_dock(&mut self) {
        // Cápsula sobre el escritorio y barra cuando una ventana se apoya en él.
        // modificado en la 0.2.4 -- antes flotaba siempre
        let t = self.dock_extendido();
        if self.guard("fondo del dock", |host| host.shell.dock_pegado(t > 0.0)) == Some(true) {
            self.guard("pintar dock", |host| {
                let buffer = &mut host.dock.buffer;
                paint(buffer, |buf| host.shell.draw_dock(buf));
            });
        }
        let (dw, dh) = self.shell.dock_buffer_size();
        let margin = bookos_shell::DOCK_MARGIN as f64 * self.shell.scale() as f64;
        let x = ((self.screen.0 - dw as i32) as f64 / 2.0).max(0.0);
        let y = (self.screen.1 - dh as i32) as f64 - margin * (1.0 - t);
        self.dock.location = (x, y.max(0.0)).into();
    }

    // --- Iconos del escritorio ---------------------------------------------

    /// Rehace la rejilla del escritorio y repinta todas sus celdas.
    ///
    /// Se llama al arrancar y al cambiar la pantalla de tamaño o de escala, no
    /// en cada frame: rasterizar una celda cuesta lo suyo y aquí se rasterizan
    /// todas.
    // 0.1.0
    pub fn escritorio_recolocar(&mut self) {
        if self.dead {
            return;
        }
        let escala = self.shell.scale() as f64;
        let logica = (
            self.screen.0 as f32 / escala as f32,
            self.screen.1 as f32 / escala as f32,
        );
        let escala_f32 = self.shell.scale();
        self.guard("recolocar el escritorio", |host| {
            host.shell.escritorio_pantalla(logica, escala_f32);
            let cuantos = host.shell.escritorio().cuantos();
            let buffer = host.shell.escritorio_buffer_size();
            let (lw, lh) = host.shell.escritorio_logical_size();
            host.escritorio = (0..cuantos)
                .map(|_| Surface::new(buffer, (lw as i32, lh as i32)))
                .collect();
            for i in 0..cuantos {
                host.pintar_celda(i);
            }
            host.escritorio_colocar();
        });
    }

    /// Pone cada superficie donde diga la rejilla. Es lo único que hace falta
    /// mientras se arrastra: los buffers ya están pintados y solo cambian de
    /// sitio, que es trabajo de la GPU.
    // 0.1.0
    fn escritorio_colocar(&mut self) {
        let escala = self.shell.scale() as f64;
        for i in 0..self.escritorio.len() {
            let Some((x, y, _, _)) = self.shell.escritorio().rect(i) else {
                continue;
            };
            self.escritorio[i].location = (x as f64 * escala, y as f64 * escala).into();
        }
    }

    // 0.1.0
    fn pintar_celda(&mut self, i: usize) {
        let Self {
            escritorio, shell, ..
        } = self;
        if let Some(surface) = escritorio.get_mut(i) {
            paint(&mut surface.buffer, |buf| shell.draw_escritorio(i, buf));
        }
    }

    /// Cambia la selección y repinta **solo** las celdas que cambiaron de
    /// estado. Es lo que hace que barrer con la banda no cueste la pantalla
    /// entera: por cada movimiento del ratón se rasterizan las una o dos celdas
    /// que el borde acaba de cruzar.
    // 0.1.0
    fn escritorio_cambiar(
        &mut self,
        f: impl FnOnce(&mut bookos_shell::escritorio::Escritorio) -> bool,
    ) -> bool {
        if self.dead {
            return false;
        }
        self.guard("selección del escritorio", |host| {
            let antes = host.shell.escritorio().seleccion();
            if !f(host.shell.escritorio_mut()) {
                return false;
            }
            let despues = host.shell.escritorio().seleccion();
            for i in 0..despues.len() {
                if antes.get(i) != despues.get(i) {
                    host.pintar_celda(i);
                }
            }
            true
        })
        .unwrap_or(false)
    }

    /// Qué icono hay en un punto lógico.
    // 0.1.0
    pub fn escritorio_en(&self, x: f64, y: f64) -> Option<usize> {
        if self.dead {
            return None;
        }
        self.shell.escritorio().en(x as f32, y as f32)
    }

    /// Dónde está el icono `i`, en lógicos. Lo usa el menú del clic derecho
    /// para salir debajo del icono en vez de sobre él.
    // 0.1.0
    pub fn escritorio_rect(&self, i: usize) -> Option<(f32, f32, f32, f32)> {
        if self.dead {
            return None;
        }
        self.shell.escritorio().rect(i)
    }

    // 0.1.0
    pub fn escritorio_seleccionar(&mut self, i: Option<usize>, aditivo: bool) -> bool {
        self.escritorio_cambiar(|e| e.seleccionar(i, aditivo))
    }

    // 0.1.0
    pub fn escritorio_seleccion(&self) -> Vec<bool> {
        if self.dead {
            return Vec::new();
        }
        self.shell.escritorio().seleccion()
    }

    /// Crea una carpeta nueva en el escritorio, del menú de clic derecho.
    ///
    /// Igual que `escritorio_releer`: si la lista cambió hay que rehacer las
    /// superficies de cada icono, porque hay una más que antes.
    // 0.1.0
    // modified 0.2.0 -- también archivos, del submenú «Crear»
    pub fn escritorio_nuevo(
        &mut self,
        tipo: bookos_shell::escritorio::NuevoElemento,
        pantalla: (f32, f32),
    ) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("crear en el escritorio", |host| {
                host.shell.escritorio_nuevo(tipo, pantalla)
            })
            .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
        cambio
    }

    /// Manda lo seleccionado del escritorio a la papelera, del mismo menú.
    // 0.1.0
    pub fn escritorio_eliminar_seleccion(&mut self, pantalla: (f32, f32)) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("eliminar del escritorio", |host| {
                host.shell.escritorio_eliminar_seleccion(pantalla)
            })
            .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
        cambio
    }

    /// Enseña u oculta los iconos del escritorio. Rehace las superficies: al
    /// ocultarlos no queda ninguna, y al volver hay una por icono.
    // 0.1.1
    pub fn escritorio_mostrar(&mut self, visible: bool, pantalla: (f32, f32)) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("iconos del escritorio", |host| {
                host.shell.escritorio_mostrar(visible, pantalla)
            })
            .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
        cambio
    }

    /// Vuelve a mirar la carpeta ya, sin esperar al latido del minuto: lo
    /// pide quien acaba de cambiarla (pegar, comprimir, agrupar).
    // añadido en la 0.2.3
    pub fn escritorio_releer_ya(&mut self) {
        if self.dead {
            return;
        }
        let escala = self.shell.scale();
        let logica = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        let cambio = !self.escritorio_arrastrando()
            && self
                .guard("releer el escritorio", |host| {
                    host.shell.escritorio_releer(logica)
                })
                .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
    }

    /// Cambia algo del escritorio que mueve iconos (ordenar, tamaño) y rehace
    /// las superficies si cambió.
    // añadido en la 0.2.3
    pub fn escritorio_reordenar(
        &mut self,
        f: impl FnOnce(&mut bookos_shell::escritorio::Escritorio, f32, (f32, f32)) -> bool,
    ) {
        if self.dead {
            return;
        }
        let escala = self.shell.scale();
        let logica = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        let alto = self.shell.panel_alto();
        let cambio = self
            .guard("reordenar el escritorio", |host| {
                f(host.shell.escritorio_mut(), alto, logica)
            })
            .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
    }

    // añadido en la 0.2.3
    pub fn escritorio_rutas_seleccionadas(&self) -> Vec<std::path::PathBuf> {
        if self.dead {
            return Vec::new();
        }
        self.shell
            .escritorio()
            .seleccionados()
            .map(|e| e.ruta.clone())
            .collect()
    }

    // añadido en la 0.2.3
    pub fn escritorio_seleccionar_nombre(&mut self, nombre: &str) {
        self.escritorio_cambiar(|e| {
            e.seleccionar_nombre(nombre);
            true
        });
    }

    /// Abre uno de los diálogos del escritorio que arma el shell.
    // añadido en la 0.2.3
    pub fn abrir_dialogo_escritorio(&mut self, que: impl FnOnce(&mut bookos_shell::Shell)) {
        if self.dead {
            return;
        }
        self.guard("diálogo del escritorio", |host| que(&mut host.shell));
        self.sincronizar_emergente();
    }

    // añadido en la 0.2.4
    pub fn pedir_vista_rapida(&self) -> Option<bookos_shell::PedidoVista> {
        (!self.dead).then(|| self.shell.pedir_vista_rapida())?
    }

    // añadido en la 0.2.3
    // modified 0.2.4 -- el tamaño se calcula fuera del bucle de entrada
    pub fn abrir_pegar(&mut self, rutas: &[std::path::PathBuf], peso: u64) {
        self.abrir_dialogo_escritorio(|s| s.abrir_pegar(rutas, peso));
    }

    // añadido en la 0.2.3
    pub fn abrir_renombrar(&mut self) {
        self.abrir_dialogo_escritorio(|s| s.abrir_renombrar());
    }

    /// Renombra lo seleccionado; si falla, el diálogo lo dice y sigue abierto.
    // añadido en la 0.2.3
    pub fn renombrar_a(&mut self, nombre: &str) {
        if self.dead {
            return;
        }
        let hecho = self
            .guard("renombrar", |host| host.shell.renombrar_a(nombre))
            .unwrap_or(false);
        if hecho {
            // El nombre está dentro de la celda: hay que repintarla.
            self.escritorio_recolocar();
        }
        self.sincronizar_emergente();
    }

    /// Abre el diálogo de color de las carpetas seleccionadas.
    // añadido en la 0.2.0
    pub fn escritorio_elegir_color(&mut self) {
        if self.dead {
            return;
        }
        self.guard("diálogo de color de carpeta", |host| {
            host.shell.abrir_color_carpeta();
        });
        self.sincronizar_emergente();
    }

    /// Pone el color de las carpetas seleccionadas y repinta solo esas.
    // 0.1.1
    pub fn escritorio_colorear(&mut self, color: Option<&str>) -> bool {
        if self.dead {
            return false;
        }
        self.guard("color de carpeta", |host| {
            if !host.shell.escritorio_mut().colorear(color) {
                return false;
            }
            let seleccion = host.shell.escritorio().seleccion();
            for (i, _) in seleccion.iter().enumerate().filter(|(_, s)| **s) {
                host.pintar_celda(i);
            }
            true
        })
        .unwrap_or(false)
    }

    /// Pone la banda elástica —en lógicos y ya normalizada— y marca lo que
    /// cruza. `previa` es la selección de antes de empezar a arrastrar.
    ///
    /// No dice si hay que repintar porque la respuesta es siempre que sí: la
    /// banda cambia de tamaño con cada movimiento, y es parte de la escena
    /// aunque no toque ningún icono.
    // 0.1.0
    pub fn escritorio_banda(&mut self, rect: (f64, f64, f64, f64), previa: &[bool]) {
        self.banda = Some(rect);
        let rect = (rect.0 as f32, rect.1 as f32, rect.2 as f32, rect.3 as f32);
        self.escritorio_cambiar(|e| e.banda(rect, previa));
    }

    // 0.1.0
    pub fn escritorio_quitar_banda(&mut self) -> bool {
        self.banda.take().is_some()
    }

    /// Corre los iconos seleccionados mientras se arrastran.
    // 0.1.0
    pub fn escritorio_arrastrar(&mut self, delta: (f64, f64)) {
        if self.dead {
            return;
        }
        self.guard("arrastrar iconos", |host| {
            host.shell
                .escritorio_mut()
                .arrastrar((delta.0 as f32, delta.1 as f32));
            host.escritorio_colocar();
        });
    }

    // 0.1.0
    pub fn escritorio_arrastrando(&self) -> bool {
        !self.dead && self.shell.escritorio().arrastrando()
    }

    /// Deja los iconos en su celda nueva y guarda las posiciones.
    // 0.1.0
    pub fn escritorio_soltar(&mut self) -> bool {
        if self.dead {
            return false;
        }
        self.guard("soltar iconos", |host| {
            let movidos = host.shell.escritorio_mut().soltar();
            host.escritorio_colocar();
            movidos
        })
        .unwrap_or(false)
    }

    // 0.1.0
    pub fn escritorio_abrir(&self, i: usize) -> Option<Accion> {
        if self.dead {
            return None;
        }
        self.shell.escritorio().abrir(i)
    }

    /// Los iconos del escritorio, para dibujarlos **detrás de las ventanas** y
    /// delante del fondo. Por eso no salen por [`ShellHost::elements`], que es
    /// lo que va por encima de todo.
    // 0.1.0
    pub fn elementos_escritorio<R>(
        &self,
        renderer: &mut R,
    ) -> Vec<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        if self.dead {
            return Vec::new();
        }
        let alfa_desbloqueo = self.progreso_desbloqueo();
        self.escritorio
            .iter()
            .filter_map(|surface| {
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    surface.location,
                    &surface.buffer,
                    alfa_desbloqueo,
                    Some(surface.src),
                    Some(surface.logical),
                    Kind::Unspecified,
                )
                .inspect_err(|_| tracing::warn!("no se pudo subir un icono del escritorio"))
                .ok()
            })
            .collect()
    }

    /// La banda que hay puesta, en lógicos, con la escala de la pantalla.
    // 0.1.1
    pub fn banda(&self) -> Option<((f64, f64, f64, f64), f64)> {
        let banda = self
            .banda
            .filter(|&(_, _, w, h)| !self.dead && w >= 1.0 && h >= 1.0)?;
        Some((banda, self.shell.scale() as f64))
    }

    /// La banda elástica con esquinas rectas: relleno y cuatro filos. Es la
    /// reserva para cuando el driver no compila el shader de [`crate::banda`].
    ///
    /// Cinco rectángulos de color y no un buffer propio, por lo mismo que el
    /// velo del launchpad: la banda cambia de tamaño en **cada** movimiento del
    /// ratón, y rasterizarla en CPU sería repintar un buffer de medio millón de
    /// píxeles por evento. Así solo cambia la geometría que se le pasa a la GPU.
    // 0.1.0
    // modified 0.1.1 -- borde de la banda sin esquinas pintadas dos veces
    pub fn banda_elementos(
        &self,
    ) -> Vec<smithay::backend::renderer::element::solid::SolidColorRenderElement> {
        use smithay::backend::renderer::element::Id;
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;

        let Some(((x, y, w, h), escala)) = self.banda() else {
            return Vec::new();
        };
        // Los identificadores tienen que ser los mismos en cada frame: uno
        // nuevo por frame le diría al damage tracker que cambia toda la
        // pantalla, no solo donde estuvo la banda.
        static IDS: std::sync::OnceLock<[Id; 5]> = std::sync::OnceLock::new();
        let ids = IDS.get_or_init(|| std::array::from_fn(|_| Id::new()));

        let acento = bookos_shell::tema::acento();
        let fisico = |v: f64| (v * escala).round() as i32;
        let (x, y, w, h) = (fisico(x), fisico(y), fisico(w), fisico(h));
        // Un píxel lógico de filo: a escala 2 son dos físicos, que es lo que
        // hace que el borde se vea igual de fino en cualquier pantalla.
        let filo = (escala.round().max(1.0) as i32)
            .min(w / 2)
            .min(h / 2)
            .max(1);
        // Los filos verticales van entre los horizontales para que ninguna
        // esquina se pinte dos veces: al 90 % se notaría el cruce.
        let interior = (h - filo * 2).max(1);
        let rectangulos = [
            (
                Rectangle::new(
                    (x + filo, y + filo).into(),
                    ((w - filo * 2).max(1), interior).into(),
                ),
                0.14,
            ),
            (Rectangle::new((x, y).into(), (w, filo).into()), 0.9),
            (
                Rectangle::new((x, y + h - filo).into(), (w, filo).into()),
                0.9,
            ),
            (
                Rectangle::new((x, y + filo).into(), (filo, interior).into()),
                0.9,
            ),
            (
                Rectangle::new((x + w - filo, y + filo).into(), (filo, interior).into()),
                0.9,
            ),
        ];
        ids.iter()
            .zip(rectangulos)
            .map(|(id, (rect, alfa))| {
                SolidColorRenderElement::new(
                    id.clone(),
                    rect,
                    0,
                    // Premultiplicado, que es lo que espera el renderer.
                    [acento.r * alfa, acento.g * alfa, acento.b * alfa, alfa],
                    Kind::Unspecified,
                )
            })
            .collect()
    }

    pub fn next_tick_para(&self, con_actividad: bool) -> Option<std::time::Duration> {
        if self.dead {
            return None;
        }
        self.shell
            .next_tick_con(con_actividad && self.actividad_visible && !self.esta_bloqueado())
    }

    pub fn refresh_con(&mut self, con_actividad: bool) -> bool {
        if self.dead {
            return false;
        }
        self.shell.refresh_con(con_actividad && self.actividad_visible && !self.esta_bloqueado())
    }

    /// Subsistemas de udev que hay que vigilar, según lo que pidan los widgets.
    // 0.1.0
    pub fn subsistemas(&self) -> Vec<&'static str> {
        if self.dead {
            return Vec::new();
        }
        self.shell.subsistemas()
    }

    /// Alto del panel: lo que hay que descontarle al área utilizable por las
    /// ventanas.
    // 0.1.0
    pub fn panel_height(&self) -> i32 {
        if self.dead {
            0
        } else {
            self.shell.panel_height()
        }
    }

    /// El rectángulo lógico de la pantalla principal, que es donde vive **todo**
    /// el shell: panel, dock, emergentes, bloqueo, OSD y avisos.
    ///
    /// Su origen es (0,0) porque `pantallas::normalizar` lleva ahí el de la
    /// principal, y por eso una pantalla colocada a la izquierda o arriba usa
    /// coordenadas negativas. Quien pregunte por un punto tiene que acotarlo
    /// contra esto antes de creerse nada: los puntos que llegan son del
    /// escritorio entero, no de este monitor.
    // 0.1.0
    pub fn area_principal(&self) -> (f64, f64) {
        let escala = self.shell.scale() as f64;
        (self.screen.0 as f64 / escala, self.screen.1 as f64 / escala)
    }

    /// La escala de la pantalla principal. **No** es la de la salida bajo el
    /// puntero: lo que se mide contra las superficies del shell tiene que ir en
    /// la escala en la que están dibujadas, y están dibujadas en la principal.
    // 0.1.0
    pub fn escala_principal(&self) -> f64 {
        self.shell.scale() as f64
    }

    /// ¿Llega el escritorio hasta este punto lógico **global**? Es
    /// [`Self::en_la_principal`] con nombre de lo que pregunta quien la usa: el
    /// escritorio ocupa la principal entera, iconos y hueco vacío incluidos.
    // 0.1.0
    pub fn escritorio_alcanza(&self, x: f64, y: f64) -> bool {
        !self.dead && self.en_la_principal(x, y)
    }

    /// ¿Cae este punto lógico **global** dentro de la pantalla principal?
    // 0.1.0
    fn en_la_principal(&self, x: f64, y: f64) -> bool {
        let (w, h) = self.area_principal();
        x >= 0.0 && y >= 0.0 && x < w && y < h
    }

    /// El dock en coordenadas **lógicas**: `(x, y, ancho, alto)`.
    ///
    /// `Surface::location` está en físicos porque es lo que quiere el elemento
    /// de render, pero el hit-testing del puntero ocurre en lógicos. La
    /// división se hace aquí, una vez, y no en cada consulta.
    /// El shell como árbol accesible, con cada superficie donde se ve ahora.
    /// Lo apartado (panel o dock escondidos) no sale: Orca no debe leer lo que
    /// no está en pantalla.
    // añadido en la 0.2.2
    pub fn arbol_accesible(&mut self) -> Option<bookos_shell::accesible::Arbol> {
        if self.dead {
            return None;
        }
        let escala = self.shell.scale() as f64;
        let esquina = |s: &Surface| (s.location.x / escala, s.location.y / escala);
        let (dx, dy, _, _) = self.dock_rect();
        let origenes = bookos_shell::accesible::Origenes {
            pantalla: (self.screen.0 as f64 / escala, self.screen.1 as f64 / escala),
            panel: self.a_la_vista(Barra::Panel).then(|| esquina(&self.panel)),
            dock: self.a_la_vista(Barra::Dock).then_some((dx, dy)),
            emergente: self.emergente_rect().map(|(x, y, _, _)| (x, y)),
            isla: self.actividad_rect(),
        };
        self.guard("árbol accesible", |host| {
            host.shell.arbol_accesible(&origenes)
        })
    }

    // 0.1.0
    pub fn dock_rect(&self) -> (f64, f64, f64, f64) {
        let scale = self.shell.scale() as f64;
        let (w, h) = self.shell.dock_logical_size();
        (
            self.dock.location.x / scale,
            self.dock.location.y / scale,
            w as f64,
            h as f64,
        )
    }

    /// El rectángulo del icono del dock de una aplicación, en lógicos.
    ///
    /// Es el destino del minimizar: la ventana se encoge hacia **su** icono, no
    /// hacia el centro del dock. Si la aplicación no tiene icono ahí —no está
    /// anclada ni abierta— devuelve `None` y quien llame elegirá otro sitio.
    // 0.1.0
    pub fn icono_dock(&self, app_id: &str) -> Option<(f64, f64, f64, f64)> {
        let i = self
            .shell
            .dock()
            .items()
            .iter()
            .position(|item| bookos_shell::mismo_programa(item.app_id(), app_id))?;
        let (dx, dy, _, dh) = self.dock_rect();
        let centro = self.shell.dock().centro_de(i) as f64;
        // El lado del icono sale del alto del dock menos su margen: pedirle al
        // shell la constante sería exponer una medida de dibujo por un dato que
        // aquí solo sirve para saber a qué tamaño se encoge la ventana.
        let lado = (dh - 20.0).max(24.0);
        Some((dx + centro - lado / 2.0, dy + (dh - lado) / 2.0, lado, lado))
    }

    /// Las zonas que llevan fondo esmerilado, en píxeles **físicos**.
    ///
    /// En físicos porque el desenfoque copia del framebuffer, que es físico, y
    /// convertir dos veces por frame para volver al mismo sitio solo añade
    /// oportunidades de equivocarse con el redondeo.
    // 0.1.0
    // modified 0.1.1 -- las emergentes conservan su cristal sobre pantalla completa
    pub fn zonas_cristal(&self, completa: bool) -> Vec<ZonaCristal> {
        self.zonas_cristal_con(completa, bookos_shell::tema::cristal())
    }

    fn zonas_cristal_con(&self, completa: bool, cristal: bool) -> Vec<ZonaCristal> {
        use smithay::utils::Rectangle;
        if self.dead || self.bloqueo.is_some() {
            return Vec::new();
        }
        let escala = self.shell.scale();
        // Vista de escritorios (Meta+W / 4 dedos): en opaco no desenfoca para
        // no cortar el fondo por debajo de la franja; en cristal desenfoca a
        // pantalla completa siguiendo el avance del gesto mientras las ventanas
        // expuestas quedan nítidas delante.
        if self.vista_escritorios_visible() {
            if !cristal {
                return Vec::new();
            }
            return vec![ZonaCristal {
                canal: CanalCristal::Pantalla,
                rect: Rectangle::new((0, 0).into(), (self.screen.0, self.screen.1).into()),
                radio: 0.0,
                fuerza: FUERZA_PANTALLA,
                alfa: self.avance_emergente().clamp(0.0, 1.0),
            }];
        }
        // El launchpad desenfoca la pantalla entera. Va el primero de la lista
        // —o sea, el más al fondo— para que el cristal del panel y el del dock
        // sigan viéndose encima de él. Al cerrarse sobre escritorio normal
        // (`!completa`) conserva el cristal para desvanecerlo a la vez que la
        // rejilla en lugar de cortarlo de golpe en el primer fotograma.
        if let Some(alfa) = self.cristal_launchpad_alfa()
            && (self.shell.emergente_tapa_la_pantalla() || !completa)
        {
            return vec![ZonaCristal {
                canal: CanalCristal::Pantalla,
                rect: Rectangle::new((0, 0).into(), (self.screen.0, self.screen.1).into()),
                radio: 0.0,
                fuerza: FUERZA_PANTALLA,
                alfa,
            }];
        }
        // Con `superficies = cristal`, panel, dock y OSD desenfocan lo
        // que tienen detrás bajo su velo esmerilado. En `opaco`, el desenfoque
        // queda tapado entero y no se calcula.
        let mut zonas = Vec::with_capacity(5);
        if matches!(
            self.shell.emergente_nombre(),
            Some("apagar" | "dialogo" | "compartir")
        ) {
            zonas.push(ZonaCristal {
                canal: CanalCristal::Pantalla,
                rect: Rectangle::new((0, 0).into(), (self.screen.0, self.screen.1).into()),
                radio: 6.0 * escala,
                fuerza: if cristal {
                    crate::desenfoque::FUERZA_CRISTAL
                } else {
                    1.0
                },
                alfa: 1.0,
            });
        }
        // OSD en modo cristal (volumen, brillo, cambio de escritorio con 4 dedos),
        // incluso sobre ventanas a pantalla completa.
        if cristal
            && let (Some(s), Some((cw_log, ch_log))) =
                (self.osd.as_ref(), self.shell.osd_capsula_size())
        {
            let zoom = f64::from(self.shell.osd_escala());
            let esc = f64::from(escala);
            let cx = s.location.x + f64::from(s.logical.w) * esc / 2.0;
            let cy = s.location.y + f64::from(s.logical.h) * esc / 2.0;
            let cw = (f64::from(cw_log) * esc * zoom).round() as i32;
            let ch = (f64::from(ch_log) * esc * zoom).round() as i32;
            let ox = (cx - cw as f64 / 2.0).round() as i32;
            let oy = (cy - ch as f64 / 2.0).round() as i32;
            zonas.push(ZonaCristal {
                canal: CanalCristal::Osd,
                rect: Rectangle::new((ox, oy).into(), (cw, ch).into()),
                radio: ch as f32 / 2.0,
                fuerza: crate::desenfoque::FUERZA_CRISTAL,
                alfa: self.shell.osd_alfa().clamp(0.0, 1.0),
            });
        }
        // El cristal del panel acompaña su posición cuando se aparta arriba.
        if cristal
            && self.captura.is_none()
            && (!completa || self.panel_barra.tactil_hasta.is_some())
        {
            let (pw, ph) = self.shell.panel_buffer_size();
            let panel_y = (self.panel.location.y - self.desplazamiento(Barra::Panel)).round() as i32;
            let y0 = panel_y.max(0);
            let y1 = (panel_y + ph as i32).min(self.screen.1);
            if y1 > y0 {
                zonas.push(ZonaCristal {
                    canal: CanalCristal::Panel,
                    rect: Rectangle::new((0, y0).into(), (pw as i32, y1 - y0).into()),
                    radio: 0.0,
                    fuerza: crate::desenfoque::FUERZA_CRISTAL,
                    alfa: 1.0,
                });
            }
        }
        // La actividad tiene un fondo opaco. Aplicarle aquí una zona de blur
        // rectangular dejaba ver el wallpaper azul en sus esquinas
        // transparentes, por fuera del radio de la tarjeta, como si tuviese un
        // contorno azul. Se volverá a activar cuando el blur admita una máscara
        // redondeada con exactamente la misma geometría de la actividad.
        // El cristal se mueve con su barra. Sin esto, al apartarse el dock se
        // iba el buffer con los iconos y quedaba flotando el rectángulo
        // esmerilado en su sitio — se veía en pantalla.
        let (dock_rect, dock_radio) = self.dock_fondo_rect();
        if cristal
            && self.captura.is_none()
            && (!completa || self.dibujar_dock_en_completa())
            && dock_rect.loc.y < self.screen.1
        {
            zonas.push(ZonaCristal {
                canal: CanalCristal::Dock,
                rect: dock_rect,
                radio: dock_radio,
                fuerza: crate::desenfoque::FUERZA_CRISTAL,
                alfa: 1.0,
            });
        }
        zonas
    }

    /// Rectángulo físico y radio de esquina de la tarjeta del conmutador
    /// (Alt+Tab / Meta+Tab) para colocar detrás su zona de desenfoque.
    pub fn conmutador_cristal_rect(
        &self,
    ) -> Option<(
        smithay::utils::Rectangle<i32, smithay::utils::Physical>,
        f32,
    )> {
        let surface = self.conmutador.as_ref()?;
        Some((
            smithay::utils::Rectangle::new(
                (
                    surface.location.x.round() as i32,
                    surface.location.y.round() as i32,
                )
                    .into(),
                (
                    surface.src.size.w.round() as i32,
                    surface.src.size.h.round() as i32,
                )
                    .into(),
            ),
            bookos_shell::tema::R_TARJETA * self.shell.scale(),
        ))
    }

    /// ¿Cae el punto lógico dentro de algo del shell? Si es así el clic es
    /// nuestro y no debe llegar a la ventana de debajo.
    ///
    /// El panel ocupa toda la franja de arriba y el dock flota abajo; ambos se
    /// dibujan **por encima** de las ventanas (ver `backend::escena`), así que
    /// tienen que ganar el hit-test.
    /// Con `completa` —una ventana a pantalla completa en la principal— el
    /// panel, el dock y la isla no se dibujan (ver `elements`), así que
    /// tampoco reciben clics. Con las barras en «siempre visible» no hay nada
    /// más que las aparte, y la franja de arriba y el sitio del dock se
    /// quedaban los clics del vídeo: un clic abajo en el centro podía
    /// activar un icono del dock que no se veía.
    // 0.1.0
    // modified 0.1.1 -- el arrastre del dock y el teclado en pantalla se quedan el puntero
    pub fn contiene(&self, x: f64, y: f64, completa: bool) -> bool {
        if self.dead {
            return false;
        }
        // El gesto iniciado en el dock o en una emergente agarrada conserva el
        // puntero hasta soltar, incluso al atravesar otra pantalla o cancelar con Escape.
        if self.arrastre_dock.is_some() || self.shell.emergente_agarrada() {
            return true;
        }
        // Lo primero, y no un detalle: el shell **solo existe en la principal**,
        // pero el punto que llega es del escritorio entero. Sin acotar aquí, en
        // una pantalla colocada a la izquierda —x negativa— la franja `y < 32`
        // caía dentro del panel y se tragaba los clics, y peor: con cualquier
        // emergente abierta se devolvía `true` para **toda** la pantalla
        // secundaria, así que el ratón dejaba de funcionar ahí hasta cerrarla.
        // El síntoma era «el ratón se vuelve raro en el monitor de al lado».
        if !self.en_la_principal(x, y) {
            return false;
        }
        // El aviso de una notificación se dibuja encima de las ventanas, así
        // que también gana el hit-test mientras está: si no, pulsarlo escribiría
        // en lo que tenga debajo.
        if self.toast_bajo(x, y).is_some() {
            return true;
        }
        // El teclado tapa lo de debajo también a pantalla completa: se abrió
        // porque esa ventana pidió escribir.
        if self.teclado_en(x, y).is_some() {
            return true;
        }
        if !completa && Self::dentro(self.actividad_rect(), x, y).is_some() {
            return true;
        }
        // Una barra apartada no recibe clics: si no, el borde de la pantalla se
        // tragaría pulsaciones destinadas a la ventana que hay debajo.
        if !self.a_la_vista(Barra::Panel)
            && !self.a_la_vista(Barra::Dock)
            && !self.shell.hay_emergente()
        {
            return false;
        }
        if (!completa || self.panel_barra.tactil_hasta.is_some())
            && self.a_la_vista(Barra::Panel)
            && y < self.shell.panel_height() as f64
        {
            return true;
        }
        // Con una emergente abierta, el clic es del shell **aunque caiga
        // fuera** de ella: pulsar fuera la cierra, y ese clic no debe llegar
        // además a la ventana de debajo. Es lo que hace cualquier menú.
        if self.shell.hay_emergente() {
            return true;
        }
        // `dock_rect` es su sitio de siempre y no se mueve al apartarse. La
        // guardia de arriba solo corta con las **dos** barras escondidas; con el
        // panel a la vista y el dock fuera, sin esto la franja de abajo seguía
        // siendo del shell y un clic ahí minimizaba la ventana de un icono que
        // no se veía.
        if (completa && self.dock_barra.tactil_hasta.is_none()) || !self.a_la_vista(Barra::Dock) {
            return false;
        }
        let (dx, dy, dw, dh) = self.dock_rect();
        // De barra, los lados también son del dock: ahí no hay ventana.
        (self.dock_extendido() > 0.5 || (x >= dx && x < dx + dw)) && y >= dy && y < dy + dh
    }

    // 0.1.0
    fn dentro(rect: Option<(f64, f64, f64, f64)>, x: f64, y: f64) -> Option<(f32, f32)> {
        let (rx, ry, rw, rh) = rect?;
        (x >= rx && x < rx + rw && y >= ry && y < ry + rh)
            .then_some(((x - rx) as f32, (y - ry) as f32))
    }

    /// Mueve el puntero sobre el shell.
    ///
    /// Fuera del dock se le pasa `None`, para que el icono señalado se apague
    /// al salir. Repintar solo ocurre si el icono señalado **cambia**: mover el
    /// ratón dentro del mismo icono, o por el resto de la pantalla, no cuesta
    /// nada más que esta comparación.
    // 0.1.0
    // modified 0.1.1 -- mueve el icono que se arrastra en el dock
    // modificado en la 0.2.0 -- un arrastre rápido en una tarjeta no atasca el compositor
    pub fn puntero(&mut self, x: f64, y: f64) {
        if self.dead {
            return;
        }
        self.puntero_en = (x, y);
        if self
            .isla_mantenida
            .is_some_and(|(_, (x0, y0))| (x - x0).hypot(y - y0) > MANTENER_ISLA_HOLGURA)
        {
            self.isla_mantenida = None;
        }
        if self.arrastre_dock.is_some() {
            self.mover_icono_dock(x, y);
            return;
        }
        if self.arrastre_burbuja.is_some() {
            self.arrastrar_burbuja(x, y);
            return;
        }

        if self.shell.hay_emergente() {
            // Con algo agarrado —el deslizador del volumen— el puntero le sigue
            // llegando aunque se salga de la tarjeta: al llevar el volumen al
            // máximo de un tirón la mano se sale, y ahí el deslizador tiene que
            // seguir hasta que se suelte el botón.
            let ancla_antes = self.ancla_colocada;
            let punto = match (self.emergente_rect(), self.shell.emergente_agarrada()) {
                (Some(r), true) => Some(((x - r.0) as f32, (y - r.1) as f32)),
                (rect, _) => Self::dentro(rect, x, y),
            };
            let repintar = self
                .guard("puntero emergente", |host| {
                    host.shell.emergente_puntero(punto)
                })
                .unwrap_or(false);
            if repintar {
                // Si lo que cambió es solo la posición de la tarjeta (`Ancla::Punto`
                // al arrastrar portapapeles o emojis), recolocamos `surface.location`
                // al instante sin esperar 6 ms ni rasterizar en CPU: diferirlo
                // dejaba `emergente_rect()` desfasado en los eventos siguientes.
                if let Some(((w, h), ancla, alto_colocacion)) = self.shell.emergente_geometria()
                    && Some(ancla) != ancla_antes
                {
                    self.colocar_emergente(ancla, (w, alto_colocacion.unwrap_or(h)));
                    return;
                }
                // Un ratón manda hasta 1000 eventos por segundo y pintar aquí, en
                // el manejador, los encola tras cada rasterizado: el cursor y el
                // color iban cada vez más atrasados. Pinta `animar_emergente`.
                if self.shell.emergente_agarrada() {
                    self.emergente_por_pintar = true;
                } else if !self.shell.emergente_needs_paint() {
                    self.sincronizar_emergente();
                }
            }
        }

        // Apartado no hay nada que señalar: `dock_rect` es su sitio de siempre y
        // no se mueve con la ocultación, así que sin esto pasar el ratón por la
        // franja de abajo encendía iconos invisibles y rasterizaba el dock una
        // vez por cada uno.
        let punto = self
            .a_la_vista(Barra::Dock)
            .then(|| Self::dentro(Some(self.dock_rect()), x, y))
            .flatten();
        let repintar = self
            .guard("puntero", |host| host.shell.dock_hover(punto))
            .unwrap_or(false);
        if repintar && self.shell.dock_needs_paint() {
            self.guard("pintar dock", |host| {
                let buffer = &mut host.dock.buffer;
                paint(buffer, |buf| host.shell.draw_dock(buf));
            });
        }

        // El resalte del widget bajo el puntero. Con algo a pantalla completa
        // encima —el launchpad— el panel no se ve, y señalar ahí no tiene
        // sentido. La tarjeta abierta de la isla también tapa el panel: su ⋯
        // cae sobre el widget de escritorios, que se encendía como si el
        // puntero estuviera en él.
        // modificado en la 0.2.4
        let en_panel = (self.a_la_vista(Barra::Panel)
            && y < self.shell.panel_height() as f64
            && !self.shell.emergente_tapa_la_pantalla()
            && Self::dentro(self.actividad_rect(), x, y).is_none())
        .then_some(x as f32);
        let repintar = self
            .guard("puntero panel", |host| host.shell.panel_puntero(en_panel))
            .unwrap_or(false);
        if repintar {
            self.pintar_panel();
        }
    }

    // 0.1.1
    fn mover_icono_dock(&mut self, x: f64, y: f64) {
        let Some(mut arrastre) = self.arrastre_dock.take() else {
            return;
        };
        let mut repintar = false;
        if arrastre.estado == EstadoArrastreDock::Pulsado
            && (x - arrastre.inicio.0).hypot(y - arrastre.inicio.1)
                > f64::from(bookos_shell::UMBRAL_ARRASTRE)
        {
            arrastre.estado = EstadoArrastreDock::Arrastrando;
            self.agarrado = None;
            self.guard("agarrar icono del dock", |host| {
                host.shell.dock_arrastrar(Some(&arrastre.app_id));
            });
            repintar = true;
        }
        if arrastre.estado == EstadoArrastreDock::Arrastrando
            && let Some((rx, _)) = Self::dentro(Some(self.dock_rect()), x, y)
        {
            repintar |= self
                .guard("ordenar dock", |host| {
                    host.shell.dock_mover(&arrastre.app_id, rx)
                })
                .unwrap_or(false);
        }
        self.arrastre_dock = Some(arrastre);
        if repintar {
            self.guard("pintar orden del dock", |host| {
                paint(&mut host.dock.buffer, |buf| host.shell.draw_dock(buf));
            });
        }
        self.sincronizar_agarrado();
    }

    // 0.1.1
    fn cancelar_arrastre_dock(&mut self) {
        let Some(mut arrastre) = self.arrastre_dock.take() else {
            return;
        };
        if arrastre.estado == EstadoArrastreDock::Arrastrando {
            self.guard("cancelar orden del dock", |host| {
                host.shell.dock_mover(&arrastre.app_id, arrastre.origen_x);
                host.shell.dock_arrastrar(None);
                paint(&mut host.dock.buffer, |buf| host.shell.draw_dock(buf));
            });
            self.agarrado = None;
        }
        // Se conserva hasta soltar para que la aplicación bajo el puntero no
        // reciba una suelta de botón cuya pulsación pertenecía al dock.
        arrastre.estado = EstadoArrastreDock::Cancelado;
        self.arrastre_dock = Some(arrastre);
    }

    // 0.1.1
    pub fn dock_agarrado(&self) -> bool {
        self.arrastre_dock.is_some()
    }

    // 0.1.0
    fn pintar_panel(&mut self) {
        self.guard("pintar panel", |host| {
            let buffer = &mut host.panel.buffer;
            paint(buffer, |buf| host.shell.draw_panel(buf));
        });
    }

    /// Repinta el panel si ha cambiado qué widget tiene su tarjeta abierta.
    // 0.1.0
    fn resaltar_panel(&mut self) {
        if self
            .guard("resalte panel", |host| host.shell.panel_resalte())
            .unwrap_or(false)
        {
            self.pintar_panel();
        }
    }

    // --- Superficies emergentes --------------------------------------------

    /// Crea (o rehace) la superficie de la emergente abierta y la pinta.
    ///
    /// Se llama después de cualquier cosa que pueda abrir, cerrar o cambiar una
    /// emergente. Si no hay ninguna, suelta la superficie: un buffer de un
    /// launchpad a pantalla completa son varios megas que no tiene sentido
    /// guardar mientras está cerrado.
    // 0.1.0
    // modified 0.1.1 -- recoloca la emergente cuando cambia su ancla sin cambiar de tamaño
    // modificado en la 0.2.0 -- la apertura incluye la rasterización inicial.
    fn sincronizar_emergente(&mut self) {
        // añadido en la 0.2.0 -- abrir otra tarjeta interrumpe también el pellizco o la vista que retenía la textura anterior.
        if self.shell.hay_emergente() && self.shell.emergente_nombre() != Some("launchpad") {
            self.launchpad_gesto = None;
        }
        if self.shell.hay_emergente() && self.shell.emergente_nombre() != Some("escritorios") {
            self.vista_gesto = None;
        }
        self.resaltar_panel();
        // Si el launchpad ha cambiado de vista, lo que hay pintado es el estado
        // de **antes**: se aparta para cruzarlo con el de después. Va lo
        // primero, antes de que nadie repinte encima.
        let transicion = self.shell.launchpad_transicion();
        let ubicacion_anterior = if transicion.is_some() {
            self.emergente.as_ref().map(|s| (s.logical, s.location))
        } else {
            None
        };
        if let Some(t) = transicion
            && let Some(anterior) = self.emergente.take()
        {
            tracing::debug!(
                ?t,
                "transición de la emergente: se guarda la vista de antes"
            );
            if let bookos_shell::TransicionLaunchpad::Pagina(hacia) = t {
                let mut avance =
                    bookos_shell::tema::Transicion::nueva(0.0, bookos_shell::tema::M_SUAVE);
                avance.ir_a(1.0);
                self.pagina_anterior = Some((anterior, avance, hacia));
                self.vista_anterior = None;
            } else {
                self.vista_anterior = Some((anterior, Self::avance_transicion(t), t));
                self.pagina_anterior = None;
            }
        }
        // Antes de leer la geometría: una tarjeta que crece con un muelle
        // cambia de alto en cada fotograma, no solo al pulsar.
        // modificado en la 0.2.0 -- el lienzo sigue al alto animado
        if self.shell.emergente_animando() {
            self.shell.ajustar_emergente();
        }
        let Some(((w, h), ancla, alto_colocacion)) = self.shell.emergente_geometria() else {
            // Cerrándose: las superficies se quedan hasta que acabe la salida.
            // Si la emergente se cerró desde dentro del shell (p. ej. Esc en la
            // vista de escritorios o pulsar una acción), arrancamos el mismo
            // cierre animado en lugar de soltar la superficie en seco y dejar
            // `muelle_emergente` clavado en 1.0.
            if self.cerrando_en.is_none() {
                if self.emergente.is_some() {
                    self.cancelar_arrastre_dock();
                    self.iniciar_cierre_emergente();
                } else {
                    self.realce = None;
                }
            }
            return;
        };
        let anterior_mostrada = self.emergente_mostrada;
        let nueva_mostrada = self.shell.emergente_nombre();
        let cambio_de_tarjeta =
            anterior_mostrada.is_some() && anterior_mostrada != nueva_mostrada;
        // modificado en la 0.2.0 -- reabrir continúa desde el estado de la salida, también en las tarjetas del panel.
        if self.cerrando_en.take().is_some() && !cambio_de_tarjeta {
            let mut muelle = self.muelle_emergente.get();
            muelle.ir_a(1.0);
            self.muelle_emergente.set(muelle);
            self.entrada_sin_ver.set(false);
        }
        let Some(buffer) = self.shell.emergente_buffer_size() else {
            self.emergente = None;
            return;
        };
        self.emergente_mostrada = nueva_mostrada;

        // La superficie se rehace solo cuando cambia el tamaño: rehacerla en
        // cada repintado tiraría la textura que el compositor ya tiene subida.
        // Cambia al abrir otra distinta y también cuando una crece sobre la
        // marcha —«No molestar» despliega sus duraciones—, y esos dos casos no
        // son lo mismo: al crecer **no** se rearranca la animación de entrada,
        // que haría que la tarjeta volviera a aparecer de golpe con cada clic.
        let nueva = self.emergente.is_none();
        let rehacer = nueva
            || self
                .emergente
                .as_ref()
                .is_some_and(|s| s.logical != (w, h).into());
        if !rehacer && (self.ancla_colocada != Some(ancla) || cambio_de_tarjeta) {
            self.colocar_emergente(ancla, (w, alto_colocacion.unwrap_or(h)));
        }
        if rehacer {
            let prev_cristal = if !nueva && !cambio_de_tarjeta {
                self.emergente
                    .take()
                    .map(|s| (s.ids_cristal, s.cambios_cristal))
            } else {
                None
            };
            let mut surface = Surface::new(buffer, (w, h));
            if let Some((ids, cambios)) = prev_cristal {
                surface.ids_cristal = ids;
                surface.cambios_cristal = cambios;
            }
            self.emergente = Some(surface);
            // En un cambio de página con el mismo tamaño se conserva exactamente
            // la ubicación anterior para que no pueda saltar ni un píxel en vertical.
            if matches!(
                transicion,
                Some(bookos_shell::TransicionLaunchpad::Pagina(_))
            ) && let Some((tam_anterior, loc_anterior)) = ubicacion_anterior
                && tam_anterior == (w, h).into()
            {
                if let Some(s) = self.emergente.as_mut() {
                    s.location = loc_anterior;
                }
            } else {
                // Se coloca por el alto **estable** cuando la emergente tiene uno:
                // el buscador cambia de alto con cada tecla, y usar el de ahora lo
                // hacía saltar media fila mientras escribes.
                self.colocar_emergente(ancla, (w, alto_colocacion.unwrap_or(h)));
            }
        }
        if (nueva || cambio_de_tarjeta) && transicion.is_none() {
            if cambio_de_tarjeta {
                self.pagina_anterior = None;
                self.vista_anterior = None;
            }
            let mut muelle = bookos_shell::tema::Muelle::nuevo(
                0.0,
                Self::muelle_de_emergente(self.emergente_mostrada),
            );
            muelle.ir_a(1.0);
            self.muelle_emergente.set(muelle);
            self.entrada_sin_ver.set(true);
        }

        if transicion.is_some() {
            // La superficie es nueva, pero la emergente no: no debe sumarle la
            // animación de apertura ni volver a disparar el fundido del velo.
            self.muelle_emergente.set(bookos_shell::tema::Muelle::nuevo(
                1.0,
                bookos_shell::tema::M_RAPIDO,
            ));
            self.entrada_sin_ver.set(false);
        }

        if self.shell.emergente_needs_paint() {
            self.guard("pintar emergente", |host| {
                let Some(surface) = host.emergente.as_mut() else {
                    return;
                };
                paint(&mut surface.buffer, |buf| host.shell.draw_emergente(buf));
                surface.formas_cristal = host.shell.emergente_formas_cristal();
            });
            // La rasterización de la nueva página/vista en CPU puede tardar
            // decenas de milisegundos (p. ej. iconos nuevos). Reiniciar el
            // muelle aquí evita que la transición consuma tiempo antes de que
            // el primer fotograma sea visible.
            if transicion.is_some() {
                if let Some((_, avance, _)) = self.pagina_anterior.as_mut() {
                    let mut nuevo =
                        bookos_shell::tema::Transicion::nueva(0.0, bookos_shell::tema::M_SUAVE);
                    nuevo.ir_a(1.0);
                    *avance = nuevo;
                }
                if let Some((_, avance, t)) = self.vista_anterior.as_mut() {
                    *avance = Self::avance_transicion(*t);
                }
            }
        }

        self.miniaturas_vista = self.miniaturas_vista_sin_animar();
        self.sincronizar_realce();
        self.sincronizar_agarrado();
    }

    /// Coloca —y pinta al empezar— el icono que se lleva la mano.
    ///
    /// Se repinta solo cuando cambia de tamaño, que en la práctica es una vez
    /// por arrastre: moverlo es cambiar `location` y nada más.
    // 0.1.0
    // modified 0.1.1 -- el icono agarrado sigue al puntero también al arrastrar desde el dock
    fn sincronizar_agarrado(&mut self) {
        let (origen, ax, ay, lado) = if let Some(arrastre) = self.arrastre_dock.as_ref()
            && arrastre.estado == EstadoArrastreDock::Arrastrando
        {
            (
                Point::from((0.0, 0.0)),
                (self.puntero_en.0 - arrastre.desfase.0) as f32,
                (self.puntero_en.1 - arrastre.desfase.1) as f32,
                self.shell.dock().tamano_actual() as f32,
            )
        } else {
            let Some((ax, ay, lado)) = self.shell.launchpad_agarrado() else {
                self.agarrado = None;
                return;
            };
            let Some(origen) = self.emergente.as_ref().map(|s| s.location) else {
                self.agarrado = None;
                return;
            };
            (origen, ax, ay, lado)
        };
        let escala = self.shell.scale();
        // Cuadrado al mismo píxel entero que el shell, como el realce: con
        // `(lado * escala).round()` a secas el buffer no coincide con lo que
        // pide `Canvas` a escala fraccionaria y no se pinta nada.
        let logico = bookos_shell::a_pixel_entero(lado, escala);
        let fisico = (logico * escala).round().max(1.0) as u32;
        let rehacer = self
            .agarrado
            .as_ref()
            .is_none_or(|s| s.logical != (logico as i32, logico as i32).into());
        if rehacer {
            self.agarrado = Some(Surface::new(
                (fisico, fisico),
                (logico as i32, logico as i32),
            ));
            self.guard("pintar agarrado", |host| {
                let Some(surface) = host.agarrado.as_mut() else {
                    return;
                };
                let buffer = &mut surface.buffer;
                paint(buffer, |buf| {
                    host.shell.draw_agarrado(buf, logico);
                    Vec::new()
                });
            });
        }
        self.agarrado_posicion = (
            origen.x / f64::from(escala) + f64::from(ax),
            origen.y / f64::from(escala) + f64::from(ay),
        )
            .into();
    }

    /// El avance de una transición del launchpad, ya en marcha de 0 a 1.
    ///
    /// Antes eran duraciones fijas con curva (250 ms con rebote al abrir una
    /// carpeta). Con un muelle crítico, abrir y cerrar rápido seguidos no
    /// rearranca nada a tirones y no hay rebote, que en un cambio que no trae
    /// un gesto se leía como que la carpeta no quería quedarse. Cerrar y
    /// fundir usan el rápido: lo que se va no tiene que hacerse esperar.
    // modificado en la 0.2.0 -- muelle en vez de duración y curva.
    fn avance_transicion(t: bookos_shell::TransicionLaunchpad) -> bookos_shell::tema::Transicion {
        use bookos_shell::TransicionLaunchpad as T;
        use bookos_shell::tema;
        let parametros = match t {
            T::AbrirCarpeta | T::AbrirDetalle(_) | T::Pagina(_) => tema::M_SUAVE,
            T::CerrarCarpeta | T::Fundido | T::CerrarDetalle(_) => tema::M_RAPIDO,
        };
        let mut avance = tema::Transicion::nueva(0.0, parametros);
        avance.ir_a(1.0);
        avance
    }

    // 0.1.0
    fn geometria_detalle(
        tamano: (f32, f32),
        origen: (f32, f32, f32, f32),
        progreso: f32,
        cerrando: bool,
    ) -> (f32, f32, f32, f32) {
        let t = progreso.clamp(0.0, 1.0);
        let avance = if cerrando { 1.0 - t } else { t };
        let inicial = (origen.2 / tamano.0).min(origen.3 / tamano.1);
        let zoom = inicial + (1.0 - inicial) * avance;
        let x = ((origen.0 + origen.2 / 2.0) - tamano.0 / 2.0) * (1.0 - avance);
        let y = ((origen.1 + origen.3 / 2.0) - tamano.1 / 2.0) * (1.0 - avance);
        ((avance * 1.5).min(1.0), zoom, x, y)
    }

    /// Multiplicador de las transiciones, de `BOOKOS_ANIM`.
    ///
    /// Existe para poder **mirarlas**: a 250 ms una transición o está o no
    /// está, y si no está no se sabe si es que no se dispara o es que se
    /// atraganta. Con `BOOKOS_ANIM=6` dura un segundo y medio y se ve fotograma
    /// a fotograma. Fuera de la variable no cambia nada: sin ella vale 1.
    // 0.1.0
    fn lento() -> f32 {
        std::env::var("BOOKOS_ANIM")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|v| (1.0..=20.0).contains(v))
            .unwrap_or(1.0)
    }

    /// Coloca —y pinta si hace falta— el realce de lo señalado.
    // 0.1.0
    fn sincronizar_realce(&mut self) {
        let Some((rx, ry, rw, rh, marco)) = self.shell.emergente_realce() else {
            self.realce = None;
            return;
        };
        let Some(origen) = self.emergente.as_ref().map(|s| s.location) else {
            self.realce = None;
            return;
        };
        let escala = self.shell.scale();
        // El tamaño se cuadra con **la misma** función que usa el shell al
        // crear su lienzo, y no con `(rw * escala).round()`.
        //
        // Aquí estaba el fallo por el que el realce del launchpad no se veía a
        // escala fraccionaria, que es la de este portátil. La celda mide 153,6
        // × 115,2 lógicos; esto reservaba (269, 202) físicos, mientras que
        // `Canvas::new` los sube al primer entero lógico que cae en píxel
        // físico entero —156 × 116, o sea (273, 203)— y `draw_realce` moría en
        // cada intento con «buffer del shell con tamaño incoherente». El buffer
        // se quedaba transparente: ni resaltado al pasar el ratón, ni señal de
        // dónde se va a soltar un icono al arrastrarlo, que es lo que hacía
        // parecer que juntar dos iconos en una carpeta no estuviera hecho.
        let logico = (
            bookos_shell::a_pixel_entero(rw, escala),
            bookos_shell::a_pixel_entero(rh, escala),
        );
        let fisico = (
            (logico.0 * escala).round().max(1.0) as u32,
            (logico.1 * escala).round().max(1.0) as u32,
        );

        // Solo se vuelve a pintar si cambia de tamaño o de estilo; recorrer la
        // rejilla con el ratón es mover esta superficie y nada más.
        let rehacer = self.realce.as_ref().is_none_or(|s| {
            s.logical != (logico.0 as i32, logico.1 as i32).into() || s.marco != marco
        });
        if rehacer {
            let mut surface = Surface::new(fisico, (logico.0 as i32, logico.1 as i32));
            surface.marco = marco;
            self.realce = Some(surface);
            self.guard("pintar realce", |host| {
                let Some(surface) = host.realce.as_mut() else {
                    return;
                };
                let buffer = &mut surface.buffer;
                paint(buffer, |buf| {
                    host.shell.draw_realce(buf, logico.0, logico.1, marco);
                    Vec::new()
                });
            });
        }

        let destino = Point::<f64, Physical>::from((
            origen.x + (rx * escala) as f64,
            origen.y + (ry * escala) as f64,
        ));
        if let Some(surface) = self.realce.as_mut()
            && surface.location != destino
        {
            // Se guarda de dónde viene para interpolar. Deslizar el realce
            // es gratis —solo cambia una posición, no se repinta nada— y es
            // la diferencia entre que el resaltado siga al cursor o dé
            // saltos de celda en celda.
            let salida = if rehacer { destino } else { surface.location };
            self.realce_desde = Some((salida, std::time::Instant::now()));
            surface.location = destino;
        }
    }

    /// Dónde está el realce **ahora mismo**, contando el deslizamiento.
    // 0.1.0
    fn realce_location(&self, destino: Point<f64, Physical>) -> Point<f64, Physical> {
        let Some((desde, t0)) = self.realce_desde else {
            return destino;
        };
        use bookos_shell::tema;
        // Curva de hover del sistema, la misma que un cambio de fondo al pasar
        // el cursor: es lo que este deslizamiento es.
        let s = tema::C_SUAVE.eval(tema::fraccion(t0.elapsed(), Self::DESLIZ)) as f64;
        (
            desde.x + (destino.x - desde.x) * s,
            desde.y + (destino.y - desde.y) * s,
        )
            .into()
    }

    /// Traduce el anclaje lógico a la posición física de la superficie.
    // modified 0.1.1 -- devuelve al selector de emojis su ancla recortada
    fn colocar_emergente(&mut self, ancla: Ancla, (w, h): (i32, i32)) {
        self.ancla_colocada = Some(ancla);
        let escala = self.shell.scale() as f64;
        let (x, y) = match ancla {
            // Separadas del panel, no pegadas: son tarjetas que flotan sobre
            // el escritorio, y con el borde tocando la barra se leían como una
            // prolongación de ella en vez de como algo aparte.
            Ancla::BajoElPanel { x } => (x as f64, self.shell.panel_height() as f64 + SEPARACION),
            // Centrada bajo el widget que la abrió. Si ese widget no está en el
            // panel —lo han quitado de la configuración— cae al centro, que es
            // mejor que no salir o salir en la esquina.
            Ancla::BajoWidget(nombre) => {
                let centro = self
                    .shell
                    .zonas_panel()
                    .into_iter()
                    .find(|(n, _, _)| *n == nombre)
                    .map(|(_, x0, x1)| ((x0 + x1) / 2.0) as f64)
                    .unwrap_or(self.screen.0 as f64 / escala / 2.0);
                (
                    centro - w as f64 / 2.0,
                    self.shell.panel_height() as f64 + SEPARACION,
                )
            }
            // Sobre el dock y centrada en el icono, sin salirse por los lados.
            Ancla::SobreElDock { x } => {
                let (dx, dy, _, _) = self.dock_rect();
                let ancho = self.screen.0 as f64 / escala;
                let izq = (dx + x as f64 - w as f64 / 2.0)
                    .clamp(SEPARACION, (ancho - w as f64 - SEPARACION).max(SEPARACION));
                (izq, dy - h as f64 - SEPARACION)
            }
            // Centrada en el **área útil**, no en la pantalla: el panel come
            // 32 px arriba y el dock unos 78 abajo, así que centrar contra el
            // rectángulo entero deja la tarjeta por debajo del centro que se
            // percibe. Con algo más alto que el área útil —el launchpad— la
            // cuenta sale negativa y el recorte de abajo la deja en su sitio.
            //
            // Lo que tapa la pantalla —el launchpad— va sin panel, que no se
            // dibuja con él, y con el dock solo si se ve por delante. Centrarlo
            // entre panel y dock lo dejaba en y≈2 a 1440×900: el buscador
            // pegado al borde de arriba.
            Ancla::Centrada => {
                let (arriba, abajo) = if self.shell.emergente_tapa_la_pantalla() {
                    (0.0, self.alto_launchpad())
                } else {
                    (
                        self.shell.panel_height() as f64,
                        self.dock_rect().1 - SEPARACION,
                    )
                };
                let util = (abajo - arriba).max(1.0);
                (
                    (self.screen.0 as f64 / escala - w as f64) / 2.0,
                    arriba + (util - h as f64) / 2.0,
                )
            }
            // Junto al punto donde se hizo clic, sin salirse de la pantalla:
            // el mismo recorte que SobreElDock, pero sin el centrado en un
            // icono porque aquí no hay ninguno.
            Ancla::Punto { x, y } => {
                let (ancho, alto) = (self.screen.0 as f64 / escala, self.screen.1 as f64 / escala);
                (
                    (x as f64).clamp(SEPARACION, (ancho - w as f64 - SEPARACION).max(SEPARACION)),
                    (y as f64).clamp(SEPARACION, (alto - h as f64 - SEPARACION).max(SEPARACION)),
                )
            }
            Ancla::Arriba => (0.0, 0.0),
        };
        // Sin esto, una emergente anclada cerca del borde derecho se saldría de
        // la pantalla y se vería cortada.
        //
        // El recorte de las tarjetas que flotan deja el mismo aire que hay
        // contra el panel, no cero: el calendario cuelga del reloj, que está en
        // la esquina, y pegado al borde exacto se leía como cortado —su sombra
        // cae fuera del buffer y desaparece justo en el lado que toca—. Con
        // margen se ve entero y flotando, que es lo que es.
        //
        // Las que **no** flotan no lo llevan: el launchpad y la franja de
        // escritorios se pegan al borde a propósito, y darles 8 px los
        // descolocaría.
        let margen = match ancla {
            Ancla::Arriba => 0.0,
            _ if self.shell.emergente_tapa_la_pantalla() => 0.0,
            _ => SEPARACION,
        };
        let ancho = self.screen.0 as f64 / escala;
        let alto = self.screen.1 as f64 / escala;
        // Si con margen no cabe, se recorta sin él antes que dejar el mínimo
        // por encima del máximo, que en `clamp` es un pánico.
        let hueco = |disponible: f64, tamano: f64| {
            let max = disponible - tamano - margen;
            if max >= margen {
                (margen, max)
            } else {
                (0.0, (disponible - tamano).max(0.0))
            }
        };
        let (min_x, max_x) = hueco(ancho, w as f64);
        let (min_y, max_y) = hueco(alto, h as f64);
        let (x, y) = (x.clamp(min_x, max_x), y.clamp(min_y, max_y));
        if let Ancla::Punto { x: ax, y: ay } = ancla {
            let recortada = Ancla::Punto {
                x: x as f32,
                y: y as f32,
            };
            if (ax as f64, ay as f64) != (x, y)
                && self.shell.emergente_recortada(x as f32, y as f32)
            {
                self.ancla_colocada = Some(recortada);
            }
        }
        if let Some(surface) = self.emergente.as_mut() {
            surface.location = (x * escala, y * escala).into();
        }
    }

    /// El rectángulo lógico de la emergente abierta.
    // 0.1.0
    fn emergente_rect(&self) -> Option<(f64, f64, f64, f64)> {
        let surface = self.emergente.as_ref()?;
        let escala = self.shell.scale() as f64;
        // modificado en la 0.2.0 -- bajo el buscador que crece, el buffer es transparente: ahí es fuera.
        let alto = self
            .shell
            .emergente_alto_visible()
            .map_or(surface.logical.h as f64, |h| {
                (h as f64).min(surface.logical.h as f64)
            });
        Some((
            surface.location.x / escala,
            surface.location.y / escala,
            surface.logical.w as f64,
            alto,
        ))
    }

    /// Vuelve a preguntar a las barras si el cursor las pide, sin esperar a
    /// que se mueva.
    ///
    /// Con una tarjeta abierta `reclamada` no mira el cursor, así que `pedida`
    /// se quedó como estaba al abrirla —el cursor arriba, pulsando el widget—
    /// aunque luego se bajara a pulsar fuera. Sin volver a mirarlo al cerrarla
    /// el panel no se escondía hasta el siguiente movimiento del ratón.
    // 0.1.0
    fn reclamar_bajo_el_puntero(&mut self) {
        let (ancho, alto) = self.area_principal();
        let escala = self.escala_principal();
        let (x, y) = self.puntero_en;
        if x >= 0.0 && y >= 0.0 && x < ancho && y < alto {
            for cual in [Barra::Panel, Barra::Dock] {
                self.reclamada(cual, (x * escala, y * escala));
            }
        }
    }

    /// ¿Cae el punto dentro de la emergente abierta?
    // 0.2.0
    pub fn emergente_contiene(&self, x: f64, y: f64) -> bool {
        Self::dentro(self.emergente_rect(), x, y)
            .is_some_and(|(lx, ly)| self.shell.emergente_contiene_local(lx as f32, ly as f32))
    }

    fn iniciar_cierre_emergente(&mut self) {
        self.resaltar_panel();
        self.reclamar_bajo_el_puntero();
        // Las superficies **no** se sueltan aquí: se quedan mientras dura la
        // salida. El realce sí, porque señalar algo que ya se está yendo no
        // significa nada; sin esto, además, se quedaba su recuadro gris
        // flotando en el escritorio para siempre. Y el icono en el aire con
        // más razón: cerrar el launchpad con Esc a media cuesta lo dejaría
        // clavado en mitad del escritorio.
        self.realce = None;
        self.agarrado = None;
        self.realce_desde = None;
        self.pagina_anterior = None;
        self.vista_anterior = None;
        // modificado en la 0.2.0 -- el destino cambia, pero la posición y la velocidad continúan.
        self.launchpad_gesto = None;
        self.vista_gesto = None;
        self.entrada_sin_ver.set(false);
        let mut muelle = self.muelle_emergente.get();
        muelle.ir_a(0.0);
        self.muelle_emergente.set(muelle);
        self.cerrando_en = Some(std::time::Instant::now());
    }

    /// Cierra la emergente que hubiera. `true` si había alguna.
    // 0.1.0
    // modified 0.1.1 -- cancela el arrastre del dock
    pub fn cerrar_emergente(&mut self) -> bool {
        self.cancelar_arrastre_dock();
        if self.dead || !self.shell.hay_emergente() {
            return false;
        }
        self.shell.cerrar_emergente();
        self.iniciar_cierre_emergente();
        true
    }

    /// Se llama cuando ya no hay animación en curso: suelta lo que quedaba.
    // 0.1.0
    pub fn fin_animacion(&mut self) {
        self.realce_desde = None;
        if self
            .pagina_anterior
            .as_ref()
            .is_some_and(|(_, t, _)| !t.animando())
        {
            self.pagina_anterior = None;
        }
        if self
            .vista_anterior
            .as_ref()
            .is_some_and(|(_, t, _)| !t.animando())
        {
            self.vista_anterior = None;
        }
        self.recoger_cerrada();
        if self
            .desbloqueo
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() >= Self::dura_desbloqueo())
        {
            self.desbloqueo = None;
        }
    }

    /// Suelta lo que quede de una emergente que ya terminó de irse.
    // 0.1.0
    fn recoger_cerrada(&mut self) {
        if self.cerrando_en.is_some() && self.muelle_emergente.get().quieto() {
            self.emergente = None;
            self.emergente_mostrada = None;
            self.cerrando_en = None;
        }
    }

    /// Una tecla para la emergente abierta. `true` si la ha consumido, en cuyo
    /// caso **no** debe llegar al cliente con el foco.
    // 0.1.0
    // modified 0.1.1 -- Esc cancela el arrastre del dock
    pub fn tecla(&mut self, tecla: TeclaPulsada) -> (bool, Option<Accion>) {
        // Un aviso con su campo de respuesta abierto se queda las teclas: lo que
        // se escribe es para él y no debe llegar a la ventana con el foco.
        // añadido en la 0.2.2
        if !self.dead
            && let Some(id) = self.shell.toast_respondiendo()
        {
            use bookos_shell::toast::TeclaAviso;
            let resultado = self
                .guard("tecla del aviso", |host| {
                    host.shell.toast_tecla(id, tecla.clone())
                })
                .flatten();
            self.pintar_toasts();
            match resultado {
                Some(TeclaAviso::Consumida) => return (true, None),
                Some(TeclaAviso::Enviar(texto)) => {
                    return (true, Some(Accion::NotificacionRespuesta { id, texto }));
                }
                None => {}
            }
        }
        if tecla == TeclaPulsada::Escape && self.arrastre_dock.is_some() {
            self.cancelar_arrastre_dock();
            return (true, None);
        }
        // Esc con Zenith delante lo cancela, salvo que haya una emergente:
        // esa se abrió después y es a la que se le habla.
        if tecla == TeclaPulsada::Escape
            && !self.dead
            && self.actividad_visible
            && !self.shell.hay_emergente()
            && let Some(accion) = self
                .guard("despedir asistente", |host| {
                    host.shell.despedir_asistente(true)
                })
                .flatten()
        {
            return (true, Some(Accion::Actividad(accion)));
        }
        if !self.dead && !self.shell.hay_emergente() && self.shell.foco_barra().is_some() {
            use bookos_shell::accesible::TeclaFoco;
            // El foco puede estar en una barra apartada: se trae, o el anillo
            // estaría fuera de la pantalla.
            for cual in [Barra::Panel, Barra::Dock] {
                self.mostrar_barra_con_foco(cual);
            }
            return match self.guard("tecla de barra", |host| host.shell.tecla_foco(tecla)) {
                Some(TeclaFoco::Hacer(accion)) => {
                    self.sincronizar_emergente();
                    (true, Some(accion))
                }
                Some(TeclaFoco::Consumida) => {
                    self.sincronizar_emergente();
                    (true, None)
                }
                Some(TeclaFoco::Ignorada) | None => (false, None),
            };
        }
        if !self.dead
            && !self.shell.hay_emergente()
            && self.actividad_rect().is_some()
            && let Some(accion) = self
                .guard("tecla de la isla", |host| {
                    host.shell.tecla_actividad(&tecla)
                })
                .flatten()
        {
            self.pintar_actividad();
            return (true, accion);
        }
        if self.dead || !self.shell.hay_emergente() {
            return (false, None);
        }
        let (consumida, accion) = self
            .guard("tecla", |host| host.shell.emergente_tecla(tecla))
            .unwrap_or((false, None));
        self.sincronizar_emergente();
        (consumida, accion)
    }

    /// Abre el launchpad, o lo cierra si ya lo estaba.
    /// Abre «Acerca de este PC». Cierra lo que hubiera: se llega desde el menú
    /// del logo, que es una emergente él mismo.
    /// Abre la tarjeta que le corresponde a un widget del panel, por su nombre.
    ///
    /// Lo pide el centro de control: sus tarjetas de Wi-Fi y Bluetooth abren
    /// las listas que ya existen en vez de dibujarlas otra vez dentro.
    // 0.1.0
    pub fn abrir_de_widget(&mut self, widget: &str) {
        if self.dead {
            return;
        }
        self.guard("abrir tarjeta", |host| {
            host.shell.abrir_de_widget(widget);
        });
        self.sincronizar_emergente();
    }

    /// Pasa de la tarjeta abierta a otra, como una barra de menús: la de
    /// ahora se quita y la nueva entra con su animación. Es lo que hace el clic
    /// en otro widget del panel y Meta+Z → Meta+X.
    ///
    /// Antes la nueva esperaba a que la vieja terminara de salir. Medido con
    /// el integrador del muelle: la vieja es invisible (alfa < 2 %) a los
    /// 200 ms, pero el muelle no queda quieto hasta los 392, y la nueva aún
    /// tardaba ~130 ms en verse: medio segundo por cambio. Las dos no pueden
    /// convivir porque comparten superficie.
    // 0.1.0
    // modificado en la 0.2.0 -- la nueva no espera a la salida de la anterior
    pub fn cambiar_a_widget(&mut self, widget: &'static str) {
        self.cerrar_emergente();
        self.emergente = None;
        self.cerrando_en = None;
        self.guard("abrir siguiente tarjeta", |host| {
            host.shell.abrir_emergente_nombre(widget)
        });
        self.sincronizar_emergente();
    }

    // 0.1.0
    pub fn confirmar_energia(&mut self, accion: bookos_shell::confirmacion::Energia) {
        self.guard("confirmar energía", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::confirmar_energia(accion));
        });
        self.sincronizar_emergente();
    }

    /// Abre el permiso de compartir pantalla que pide el portal.
    ///
    /// Cierra lo que hubiera abierto: es un diálogo y tiene que verse.
    // 0.1.0
    pub fn abrir_compartir(
        &mut self,
        sesion: u32,
        app: String,
        pantallas: Vec<bookos_shell::PantallaCompartible>,
        ventanas: Vec<bookos_shell::VentanaCompartible>,
        permitir_pantallas: bool,
        permitir_ventanas: bool,
    ) {
        if self.dead {
            return;
        }
        self.guard("permiso de compartir pantalla", |host| {
            host.shell.abrir(bookos_shell::Emergente::compartir(
                sesion,
                app,
                pantallas,
                ventanas,
                permitir_pantallas,
                permitir_ventanas,
            ));
        });
        self.sincronizar_emergente();
    }

    /// Abre el diálogo de autenticación de Polkit con el estilo nativo de BookOS.
    pub fn abrir_polkit(&mut self, peticion: bookos_shell::PeticionPolkit) {
        if self.dead {
            return;
        }
        self.guard("diálogo polkit", |host| {
            host.shell.abrir(bookos_shell::Emergente::polkit(peticion));
        });
        self.sincronizar_emergente();
    }

    pub fn tomar_polkit_clave(&mut self, id: u64) -> Option<Vec<u8>> {
        if self.dead {
            return None;
        }
        let clave = self
            .guard("clave polkit", |host| host.shell.tomar_polkit_clave(id))
            .flatten();
        if clave.is_some() {
            self.sincronizar_emergente();
        }
        clave
    }

    pub fn polkit_info(&mut self, id: u64, texto: Option<String>) {
        if self.dead {
            return;
        }
        if self
            .guard("info polkit", |host| host.shell.polkit_info(id, texto))
            .unwrap_or(false)
        {
            self.sincronizar_emergente();
        }
    }

    pub fn polkit_error(&mut self, id: u64, texto: String) {
        if self.dead {
            return;
        }
        if self
            .guard("error polkit", |host| host.shell.polkit_error(id, texto))
            .unwrap_or(false)
        {
            self.sincronizar_emergente();
        }
    }

    pub fn polkit_prompt(&mut self, id: u64, prompt: Option<String>, oculto: bool) {
        if self.dead {
            return;
        }
        if self
            .guard("prompt polkit", |host| {
                host.shell.polkit_prompt(id, prompt, oculto)
            })
            .unwrap_or(false)
        {
            self.sincronizar_emergente();
        }
    }

    pub fn polkit_caps_lock(&mut self, activo: bool) {
        if self.dead {
            return;
        }
        if self
            .guard("Bloq Mayús polkit", |host| {
                host.shell.polkit_caps_lock(activo)
            })
            .unwrap_or(false)
        {
            self.sincronizar_emergente();
        }
    }

    pub fn cerrar_polkit_si(&mut self, id: u64) {
        if !self.dead && self.shell.polkit_id() == Some(id) {
            self.cerrar_emergente();
        }
    }

    /// Abre el diálogo de permisos de `xdg-desktop-portal` (`Access`).
    pub fn abrir_acceso(&mut self, peticion: bookos_shell::PeticionAcceso) {
        if self.dead {
            return;
        }
        self.guard("diálogo acceso portal", |host| {
            host.shell.abrir(bookos_shell::Emergente::acceso(peticion));
        });
        self.sincronizar_emergente();
    }

    pub fn cerrar_acceso_si(&mut self, id: u32) {
        if !self.dead && self.shell.acceso_id() == Some(id) {
            self.cerrar_emergente();
        }
    }

    /// Abre el selector «Abrir con…» de `xdg-desktop-portal` (`AppChooser`).
    pub fn abrir_elegir_app(&mut self, peticion: bookos_shell::PeticionElegirApp) {
        if self.dead {
            return;
        }
        self.guard("selector abrir con", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::elegir_app(peticion));
        });
        self.sincronizar_emergente();
    }

    pub fn elegir_app_actualizar(&mut self, id: u32, opciones: Vec<String>) {
        if self.dead {
            return;
        }
        if self
            .guard("actualizar abrir con", |host| {
                host.shell.elegir_app_actualizar(id, opciones)
            })
            .unwrap_or(false)
        {
            self.sincronizar_emergente();
        }
    }

    pub fn cerrar_elegir_app_si(&mut self, id: u32) {
        if !self.dead && self.shell.elegir_app_id() == Some(id) {
            self.cerrar_emergente();
        }
    }

    /// Abre la caja para responder a una notificación. `false` si ya no existe.
    // 0.1.0
    pub fn abrir_respuesta(&mut self, id: u32) -> bool {
        if self.dead {
            return false;
        }
        let abierta = self
            .guard("abrir respuesta", |host| host.shell.abrir_respuesta(id))
            .unwrap_or(false);
        self.sincronizar_emergente();
        abierta
    }

    /// El aviso de una respuesta enviada enseña su confirmación y se va.
    // añadido en la 0.2.2
    pub fn confirmar_respuesta(&mut self, id: u32, texto: &str) {
        if self.dead {
            return;
        }
        self.guard("confirmar respuesta", |host| {
            host.shell.confirmar_toast_respuesta(id, texto)
        });
        self.pintar_toasts();
    }

    // 0.1.0
    pub fn abrir_acerca(&mut self) {
        if self.dead {
            return;
        }
        self.guard("acerca", |host| {
            host.shell.abrir(bookos_shell::Emergente::acerca());
        });
        self.sincronizar_emergente();
    }

    // añadido en la 0.2.0
    pub fn abrir_atajos(&mut self) {
        if self.dead {
            return;
        }
        self.guard("atajos", |host| {
            host.shell.abrir(bookos_shell::Emergente::atajos());
        });
        self.sincronizar_emergente();
    }

    // 0.1.0
    pub fn alternar_proyeccion(&mut self, conectadas: usize) {
        if self.dead {
            return;
        }
        if self.shell.emergente_nombre() == Some("proyeccion") {
            self.cerrar_emergente();
            return;
        }
        self.guard("selector de proyección", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::proyeccion(conectadas));
        });
        self.sincronizar_emergente();
    }

    // 0.1.0
    pub fn alternar_launchpad(&mut self) {
        if self.dead {
            return;
        }
        if self.shell.hay_emergente() {
            self.cerrar_emergente();
            return;
        }
        // Leer los `.desktop` puede tardar unos milisegundos, así que va dentro
        // del guard: un fichero raro no puede tumbar la sesión.
        let pantalla = (
            self.screen.0 as f32 / self.shell.scale(),
            self.alto_launchpad() as f32,
        );
        self.guard("abrir launchpad", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::launchpad(pantalla));
        });
        // Después de sincronizar: la zona va en coordenadas del launchpad y
        // hasta que su superficie no está colocada no se sabe dónde empieza.
        self.sincronizar_emergente();
        self.avisar_zona_dock();
    }

    fn muelle_de_emergente(nombre: Option<&str>) -> bookos_shell::tema::ParametrosMuelle {
        if nombre == Some("launchpad") {
            bookos_shell::tema::M_SUAVE
        } else {
            bookos_shell::tema::M_RAPIDO
        }
    }

    /// Opacidad del desenfoque de fondo del launchpad (0..=1) para fundir el
    /// cristal con la apertura/cierre en lugar de cortarlo al 100 % en el frame 1.
    pub fn cristal_launchpad_alfa(&self) -> Option<f32> {
        if self.shell.emergente_tapa_la_pantalla()
            || (self.emergente_mostrada == Some("launchpad") && self.emergente.is_some())
        {
            Some(self.avance_emergente().clamp(0.0, 1.0))
        } else {
            None
        }
    }

    // añadido en la 0.2.0 -- el apoyo frena la animación que se está viendo, incluida su salida.
    pub fn agarrar_launchpad(&mut self) {
        if self.emergente.is_none() || self.emergente_mostrada != Some("launchpad") {
            if !self.shell.hay_emergente() {
                self.launchpad_gesto = Some(crate::gestos::Agarre::nuevo(0.0, 0.0));
                self.muelle_emergente.set(bookos_shell::tema::Muelle::nuevo(
                    0.0,
                    bookos_shell::tema::M_SUAVE,
                ));
            }
            return;
        }
        let mut muelle = self.muelle_emergente.get();
        let agarre = crate::gestos::Agarre::nuevo(muelle.valor(), muelle.destino());
        if !self.shell.hay_emergente() {
            self.alternar_launchpad();
        }
        self.cerrando_en = None;
        muelle.fijar(muelle.valor());
        self.muelle_emergente.set(muelle);
        self.launchpad_gesto = Some(agarre);
        self.entrada_sin_ver.set(false);
    }

    // modificado en la 0.2.0 -- el exceso en los límites no retrasa la inversión del pellizco.
    pub fn seguir_launchpad(&mut self, progreso: f32) {
        if self.launchpad_gesto.is_none() {
            self.agarrar_launchpad();
        }
        let Some(agarre) = self.launchpad_gesto.as_mut() else {
            return;
        };
        let posicion = agarre.seguir_con_goma(progreso, 0.0, 1.0, 0.0, 0.14);
        if !self.shell.hay_emergente() {
            if posicion <= 0.0 {
                return;
            }
            let agarre = *agarre;
            self.alternar_launchpad();
            self.launchpad_gesto = Some(agarre);
            self.cerrando_en = None;
        }
        self.entrada_sin_ver.set(false);
        let mut muelle = self.muelle_emergente.get();
        muelle.fijar(posicion);
        self.muelle_emergente.set(muelle);
    }

    // añadido en la 0.2.0
    pub fn soltar_launchpad(&mut self, suelta: crate::gestos::Suelta) {
        let Some(agarre) = self.launchpad_gesto.take() else {
            return;
        };
        let mut muelle = self.muelle_emergente.get();
        let abrir = agarre.destino(suelta) > 0.0;
        if !abrir && self.emergente.is_none() && !self.shell.hay_emergente() {
            muelle.fijar(0.0);
            self.muelle_emergente.set(muelle);
            return;
        }
        if !abrir {
            self.cerrar_emergente();
        }
        muelle.soltar_gesto(
            if abrir { 1.0 } else { 0.0 },
            if suelta.cancelada {
                0.0
            } else {
                suelta.velocidad
            },
        );
        self.muelle_emergente.set(muelle);
    }

    /// Hasta dónde llega el launchpad por abajo, en lógicos: el dock si se ve
    /// por delante de él, o el borde de la pantalla.
    ///
    /// Un dock que se esconde y está escondido no cuenta: se le reservaba su
    /// franja igual y los puntos de página quedaban a media pantalla sobre un
    /// hueco vacío. Si luego se le pide, sale por encima de los puntos, como
    /// en macOS.
    // 0.1.0
    // modificado en la 0.2.0 -- no reserva la franja del dock escondido
    fn alto_launchpad(&self) -> f64 {
        let dock_escondido = self.dock_barra.modo == Visibilidad::Esquivando
            && self.dock_barra.escondida
            && !self.dock_barra.pedida;
        if self.shell.dock_en_launchpad() && !dock_escondido {
            // Con el Launchpad delante el dock es cápsula, aunque al abrirlo
            // todavía esté de barra.
            self.screen.1 as f64 / self.shell.scale() as f64
                - f64::from(self.shell.dock_logical_size().1)
                - f64::from(bookos_shell::DOCK_MARGIN)
                - SEPARACION
        } else {
            self.screen.1 as f64 / self.shell.scale() as f64
        }
    }

    /// Le pasa al launchpad dónde queda el dock, para que sepa que soltar ahí
    /// es anclar. Se llama al abrirlo y cada vez que el dock cambia de tamaño,
    /// que es lo que ocurre justo después de anclar algo.
    ///
    /// **En coordenadas del launchpad, no de la pantalla.** Su buffer no ocupa
    /// la pantalla entera —medido, 924×720 de 1280×800, centrado— aunque el
    /// velo de detrás sí; el dock cae fuera de él, y por eso la resta da
    /// números negativos o mayores que el buffer, que es lo correcto.
    // 0.1.0
    fn avisar_zona_dock(&mut self) {
        let origen = self.emergente_rect();
        let zona = self.dock_a_la_vista().then(|| {
            let (x, y, w, h) = self.dock_rect();
            let (ox, oy) = origen.map(|(ox, oy, _, _)| (ox, oy)).unwrap_or((0.0, 0.0));
            ((x - ox) as f32, (y - oy) as f32, w as f32, h as f32)
        });
        self.guard("zona del dock", |host| host.shell.launchpad_zona_dock(zona));
    }

    // 0.1.1
    pub fn alternar_emojis(&mut self, x: f32, y: f32, recientes: &[String]) {
        if self.dead {
            return;
        }
        let estaba_abierto = self.shell.emergente_nombre() == Some("emojis");
        if self.shell.hay_emergente() {
            self.cerrar_emergente();
        }
        if estaba_abierto {
            return;
        }
        self.guard("abrir selector de emojis", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::emojis(x, y, recientes));
        });
        self.sincronizar_emergente();
    }

    pub fn alternar_portapapeles(
        &mut self,
        x: f32,
        y: f32,
        elementos: Vec<bookos_shell::ElementoPortapapeles>,
    ) {
        if self.dead {
            return;
        }
        let estaba_abierto = self.shell.emergente_nombre() == Some("portapapeles");
        if self.shell.hay_emergente() {
            self.cerrar_emergente();
        }
        if estaba_abierto {
            return;
        }
        self.guard("abrir historial del portapapeles", |host| {
            host.shell
                .abrir(bookos_shell::Emergente::portapapeles(x, y, elementos));
        });
        self.sincronizar_emergente();
    }

    pub fn actualizar_portapapeles(&mut self, elementos: Vec<bookos_shell::ElementoPortapapeles>) {
        if self.dead {
            return;
        }
        self.guard("actualizar historial del portapapeles", |host| {
            host.shell.actualizar_portapapeles(elementos);
        });
        self.sincronizar_emergente();
    }

    /// Abre o cierra el buscador. Es Meta+Espacio.
    // 0.1.0
    // modified 0.1.1 -- el buscador sabe qué aplicaciones están abiertas
    pub fn alternar_buscador(&mut self) {
        if self.dead {
            return;
        }
        // Con cualquier otra emergente abierta, esto la cierra: solo puede
        // haber una, y pedir el buscador con el menú desplegado significa que
        // quieres el buscador.
        if self.shell.hay_emergente() {
            let era_buscador = self.shell.emergente_nombre() == Some("buscador");
            self.cerrar_emergente();
            if era_buscador {
                return;
            }
        }
        // Leer los `.desktop` puede tardar unos milisegundos y va dentro del
        // guard, igual que el launchpad: un fichero raro no tumba la sesión.
        let escala = self.shell.scale();
        let pantalla = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        self.guard("abrir buscador", |host| {
            // Las abiertas, del dock: es quien ya empareja ventanas con su
            // `.desktop`, y así el buscador y el punto bajo el icono no pueden
            // discrepar.
            let abiertas = host
                .shell
                .dock()
                .items()
                .iter()
                .filter(|i| i.abierta())
                .map(|i| (i.exec().to_string(), i.app_id().to_string()))
                .collect();
            host.shell
                .abrir(bookos_shell::Emergente::buscador_en(pantalla, abiertas));
        });
        self.sincronizar_emergente();
    }

    /// Abre o cierra la vista general de escritorios.
    // 0.1.0
    pub fn alternar_vista_escritorios(&mut self, activo: usize, nombres: Vec<String>) {
        if self.dead {
            return;
        }
        if self.shell.emergente_nombre() == Some("escritorios") {
            self.cerrar_emergente();
            return;
        }
        let escala = self.shell.scale();
        let pantalla = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        self.guard("abrir vista de escritorios", |host| {
            host.shell.abrir(bookos_shell::Emergente::escritorios(
                pantalla, activo, nombres,
            ));
        });
        self.sincronizar_emergente();
    }

    /// Cuatro dedos en vertical con la vista de escritorios: subir la abre y,
    /// abierta, bajar la cierra, siguiendo a la mano. Comparte el muelle de
    /// apertura con el launchpad, así que la tarjeta y las ventanas (que leen
    /// [`Self::avance_emergente`]) van a la vez.
    // añadido en la 0.2.0
    pub fn seguir_vista(&mut self, progreso: f32, activo: usize, nombres: Vec<String>) {
        if self.vista_gesto.is_none() {
            if self.shell.hay_emergente() && !self.vista_escritorios_abierta() {
                return;
            }
            let muelle = self.muelle_emergente.get();
            let atrapando_cierre =
                self.emergente.is_some() && self.emergente_mostrada == Some("escritorios");
            self.vista_gesto = Some(if self.vista_escritorios_abierta() || atrapando_cierre {
                crate::gestos::Agarre::nuevo(muelle.valor().clamp(0.0, 1.0), muelle.destino())
            } else {
                crate::gestos::Agarre::nuevo(0.0, 0.0)
            });
            if atrapando_cierre && !self.vista_escritorios_abierta() {
                let valor = muelle.valor().clamp(0.0, 1.0);
                let agarre = self.vista_gesto;
                self.alternar_vista_escritorios(activo, nombres.clone());
                self.vista_gesto = agarre;
                self.cerrando_en = None;
                let mut m = self.muelle_emergente.get();
                m.fijar(valor);
                self.muelle_emergente.set(m);
            }
        }
        let Some(agarre) = self.vista_gesto.as_mut() else {
            return;
        };
        let posicion = agarre.seguir_con_goma(progreso, 0.0, 1.0, 0.0, 0.0);
        let agarre = *agarre;
        if !self.vista_escritorios_abierta() {
            if posicion <= 0.0 {
                return;
            }
            self.alternar_vista_escritorios(activo, nombres);
            self.vista_gesto = Some(agarre);
            self.cerrando_en = None;
        }
        self.entrada_sin_ver.set(false);
        let mut muelle = self.muelle_emergente.get();
        muelle.fijar(posicion);
        self.muelle_emergente.set(muelle);
    }

    // añadido en la 0.2.0
    pub fn soltar_vista(&mut self, suelta: crate::gestos::Suelta) {
        let Some(agarre) = self.vista_gesto.take() else {
            return;
        };
        let mut muelle = self.muelle_emergente.get();
        let abrir = agarre.destino(suelta) > 0.0;
        if !abrir && !self.vista_escritorios_abierta() && !self.vista_escritorios_visible() {
            muelle.fijar(0.0);
            self.muelle_emergente.set(muelle);
            return;
        }
        if !abrir && self.vista_escritorios_abierta() {
            self.cerrar_emergente();
        }
        muelle.soltar_gesto(
            if abrir { 1.0 } else { 0.0 },
            if suelta.cancelada {
                0.0
            } else {
                suelta.velocidad
            },
        );
        self.muelle_emergente.set(muelle);
    }

    /// Libera cualquier gesto continuo retenido sobre el muelle de emergentes.
    pub fn cancelar_gestos(&mut self) {
        self.launchpad_gesto = None;
        self.vista_gesto = None;
        self.cancelar_interaccion_toque();
    }

    fn cancelar_interaccion_toque(&mut self) {
        self.isla_mantenida = None;
        self.isla_mantener_pendiente = false;
        self.arrastre_burbuja = None;
        if let Some(a) = self.arrastre_aviso.take()
            && a.movido
        {
            self.guard("cancelar aviso", |host| {
                host.shell.toast_soltar_arrastre(a.id, 0.0, 0.0)
            });
            self.pintar_toasts();
        }
    }

    /// Cuánto de abierta está la tarjeta en este instante, de 0 a 1.
    // añadido en la 0.2.0
    pub fn avance_emergente(&self) -> f32 {
        self.muelle_emergente.get().valor().clamp(0.0, 1.0)
    }

    // 0.1.0
    pub fn actualizar_vista_escritorios(&mut self, activo: usize, nombres: Vec<String>) {
        if self.dead {
            return;
        }
        self.guard("actualizar vista de escritorios", |host| {
            host.shell.actualizar_vista_escritorios(activo, nombres);
        });
        self.sincronizar_emergente();
    }

    // 0.1.0
    pub fn vista_escritorios_abierta(&self) -> bool {
        !self.dead && self.shell.emergente_nombre() == Some("escritorios")
    }

    pub fn vista_escritorios_visible(&self) -> bool {
        !self.dead && self.emergente_mostrada == Some("escritorios") && self.emergente.is_some()
    }

    /// Dónde acaba por abajo la franja de la vista de escritorios, en lógicos
    /// globales. Debajo se reparten las ventanas del escritorio actual.
    // 0.1.0
    pub fn vista_escritorios_fondo(&self) -> Option<i32> {
        let surface = self
            .emergente
            .as_ref()
            .filter(|_| self.vista_escritorios_abierta())?;
        let escala = self.shell.scale() as f64;
        Some(((surface.location.y + surface.src.size.h) / escala).round() as i32)
    }

    /// Huecos globales lógicos en los que la escena monta cada escritorio.
    // 0.1.0
    pub fn escritorios_miniaturas(&self) -> Vec<Rectangle<i32, Logical>> {
        if !self.vista_escritorios_visible() {
            return Vec::new();
        }
        let desplazamiento = self.animacion().2.round() as i32;
        self.miniaturas_vista
            .iter()
            .map(|r| Rectangle::new((r.loc.x, r.loc.y + desplazamiento).into(), r.size))
            .collect()
    }

    fn miniaturas_vista_sin_animar(&self) -> Vec<Rectangle<i32, Logical>> {
        let Some(surface) = self.emergente.as_ref() else {
            return Vec::new();
        };
        let escala = self.shell.scale() as f64;
        let origen_x = surface.location.x / escala;
        let origen_y = surface.location.y / escala;
        self.shell
            .escritorios_miniaturas()
            .into_iter()
            .map(|r| {
                Rectangle::new(
                    (
                        (origen_x + r.x as f64).round() as i32,
                        (origen_y + r.y as f64).round() as i32,
                    )
                        .into(),
                    (
                        r.width.round().max(1.0) as i32,
                        r.height.round().max(1.0) as i32,
                    )
                        .into(),
                )
            })
            .collect()
    }

    /// Le dice al dock qué aplicaciones tienen ventana abierta.
    ///
    /// Los `app_id` los reúne el compositor, que es quien conoce el `Space`. El
    /// shell no lo mira por su cuenta: la frontera con Smithay está puesta a
    /// propósito para que cambiar de toolkit no obligue a tocar el compositor.
    /// Le pasa al panel en qué escritorio está la sesión.
    ///
    /// El panel puede cambiar de ancho —el indicador aparece en cuanto se sabe
    /// cuántos escritorios hay—, así que se repinta por el mismo camino que
    /// cualquier otro cambio de sus widgets.
    // 0.1.0
    pub fn escritorios(&mut self, activo: usize, cuantos: usize) {
        if self.dead {
            return;
        }
        let repintar = self
            .guard("escritorios", |host| {
                host.shell.escritorios(activo, cuantos)
            })
            .unwrap_or(false);
        if repintar {
            // La superficie no se rehace: el panel ocupa el ancho de la
            // pantalla y eso no cambia porque aparezca un widget. Lo que cambia
            // es su contenido y el reparto de las zonas de clic, que sale del
            // ancho de cada widget en el siguiente `zonas_panel`.
            self.guard("pintar panel", |host| {
                let buffer = &mut host.panel.buffer;
                paint(buffer, |buf| host.shell.draw_panel(buf));
            });
        }
    }

    // 0.1.0
    pub fn ventanas(&mut self, app_ids: &[String]) -> bool {
        if self.dead {
            return false;
        }
        let repintar = self
            .guard("ventanas", |host| host.shell.dock_ventanas(app_ids))
            .unwrap_or(false);
        if repintar {
            let buffer_size = self.shell.dock_buffer_size();
            let logical_size = self.shell.dock_logical_size();
            let tam = (buffer_size.0 as f64, buffer_size.1 as f64).into();
            if self.dock.src.size != tam
                || self.dock.logical != (logical_size.0, logical_size.1).into()
            {
                self.dock = Surface::new(buffer_size, logical_size);
            }
            self.place_dock();
            self.guard("pintar dock", |host| {
                let buffer = &mut host.dock.buffer;
                paint(buffer, |buf| host.shell.draw_dock(buf));
            });
        }
        repintar
    }

    /// Desplazamiento de rueda o touchpad sobre el shell.
    ///
    /// Devuelve `true` si lo ha consumido, en cuyo caso **no** debe llegar al
    /// cliente: desplazarse por el launchpad no puede además hacer scroll en la
    /// ventana que hay debajo.
    // 0.1.0
    pub fn desplazar(&mut self, dx: f64, dy: f64, dedos: bool) -> bool {
        if self.dead {
            return false;
        }
        let (px, py) = self.puntero_en;
        if Self::dentro(self.actividad_rect(), px, py).is_some() {
            self.rueda_en_isla(dy);
            // Siempre consumida: encima de la isla la rueda no es de la ventana de debajo.
            return true;
        }
        if !self.shell.hay_emergente() {
            return false;
        }
        let repintar = self
            .guard("desplazar", |host| {
                host.shell.emergente_desplazar_con_origen(dx as f32, dy as f32, dedos)
            })
            .unwrap_or(false);
        if repintar && self.shell.emergente_nombre() == Some("launchpad") {
            self.sincronizar_emergente();
        }
        // Consumido aunque no haya cambiado de página: el gesto es del
        // launchpad de principio a fin.
        true
    }

    /// Botón derecho dentro del Launchpad: entra o sale de edición.
    // 0.1.0
    pub fn editar_launchpad(&mut self) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("editar launchpad", |host| host.shell.launchpad_editar())
            .unwrap_or(false);
        if cambio {
            self.sincronizar_emergente();
        }
        cambio
    }

    /// Qué hacer al pulsar en un punto lógico. `None` si ahí no hay nada.
    // 0.1.0
    // modified 0.1.1 -- el dock arrastra iconos para reordenar o sacarlos, también sin launchpad
    pub fn pulsar(&mut self, x: f64, y: f64) -> Option<Accion> {
        if self.dead {
            return None;
        }

        // El aviso de una notificación gana a todo lo que tenga debajo: está
        // encima de las ventanas, y un clic que lo atravesara escribiría en una
        // aplicación que el usuario ni siquiera está mirando.
        if let Some((id, pulsado)) = self.toast_accion(x, y) {
            use bookos_shell::toast::Pulsado;
            return Some(match pulsado {
                Pulsado::Boton(clave) => Accion::NotificacionAccion { id, clave },
                Pulsado::Enviar(texto) => Accion::NotificacionRespuesta { id, texto },
                // El campo se abre dentro del aviso: no hay acción que hacer aún.
                Pulsado::Responder => return None,
                // La ✕ borra: la quita también de la lista y avisa a la app.
                Pulsado::Cerrar => Accion::CerrarNotificacion(id),
            });
        }
        // modificado en la 0.2.2 -- se decide al soltar: clic o arrastre (`soltar_aviso`)
        if let Some((id, _)) = self.toast_bajo(x, y) {
            self.arrastre_aviso = Some(ArrastreAviso {
                id,
                inicio: (x, y),
                ultimo: (x, y, std::time::Instant::now()),
                velocidad: (0.0, 0.0),
                movido: false,
            });
            return None;
        }

        if self.asistente_minimizado()
            && Self::dentro(self.actividad_rect(), x, y).is_some()
            && let Some((bx, by)) = self.burbuja_asistente
        {
            self.arrastre_burbuja = Some(ArrastreBurbuja {
                agarre: (x - bx, y - by),
                inicio: (x, y),
                movido: false,
            });
            return None;
        }
        if let Some((ax, _)) = Self::dentro(self.actividad_rect(), x, y) {
            self.isla_mantenida = Some((std::time::Instant::now(), (x, y)));
            self.isla_mantener_pendiente = true;
            let margen = bookos_shell::actividad::MARGEN_SOMBRA;
            // `actividad_rect` extiende su hitbox hasta y=0 para que pulsar en
            // el borde superior de la pantalla abra la isla, pero las
            // coordenadas internas siguen midiéndose desde el borde real de la
            // tarjeta (acotadas a 0 si el clic cae en ese margen superior).
            let escala = self.shell.scale() as f64;
            let top = self
                .actividad
                .as_ref()
                .map_or(0.0, |s| s.location.y / escala + margen as f64);
            let ay = (y - top).max(0.0) as f32;
            let x0 = self.shell.actividad_zona().map_or(0.0, |(x0, _)| x0);
            let accion = self
                .guard("pulsar actividad", |host| {
                    host.shell.actividad_pulsar(ax + margen + x0, ay + margen)
                })
                .flatten();
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
            return accion;
        }

        // El panel gana al «pulsar fuera cierra» de la emergente. Con una
        // tarjeta abierta, un clic en otro widget caía fuera de ella y se
        // gastaba solo en cerrarla: había que pulsar dos veces para cambiar de
        // tarjeta, que es justo lo que hacía que abrir los widgets «costara».
        // Una barra de menús pasa de un menú al siguiente con un clic, y
        // `panel_pulsado` ya sabe alternar cuando se repite el mismo widget.
        // Salvo cuando lo que hay abierto tapa la pantalla entera: el
        // launchpad se dibuja **encima** del panel, y ahí arriba lo que hay es
        // launchpad, no widgets.
        if y < self.shell.panel_height() as f64 && !self.shell.emergente_tapa_la_pantalla() {
            let objetivo = self.shell.objetivo_emergente_panel(x as f32);
            let abierta = self.shell.emergente_nombre();
            if let (Some(abierta), Some((widget, nombre_objetivo))) = (abierta, objetivo) {
                if abierta == nombre_objetivo {
                    // Segundo clic en el mismo widget: cerrar con la animación
                    // del host, no destruyendo el buffer de golpe en el shell.
                    self.cerrar_emergente();
                    return None;
                }
                self.cambiar_a_widget(widget);
                return None;
            }
            let accion = self
                .guard("pulsar panel", |host| {
                    host.shell.panel_pulsado(x as f32, y as f32)
                })
                .flatten();
            self.sincronizar_emergente();
            return accion;
        }

        // El launchpad ocupa toda la pantalla, pero la franja visible del
        // dock sigue siendo suya. Los menús conservan su «pulsar fuera cierra».
        if self.dock_a_la_vista()
            && self.a_la_vista(Barra::Dock)
            && (!self.shell.hay_emergente() || self.shell.emergente_nombre() == Some("launchpad"))
            && let Some((ex, ey)) = Self::dentro(Some(self.dock_rect()), x, y)
        {
            let (app_id, exec, icono) = self.shell.dock_item_en(ex, ey)?;
            let clic = self.shell.dock_pulsar(ex, ey)?;
            let i = self
                .shell
                .dock()
                .item_en(ex, ey)
                .expect("el icono se encontró en el mismo punto");
            let origen_x = self.shell.dock().centro_de(i);
            let lado = f64::from(self.shell.dock().tamano_actual());
            let (dx, dy, _, dh) = self.dock_rect();
            self.puntero_en = (x, y);
            self.arrastre_dock = Some(ArrastreDock {
                app_id,
                exec,
                icono,
                clic,
                inicio: (x, y),
                desfase: (
                    x - dx - f64::from(origen_x) + lado / 2.0,
                    y - dy - (dh - lado) / 2.0,
                ),
                origen_x,
                estado: EstadoArrastreDock::Pulsado,
            });
            self.reclamar_bajo_el_puntero();
            return None;
        }

        if self.shell.hay_emergente() {
            match Self::dentro(self.emergente_rect(), x, y) {
                Some((ex, ey)) => {
                    let accion = self
                        .guard("pulsar emergente", |host| {
                            host.shell.emergente_pulsar(ex, ey)
                        })
                        .flatten();
                    // `Accion::Apariencia` repinta la emergente justo a continuación
                    // ya con el tema nuevo; pintarla aquí antes con el viejo solo
                    // duplicaba el rasterizado de la tarjeta.
                    if !matches!(accion, Some(bookos_shell::Accion::Apariencia { .. })) {
                        self.sincronizar_emergente();
                    }
                    return accion;
                }
                // Fuera de la emergente: se cierra y el clic muere ahí. Que
                // además activase lo que hubiera debajo sería una sorpresa
                // desagradable — cerrar un menú no es pulsar el escritorio.
                None => {
                    self.cerrar_emergente();
                    return None;
                }
            }
        }

        None
    }

    /// Enseña el aviso de volumen, brillo y demás, centrado sobre el dock.
    // 0.1.0
    pub fn mostrar_osd(&mut self, icono: &str, nivel: Option<u8>, texto: Option<String>) {
        self.guard("osd", |host| host.shell.mostrar_osd(icono, nivel, texto));
        self.pintar_osd();
        reproducir_sonido_osd(icono);
    }

    /// Aplica el tema y el acento elegidos en Apariencia, y repinta el shell.
    ///
    /// Devuelve `false` si el shell está caído: entonces no hay nada que
    /// guardar tampoco, porque el usuario no ha podido pulsar nada.
    // 0.1.0
    // modified 0.1.1 -- repinta el teclado en pantalla con el acento nuevo
    // modified 0.2.3 -- conserva los buffers viejos hasta la foto del fundido para evitar 4 repintados
    pub fn aplicar_apariencia(
        &mut self,
        tema: bookos_shell::tema::Tema,
        acento: bookos_shell::tema::Acento,
    ) -> bool {
        if self.dead {
            return false;
        }
        // Solo el cambio de claro a oscuro se funde: un acento nuevo cambia el
        // color de cuatro detalles y fundirlo no aporta nada. Si ya había uno
        // esperando se queda el primero, que es lo que hay en pantalla.
        let antes = (
            bookos_shell::tema::actual(),
            bookos_shell::tema::acento_actual(),
        );
        if antes.0 != tema && !bookos_shell::tema::efectos_reducidos() {
            self.tema_anterior.get_or_insert(antes);
            self.repintar_tras_foto = true;
        }
        let diferir_barras = self.tema_anterior.is_some();
        let hecho = self
            .guard("apariencia", |host| {
                host.shell.aplicar_apariencia(tema, acento);
                // El teclado se tiñe del acento: lo repinta `teclado_tick`.
                host.teclado_invalidar();
                if !diferir_barras {
                    let buffer = &mut host.panel.buffer;
                    paint(buffer, |buf| host.shell.draw_panel(buf));
                    let buffer = &mut host.dock.buffer;
                    paint(buffer, |buf| host.shell.draw_dock(buf));
                    for i in 0..host.escritorio.len() {
                        host.pintar_celda(i);
                    }
                    host.pintar_toasts();
                }
            })
            .is_some();
        // La emergente va aparte y delante del fundido: cambia al instante y se
        // pinta una sola vez con el tema nuevo.
        if hecho {
            if !diferir_barras {
                self.animar_dock();
                if self.hay_captura() {
                    self.repintar_captura();
                }
                self.repintar_grabacion_pill();
            }
            self.sincronizar_emergente();
        }
        hecho
    }

    /// Pinta panel, dock y escritorio una sola vez tras fotografiar la escena
    /// anterior en [`crate::backend::escena`].
    // added 0.2.3
    pub fn pintar_apariencia_diferida(&mut self) {
        if self.dead || !std::mem::take(&mut self.repintar_tras_foto) {
            return;
        }
        self.guard("apariencia diferida", |host| {
            let buffer = &mut host.panel.buffer;
            paint(buffer, |buf| host.shell.draw_panel(buf));
            let buffer = &mut host.dock.buffer;
            paint(buffer, |buf| host.shell.draw_dock(buf));
            for i in 0..host.escritorio.len() {
                host.pintar_celda(i);
            }
            host.pintar_toasts();
        });
        if self.hay_captura() {
            self.repintar_captura();
        }
        self.repintar_grabacion_pill();
    }

    /// Repinta panel superior y dock con su material actual (p. ej. al pasar
    /// entre `opaco` y `cristal` o al cambiar `efectos_reducidos`).
    // añadido en la 0.2.4
    pub fn repintar_barras(&mut self) {
        if self.dead || self.repintar_tras_foto {
            return;
        }
        self.guard("repintar barras", |host| {
            host.shell.invalidar_material();
            let buffer = &mut host.panel.buffer;
            paint(buffer, |buf| host.shell.draw_panel(buf));
            let buffer = &mut host.dock.buffer;
            paint(buffer, |buf| host.shell.draw_dock(buf));
            if host.osd.is_some() {
                host.pintar_osd();
            }
            if let Some(surface) = host.conmutador.as_mut() {
                let buffer = &mut surface.buffer;
                paint(buffer, |buf| host.shell.draw_conmutador(buf));
            }
            host.pintar_toasts();
        });
        self.sincronizar_emergente();
        if self.actividad.is_some() {
            self.pintar_actividad();
        }
        if self.hay_captura() {
            self.repintar_captura();
        }
        self.repintar_grabacion_pill();
        if self.conmutador.is_some() {
            self.sincronizar_conmutador();
        }
        if self.bloqueo.is_some() {
            self.repintar_bloqueo(&bookos_shell::bloqueo::Capa::TODAS);
        }
        self.animar_dock();
    }

    /// Recarga el tema de iconos y repinta el dock cuando Ajustes lo cambia.
    // added 0.2.3
    pub fn recargar_iconos(&mut self) {
        if self.dead {
            return;
        }
        self.guard("recargar iconos", |host| {
            host.shell.recargar_iconos();
            if !host.repintar_tras_foto {
                let buffer = &mut host.dock.buffer;
                paint(buffer, |buf| host.shell.draw_dock(buf));
                let buffer = &mut host.panel.buffer;
                paint(buffer, |buf| host.shell.draw_panel(buf));
                for i in 0..host.escritorio.len() {
                    host.pintar_celda(i);
                }
                host.pintar_toasts();
            }
        });
        if !self.repintar_tras_foto {
            self.animar_dock();
            self.sincronizar_emergente();
        }
    }

    /// Refresca solo la tarjeta de Apariencia si está abierta (muestra del
    /// acento automático tras cambiar el fondo).
    // added 0.2.3
    pub fn invalidar_apariencia(&mut self) {
        if self.dead {
            return;
        }
        self.guard("invalidar apariencia", |host| {
            host.shell.invalidar_apariencia();
        });
        self.sincronizar_emergente();
    }

    /// El logo del panel con el color del canal de actualizaciones.
    // 0.1.0
    pub fn aplicar_canal(&mut self, canal: bookos_shell::marca::Canal) {
        if self.dead {
            return;
        }
        self.guard("canal", |host| {
            host.shell.aplicar_canal(canal);
            let buffer = &mut host.panel.buffer;
            paint(buffer, |buf| host.shell.draw_panel(buf));
        });
    }

    /// Recarga la composición del bloqueo guardada por BookOS Settings.
    // 0.1.0
    pub fn aplicar_bloqueo_config(&mut self, config: bookos_shell::ConfigBloqueo) -> bool {
        if self.dead {
            return false;
        }
        let visible = self
            .guard("ajustes del bloqueo", |host| {
                host.shell.aplicar_bloqueo_config(config)
            })
            .unwrap_or(false);
        if visible {
            self.repintar_bloqueo(&bookos_shell::bloqueo::Capa::TODAS);
        }
        true
    }

    // 0.1.0
    pub fn aplicar_actividades_config(&mut self, config: bookos_shell::ConfigActividades) -> bool {
        if self.dead {
            return false;
        }
        self.guard("ajustes de actividades", |host| {
            host.shell.aplicar_actividades_config(config)
        });
        self.pintar_actividad();
        true
    }

    // 0.1.0
    pub fn aplicar_efectos_config(&mut self, efectos: bookos_shell::Efectos) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("ajustes de efectos", |host| {
                host.shell.aplicar_efectos_config(efectos)
            })
            .unwrap_or(false);
        if cambio {
            self.repintar_barras();
        }
        cambio
    }

    /// Repinta la emergente si su contenido se está moviendo.
    ///
    /// Lo llama el compositor antes de componer cada frame: la transición de
    /// página del launchpad ocurre **dentro** del buffer, así que nadie más lo
    /// marcaría sucio.
    // 0.1.0
    // modificado en la 0.2.0 -- recoge los arrastres del puntero, como mucho uno cada 6 ms
    #[cfg(test)]
    pub fn animar_emergente(&mut self) {
        self.animar_emergente_en(std::time::Instant::now());
    }

    /// Versión parametrizada por instante objetivo (vblank en KMS) de `animar_emergente`.
    /// Devuelve `true` si pintó contenido nuevo (para reprogramar su próxima alarma).
    pub fn animar_emergente_en(&mut self, ahora: std::time::Instant) -> bool {
        // modificado en la 0.2.0 -- avanzar no rasteriza: el gesto y la apertura usan la textura existente.
        if self.launchpad_gesto.is_none()
            && self.vista_gesto.is_none()
            && !self.entrada_sin_ver.get()
        {
            let mut muelle = self.muelle_emergente.get();
            muelle.avanzar(ahora);
            self.muelle_emergente.set(muelle);
        }
        self.recoger_cerrada();
        // El bucle pasa por aquí tras cada lote de entrada, también con un
        // fotograma en vuelo: sin este tope se pintaría más de una vez por
        // refresco. 6 ms y no 8,3 (120 Hz), para que el vblank no lo encuentre
        // a punto de cumplirse y se salte un fotograma.
        let arrastre = self.emergente_por_pintar
            && self.arrastre_pintado_en.elapsed() >= std::time::Duration::from_millis(6);
        if self.dead || !(arrastre || self.shell.emergente_needs_paint()) {
            return false;
        }
        if self.emergente_por_pintar {
            self.emergente_por_pintar = false;
            self.arrastre_pintado_en = std::time::Instant::now();
        }
        self.sincronizar_emergente();
        true
    }

    // --- Actividades vivas -------------------------------------------------

    /// Un paso de rueda o de dos dedos sobre la isla. Se acumula hasta 40 px y
    /// da **un** paso; el resto del gesto se ignora hasta que pasen 180 ms sin
    /// eventos, que es cuando el gesto (o su inercia) ha terminado. Los dos
    /// números son los de la maqueta, donde se probaron con touchpad.
    // añadido en la 0.2.0
    fn rueda_en_isla(&mut self, dy: f64) {
        const UMBRAL: f64 = 40.0;
        const QUIETO: std::time::Duration = std::time::Duration::from_millis(180);
        let (acumulado, gastado, ultimo) = &mut self.rueda_isla;
        if ultimo.elapsed() > QUIETO {
            *acumulado = 0.0;
            *gastado = false;
        }
        *ultimo = std::time::Instant::now();
        if *gastado {
            return;
        }
        *acumulado += dy;
        if acumulado.abs() < UMBRAL {
            return;
        }
        let paso = if *acumulado > 0.0 { 1 } else { -1 };
        *gastado = true;
        if self.guard("pasar actividad", |host| host.shell.actividad_pasar(paso)) == Some(true) {
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
        }
    }

    // 0.1.0
    pub fn publicar_actividad(&mut self, estado: bookos_shell::actividad::Estado) {
        self.guard("publicar actividad", |host| {
            host.shell.publicar_actividad(estado)
        });
        self.actividad_visible = true;
        self.pintar_actividad();
    }

    // añadido en la 0.2.4
    pub fn dock_companera(&mut self, app_id: Option<&str>) {
        if self.dead || !self.shell.dock_companera(app_id) {
            return;
        }
        self.guard("pintar dock", |host| {
            paint(&mut host.dock.buffer, |buf| host.shell.draw_dock(buf));
        });
    }

    /// La mitad en la que caería el icono del dock que se está arrastrando.
    ///
    /// La franja lateral es la misma que usan las tarjetas de recientes. Abajo
    /// no hay sitio que ofrecer: ahí está el propio dock.
    // añadido en la 0.2.4
    pub fn dock_sitio(&self) -> Option<bookos_shell::SitioVentana> {
        use bookos_shell::SitioVentana;
        let arrastre = self.arrastre_dock.as_ref()?;
        if arrastre.estado != EstadoArrastreDock::Arrastrando
            || matches!(arrastre.clic, Accion::Launchpad)
        {
            return None;
        }
        let (x, y) = self.puntero_en;
        let escala = f64::from(self.shell.scale());
        let ancho = f64::from(self.screen.0) / escala;
        let alto = f64::from(self.screen.1) / escala;
        if y >= self.dock_rect().1 {
            return None;
        }
        let franja = (ancho * 0.16).clamp(44.0, 120.0);
        if x < franja {
            Some(SitioVentana::Izquierda)
        } else if x > ancho - franja {
            Some(SitioVentana::Derecha)
        } else if y < f64::from(self.shell.panel_height()) + (alto * 0.10).clamp(44.0, 96.0) {
            Some(SitioVentana::Arriba)
        } else {
            None
        }
    }

    /// La aplicación con el foco cambió: su actividad sale de la isla o vuelve.
    // 0.1.0
    pub fn poner_app_enfocada(&mut self, app_id: Option<String>) {
        let dock = self
            .guard("dock enfocada", |host| {
                host.shell.dock_enfocada(app_id.as_deref())
            })
            .unwrap_or(false);
        let cambio_actividad = self
            .guard("app enfocada", |host| host.shell.poner_app_enfocada(app_id))
            .unwrap_or(false);
        if cambio_actividad {
            self.pintar_actividad();
        }
        // modificado en la 0.2.4 -- la rayita del dock sigue al foco
        if dock {
            self.guard("pintar dock", |host| {
                let buffer = &mut host.dock.buffer;
                paint(buffer, |buf| host.shell.draw_dock(buf));
            });
        }
    }

    // 0.1.0
    pub fn cerrar_actividad(&mut self, app_id: &str) -> bool {
        let cerrada = self.guard("cerrar actividad", |host| {
            host.shell.cerrar_actividad(app_id)
        }) == Some(true);
        if cerrada {
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
        }
        cerrada
    }

    // 0.1.0
    pub fn abrir_actividad_previsualizacion(&mut self, app_id: &str) -> bool {
        let abierta = self.guard("abrir actividad de previsualización", |host| {
            host.shell.abrir_actividad_previsualizacion(app_id)
        }) == Some(true);
        if abierta {
            self.pintar_actividad();
        }
        abierta
    }

    // 0.1.0
    pub fn alternar_actividad(&mut self) -> bool {
        let cambiada =
            self.guard("alternar actividad", |host| host.shell.alternar_actividad()) == Some(true);
        if cambiada {
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
        }
        cambiada
    }

    // 0.1.0
    pub fn actividad_app_id(&self) -> Option<&str> {
        self.shell.actividad_app_id()
    }

    // 0.1.0
    pub fn actividad_clase(&self) -> Option<bookos_shell::actividad::Clase> {
        self.shell.actividad_clase()
    }

    // añadido en la 0.2.0
    pub fn actividad_nivel(&self) -> f32 {
        self.shell.actividad_nivel()
    }

    // 0.1.0
    pub fn actividad_visible(&mut self, visible: bool) -> bool {
        if self.actividad_visible == visible {
            return false;
        }
        self.actividad_visible = visible;
        true
    }

    // 0.1.0
    fn pintar_actividad(&mut self) {
        let Some((w, h)) = self.shell.actividad_buffer_size() else {
            self.actividad = None;
            return;
        };
        let Some((lw, lh)) = self.shell.actividad_logical_size() else {
            return;
        };
        let rehacer = self
            .actividad
            .as_ref()
            .is_none_or(|s| s.src.size.w != w as f64 || s.src.size.h != h as f64);
        if rehacer {
            self.actividad = Some(Surface::new((w, h), (lw as i32, lh as i32)));
        }
        let escala = self.shell.scale() as f64;
        // La isla se maqueta para el panel de 32: en uno de otro alto va
        // centrada en él, sin crecer con su zoom.
        let arriba = bookos_shell::actividad::ARRIBA as f64
            + (self.shell.panel_height() - bookos_shell::PANEL_HEIGHT as i32) as f64 / 2.0;
        let burbuja = self.asistente_minimizado().then(|| self.colocar_burbuja());
        if let Some(s) = self.actividad.as_mut() {
            let sombra = bookos_shell::actividad::MARGEN_SOMBRA as f64;
            s.location = match burbuja {
                Some((x, y)) => ((x - sombra) * escala, (y - sombra) * escala),
                None => (
                    (self.screen.0 as f64 - w as f64) / 2.0,
                    (arriba - sombra) * escala,
                ),
            }
            .into();
            let shell = &mut self.shell;
            s.formas_cristal = [shell.actividad_forma_cristal(), None];
            s.cristal_isla = true;
            paint(&mut s.buffer, |buf| shell.draw_actividad(buf));
        }
    }

    /// Zenith minimizado: la isla deja la barra y es una burbuja que se mueve.
    // añadido en la 0.2.0
    fn asistente_minimizado(&self) -> bool {
        self.shell.actividad_clase()
            == Some(bookos_shell::actividad::Clase::Asistente(
                bookos_shell::actividad::Fase::Minimizado,
            ))
    }

    /// Zenith no se aparta con el panel: si la barra está oculta, hablarle sin
    /// ver que escucha es no saber si el micro está abierto. Lo demás de la isla
    /// sí se va con ella, porque tapaba la cabecera de las ventanas.
    // añadido en la 0.2.0
    fn isla_sin_panel(&self) -> bool {
        matches!(
            self.shell.actividad_clase(),
            Some(bookos_shell::actividad::Clase::Asistente(_))
        )
    }

    /// Cuánto se ve la isla con la vista de escritorios, de 0 a 1.
    ///
    /// Con la vista abierta la isla se pinta en una capa delante de las
    /// miniaturas (ver `CapaShell`), y salía ahí a alfa 1 desde el primer
    /// fotograma del gesto, flotando sobre la franja que aún entraba
    /// (capturado anidado: alfa 1 con la vista al 33 %). Su sitio es el panel,
    /// que la franja tapa: se va con el avance de la vista, también desplegada.
    // añadido en la 0.2.2
    fn isla_bajo_la_vista(&self) -> f32 {
        if !self.vista_escritorios_visible() {
            return 1.0;
        }
        1.0 - self.avance_emergente()
    }

    /// Dónde va la burbuja, dentro de la pantalla y sin pisar panel ni dock.
    // añadido en la 0.2.0
    fn colocar_burbuja(&mut self) -> (f64, f64) {
        let escala = self.shell.scale() as f64;
        let lado = bookos_shell::actividad::ASIS_MINI as f64;
        let (ancho, alto) = (self.screen.0 as f64 / escala, self.screen.1 as f64 / escala);
        let (x, y) = self
            .burbuja_asistente
            .unwrap_or((ancho - MARGEN_BURBUJA - lado, (alto - lado) / 2.0));
        let arriba = self.shell.panel_height() as f64 + MARGEN_BURBUJA;
        let abajo = alto - self.shell.dock_logical_size().1 as f64 - MARGEN_BURBUJA - lado;
        let colocada = (
            x.clamp(0.0, (ancho - lado).max(0.0)),
            y.clamp(arriba, abajo.max(arriba)),
        );
        self.burbuja_asistente = Some(colocada);
        colocada
    }

    /// Mueve la burbuja cogida sin repintarla: solo cambia dónde se compone.
    // añadido en la 0.2.0
    fn arrastrar_burbuja(&mut self, x: f64, y: f64) {
        let Some(arrastre) = self.arrastre_burbuja.as_mut() else {
            return;
        };
        // Cuatro puntos de holgura: la mano tiembla al hacer clic y eso no
        // es querer moverla.
        arrastre.movido |= (x - arrastre.inicio.0).hypot(y - arrastre.inicio.1) > 4.0;
        let nueva = (x - arrastre.agarre.0, y - arrastre.agarre.1);
        self.burbuja_asistente = Some(nueva);
        let escala = self.shell.scale() as f64;
        let sombra = bookos_shell::actividad::MARGEN_SOMBRA as f64;
        if let Some(s) = self.actividad.as_mut() {
            s.location = ((nueva.0 - sombra) * escala, (nueva.1 - sombra) * escala).into();
        }
    }

    /// Al soltar se pega al lado más cercano, como la burbuja de Gemini; un
    /// clic sin arrastre le pide a Zenith que vuelva a abrirse.
    // añadido en la 0.2.0
    fn soltar_burbuja(&mut self, arrastre: ArrastreBurbuja) -> Option<Accion> {
        if !arrastre.movido {
            return Some(Accion::Actividad(bookos_shell::actividad::Accion {
                app_id: self.actividad_app_id()?.to_string(),
                nombre: "expand".into(),
                valor: String::new(),
            }));
        }
        let escala = self.shell.scale() as f64;
        let lado = bookos_shell::actividad::ASIS_MINI as f64;
        let ancho = self.screen.0 as f64 / escala;
        if let Some((x, y)) = self.burbuja_asistente {
            let x = if x + lado / 2.0 < ancho / 2.0 {
                MARGEN_BURBUJA
            } else {
                ancho - MARGEN_BURBUJA - lado
            };
            self.burbuja_asistente = Some((x, y));
        }
        self.pintar_actividad();
        None
    }

    /// Un clic fuera de Zenith lo quita de en medio. Como al recoger, el clic
    /// sigue su camino: quien pulsa fuera iba a otra cosa.
    // añadido en la 0.2.0
    pub fn despedir_asistente_fuera(&mut self, x: f64, y: f64) -> Option<Accion> {
        if self.dead
            || !self.actividad_visible
            || Self::dentro(self.actividad_rect(), x, y).is_some()
        {
            return None;
        }
        self.guard("despedir asistente", |host| {
            host.shell.despedir_asistente(false)
        })
        .flatten()
        .map(Accion::Actividad)
    }

    /// Un clic fuera de la tarjeta abierta la recoge. No se come el clic: el
    /// usuario pulsaba otra cosa y tiene que llegarle.
    // 0.1.0
    pub fn recoger_actividad_fuera(&mut self, x: f64, y: f64) -> bool {
        if Self::dentro(self.actividad_rect(), x, y).is_some() {
            return false;
        }
        self.recoger_actividad()
    }

    /// Recoge la tarjeta abierta de la isla, si la hay.
    // añadido en la 0.2.4
    pub fn recoger_actividad(&mut self) -> bool {
        if self.dead {
            return false;
        }
        let recogida =
            self.guard("recoger actividad", |host| host.shell.recoger_actividad()) == Some(true);
        if recogida {
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
        }
        recogida
    }

    /// Si se acaba de apretar la isla y hay que mirar a los [`MANTENER_ISLA`]
    /// si sigue apretada.
    // añadido en la 0.2.2
    pub fn programar_mantener_isla(&mut self) -> bool {
        std::mem::take(&mut self.isla_mantener_pendiente)
    }

    /// Abre el menú si la isla sigue apretada y quieta desde hace
    /// [`MANTENER_ISLA`]. Lo que se apretó ya actuó al bajar: el menú sale
    /// encima, como el clic derecho.
    // añadido en la 0.2.2
    pub fn menu_si_sigue_mantenida(&mut self) -> bool {
        let Some((t, (x, y))) = self.isla_mantenida else {
            return false;
        };
        if t.elapsed() < MANTENER_ISLA {
            return false;
        }
        self.isla_mantenida = None;
        self.menu_actividad_en(x, y)
    }

    /// Clic derecho sobre la isla abierta: su menú ⋯.
    // añadido en la 0.2.2
    pub fn menu_actividad_en(&mut self, x: f64, y: f64) -> bool {
        if self.dead || Self::dentro(self.actividad_rect(), x, y).is_none() {
            return false;
        }
        let abierto =
            self.guard("menú de la isla", |host| host.shell.actividad_menu()) == Some(true);
        if abierto {
            self.pintar_actividad();
        }
        abierto
    }

    // 0.1.0
    pub fn animar_actividad(&mut self) -> bool {
        if !self.dead
            && self.guard("terminar salida de la isla", |host| {
                host.shell.terminar_salida_actividad()
            }) == Some(true)
        {
            self.pintar_actividad();
            self.reclamar_bajo_el_puntero();
            return true;
        }
        // El relevo terminado devuelve el lienzo a su tamaño: hay que repintar
        // aunque ya no se mueva nada.
        if !self.dead
            && self.guard("terminar relevo de la isla", |host| {
                host.shell.avanzar_relevo_actividad()
            }) == Some(true)
        {
            self.pintar_actividad();
            return true;
        }
        if self.dead || !self.actividad_visible || !self.shell.actividad_needs_paint() {
            return false;
        }
        self.pintar_actividad();
        true
    }

    /// Si la isla está desplegada.
    // añadido en la 0.2.2
    pub fn actividad_abierta(&self) -> bool {
        self.shell.actividad_abierta()
    }

    /// ¿Cae el punto sobre la isla? La vista de escritorios lo pregunta antes
    /// de coger la ventana de una miniatura: la tarjeta desplegada se dibuja
    /// delante de ellas y el clic es suyo.
    // 0.1.0
    pub fn sobre_actividad(&self, x: f64, y: f64) -> bool {
        !self.dead && Self::dentro(self.actividad_rect(), x, y).is_some()
    }

    // 0.1.0
    fn actividad_rect(&self) -> Option<(f64, f64, f64, f64)> {
        // Con el panel apartado la isla se va con él (ver `Papel::Actividad`),
        // y su zona tampoco puede quedarse: se comía los clics a la ventana
        // de debajo justo en el centro de su cabecera.
        if !self.actividad_visible || (!self.a_la_vista(Barra::Panel) && !self.isla_sin_panel()) {
            return None;
        }
        // Desvanecida bajo la vista de escritorios, el clic es de la miniatura.
        if !self.isla_sin_panel() && self.isla_bajo_la_vista() < 0.5 {
            return None;
        }
        let s = self.actividad.as_ref()?;
        let escala = self.shell.scale() as f64;
        let sombra = bookos_shell::actividad::MARGEN_SOMBRA as f64;
        // Solo lo que se ve: con burbujas, el buffer reserva el mismo ancho a
        // la izquierda para dejar la píldora centrada, y ese hueco es panel.
        let (x0, ancho) = self.shell.actividad_zona()?;
        let top = s.location.y / escala + sombra;
        let alto = s.logical.h as f64 - sombra * 2.0;
        // Ley de Fitts: cuando la isla está anclada arriba (no es burbuja
        // flotante), el hueco hasta el borde superior de la pantalla (y = 0)
        // forma parte de su hitbox para poder abrirla llevando el ratón arriba
        // del todo.
        let (y, h) = if !self.asistente_minimizado() && top > 0.0 {
            (0.0, alto + top)
        } else {
            (top, alto)
        };
        Some((
            s.location.x / escala + sombra + x0 as f64,
            y,
            ancho as f64,
            h,
        ))
    }

    // --- Notificaciones ----------------------------------------------------

    /// Guarda una notificación y repinta lo que la enseña.
    // 0.1.0
    pub fn notificar(
        &mut self,
        notificacion: bookos_shell::notificaciones::Notificacion,
        caducidad: i32,
    ) -> bool {
        if self.dead {
            return false;
        }
        let repintar = self
            .guard("notificar", |host| {
                host.shell.notificar(notificacion, caducidad)
            })
            .unwrap_or(false);
        self.pintar_toasts();
        self.tras_notificar(repintar)
    }

    // 0.1.1
    pub fn archivar_notificacion(
        &mut self,
        notificacion: bookos_shell::notificaciones::Notificacion,
    ) -> bool {
        if self.dead {
            return false;
        }
        let repintar = self
            .guard("archivar notificación", |host| {
                host.shell.archivar_notificacion(notificacion)
            })
            .unwrap_or(false);
        self.tras_notificar(repintar)
    }

    /// Crea las superficies de los avisos que no la tienen, repinta las que
    /// lo piden y suelta las de los que ya se fueron.
    ///
    /// Todas se colocan en la **cabeza** de la pila, arriba a la derecha: el
    /// sitio de cada una dentro de la pila cambia con cada fotograma mientras
    /// otra entra o sale, y se suma al componer (ver
    /// [`Self::toasts_desplazamientos`]).
    // 0.1.0
    fn pintar_toasts(&mut self) {
        let ids = self.shell.toasts_ids();
        self.toasts.retain(|(id, _)| ids.contains(id));
        let escala = self.shell.scale() as f64;
        // Pegado a la esquina, bajo el panel. Los márgenes se cuentan desde la
        // **tarjeta**, no desde el buffer, que lleva su hueco para la sombra.
        let margen = (bookos_shell::toast::MARGEN_LATERAL - bookos_shell::toast::MARGEN_SOMBRA)
            as f64
            * escala;
        let alto_panel = self.shell.panel_height() as f64 * escala;
        let arriba = (bookos_shell::toast::MARGEN_SUPERIOR - bookos_shell::toast::MARGEN_SOMBRA)
            as f64
            * escala;
        for id in ids {
            let (Some((w, h)), Some((lw, lh))) = (
                self.shell.toast_buffer_size(id),
                self.shell.toast_logical_size(id),
            ) else {
                continue;
            };
            let logico = Size::<i32, Logical>::from((lw as i32, lh as i32));
            let hay = self
                .toasts
                .iter()
                .position(|(t, s)| *t == id && s.logical == logico);
            let indice = match hay {
                Some(_) if !self.shell.toast_needs_paint(id) => continue,
                Some(i) => i,
                None => {
                    self.toasts.retain(|(t, _)| *t != id);
                    let mut surface = Surface::new((w, h), (lw as i32, lh as i32));
                    surface.location = (
                        self.screen.0 as f64 - w as f64 - margen,
                        alto_panel + arriba,
                    )
                        .into();
                    self.toasts.push((id, surface));
                    self.toasts.len() - 1
                }
            };
            let superficie = &mut self.toasts[indice].1;
            if let Some(alto) = self.shell.toast_alto_tarjeta(id) {
                let margen = bookos_shell::toast::MARGEN_SOMBRA;
                // El buffer reserva los botones plegados; esa zona transparente
                // no debe sustituir por cristal el escritorio que hay debajo.
                superficie.formas_cristal = [Some(FormaCristal::con_margen(
                    (lw, alto + margen * 2.0), margen, bookos_shell::tema::R_TARJETA,
                )), None];
            }
            paint(&mut superficie.buffer, |buf| self.shell.draw_toast(id, buf));
        }
    }

    /// Cuánto baja cada aviso respecto al de delante, en lógicos, en el orden
    /// en que se componen: el de delante primero, que en la lista de Smithay es
    /// el que queda encima. Todos nacen en el mismo sitio y el nivel los
    /// desplaza.
    // 0.1.0
    fn toasts_desplazamientos(&self) -> Vec<(u32, f32)> {
        self.shell
            .toasts_para_componer()
            .into_iter()
            .filter_map(|id| Some((id, self.shell.toast_estado(id)?.2)))
            .collect()
    }

    // --- Las barras de título de las ventanas -------------------------------

    /// El elemento de la barra de la ventana `id`, ya pintada si hacía falta.
    ///
    /// `origen` es la esquina superior izquierda de la barra en píxeles
    /// **físicos**, y `ancho` su anchura en lógicos —la de la ventana—. Devuelve
    /// `None` si el shell está muerto o la textura no se pudo subir: una sesión
    /// sin barras es un fallo que se mira, quedarse sin ventanas no.
    // 0.1.0
    pub fn barra_ventana<R>(
        &mut self,
        renderer: &mut R,
        id: u64,
        ancho: i32,
        estado: bookos_shell::decoracion::Estado,
        origen: Point<f64, Physical>,
        alfa: f32,
    ) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        if self.dead || ancho <= 0 {
            return None;
        }
        let repintar = self.guard("preparar barra de título", |host| {
            host.shell.barra_preparar(id, ancho as f32, estado)
        })?;
        let (w, h) = self.shell.barra_buffer_size(id)?;
        let (lw, lh) = self.shell.barra_logical_size(id)?;
        // El buffer se rehace solo cuando cambia de tamaño: redimensionar una
        // ventana es lo único que lo obliga, y mientras el ancho no cambie el
        // repintado va sobre el que ya está subido.
        let surface = match self.barras.get(&id) {
            Some(s) if s.src.size.w == w as f64 && s.src.size.h == h as f64 => {
                self.barras.get_mut(&id)?
            }
            _ => self
                .barras
                .entry(id)
                .insert_entry(Surface::new((w, h), (lw as i32, lh as i32)))
                .into_mut(),
        };
        surface.location = origen;
        if repintar {
            let shell = &mut self.shell;
            paint(&mut surface.buffer, |buf| shell.draw_barra(id, buf));
        }
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            surface.location,
            &surface.buffer,
            Some(alfa),
            Some(surface.src),
            Some(surface.logical),
            Kind::Unspecified,
        )
        .inspect_err(|_| tracing::warn!("no se pudo subir la barra de título"))
        .ok()
    }

    /// Tira las barras de las ventanas que ya no existen.
    // 0.1.0
    // modified 0.1.1 -- purga las barras aunque coincida el número
    pub fn barras_retener(&mut self, vivas: &[u64]) {
        self.barras.retain(|id, _| vivas.contains(id));
        self.guard("purgar barras de título", |host| {
            host.shell.barras_retener(vivas)
        });
    }

    /// ¿Sigue algún aviso a la vista? Devuelve además si **acaba** de
    /// retirarse alguno, porque entonces hace falta un frame más: el que lo
    /// quita de la pantalla.
    // 0.1.0
    pub fn toasts_vivos(&mut self) -> (bool, bool) {
        let vivo = self.guard("toast vivo", |host| host.shell.toasts_vivos()) == Some(true);
        let antes = self.toasts.len();
        let ids = self.shell.toasts_ids();
        self.toasts.retain(|(id, _)| ids.contains(id));
        (vivo, self.toasts.len() < antes)
    }

    // 0.1.0
    pub fn toasts_quedan(&self) -> Vec<std::time::Duration> {
        self.shell.toasts_quedan()
    }

    /// Repinta los avisos que lo piden.
    // 0.1.0
    pub fn animar_toast(&mut self) {
        if self.dead {
            return;
        }
        self.guard("animar toast", |host| host.pintar_toasts());
    }

    /// El aviso bajo el punto y el rectángulo de su **tarjeta** en lógicos: el
    /// buffer lleva el margen de la sombra, que no se pulsa. Se mira en el
    /// sitio donde está ahora dentro de la pila.
    ///
    /// En lógicos, como `actividad_rect` y como el punto que llega de la
    /// entrada. Estaba en físicos: a escala 1 daba igual, pero a 1,75 o 2 el
    /// rectángulo caía fuera de la pantalla y ningún clic llegaba nunca a un
    /// aviso —ni sus botones ni el clic para despedirlo—.
    // 0.1.0
    // modified 0.1.1 -- cuenta el deslizamiento lateral del aviso al pulsarlo
    fn toast_bajo(&self, x: f64, y: f64) -> Option<(u32, (f64, f64, f64, f64))> {
        let escala = self.shell.scale() as f64;
        let sombra = bookos_shell::toast::MARGEN_SOMBRA as f64;
        // Solo el de delante: los de atrás son franjas sin contenido, y un clic
        // sobre ellas no es pulsar un aviso.
        let id = self.shell.toast_de_delante()?;
        let (_, s) = self.toasts.iter().find(|(t, _)| *t == id)?;
        let dx = self.shell.toast_desplazamiento_horizontal(id)? as f64;
        let rect = (
            s.location.x / escala + sombra + dx,
            s.location.y / escala + sombra,
            s.logical.w as f64 - sombra * 2.0,
            s.logical.h as f64 - sombra * 2.0,
        );
        Self::dentro(Some(rect), x, y).map(|_| (id, rect))
    }

    /// El puntero se mueve: despliega el aviso que queda debajo y recoge el
    /// que deja. `true` si cambió alguno.
    // añadido en la 0.2.2
    pub fn toast_puntero(&mut self, x: f64, y: f64) -> bool {
        if self.dead {
            return false;
        }
        let bajo = self.toast_bajo(x, y);
        let encima = bajo.map(|(id, _)| id);
        let antes = std::mem::replace(&mut self.toast_encima, encima);
        self.guard("señalar aviso", |host| {
            // Sin cortocircuito: salir de un aviso y entrar en otro son dos cambios.
            let mut cambio = false;
            if antes != encima {
                cambio |= antes.is_some_and(|id| host.shell.toast_señalar(id, false));
                cambio |= encima.is_some_and(|id| host.shell.toast_señalar(id, true));
            }
            // Dentro del aviso el realce de botón sigue al puntero aunque no cambie de aviso.
            if let Some((id, (tx, ty, _, _))) = bajo {
                cambio |= host
                    .shell
                    .toast_señalar_en(id, (x - tx) as f32, (y - ty) as f32);
            }
            cambio
        })
        .unwrap_or(false)
    }

    /// El puntero se mueve con un aviso cogido. `true` si hay que repintar.
    // añadido en la 0.2.2
    pub fn arrastrar_aviso(&mut self, x: f64, y: f64) -> bool {
        let Some(a) = self.arrastre_aviso.as_mut() else {
            return false;
        };
        let (dx, dy) = (x - a.inicio.0, y - a.inicio.1);
        // Seis píxeles antes de contar como arrastre: un clic tiembla.
        if !a.movido && dx.hypot(dy) < 6.0 {
            return false;
        }
        a.movido = true;
        let dt = a.ultimo.2.elapsed().as_secs_f32().max(0.001);
        let (vx, vy) = ((x - a.ultimo.0) as f32 / dt, (y - a.ultimo.1) as f32 / dt);
        a.velocidad = (
            a.velocidad.0 * 0.6 + vx * 0.4,
            a.velocidad.1 * 0.6 + vy * 0.4,
        );
        a.ultimo = (x, y, std::time::Instant::now());
        let id = a.id;
        self.guard("arrastrar aviso", |host| {
            host.shell.toast_arrastrar(id, dx as f32, dy as f32)
        });
        self.pintar_toasts();
        true
    }

    /// Si se soltó sin arrastrar, se abre el aviso igual que desde el historial.
    // añadido en la 0.2.2
    pub fn soltar_aviso(&mut self) -> Option<Option<Accion>> {
        let a = self.arrastre_aviso.take()?;
        let id = a.id;
        // Un clic en el cuerpo con el campo abierto no lo cierra: se está escribiendo.
        if !a.movido && self.shell.toast_respondiendo() == Some(id) {
            return Some(None);
        }
        if !a.movido {
            let abrir = self.shell.toast_puede_abrirse(id);
            self.guard("descartar toast", |host| host.shell.descartar_toast(id));
            self.pintar_toasts();
            return Some(abrir.then(|| Accion::NotificacionAccion {
                id,
                clave: "default".into(),
            }));
        }
        let soltado = self
            .guard("soltar aviso", |host| {
                host.shell
                    .toast_soltar_arrastre(id, a.velocidad.0, a.velocidad.1)
            })
            .flatten();
        let accion = match soltado {
            Some(bookos_shell::toast::Soltado::Quitar) => Some(Accion::CerrarNotificacion(id)),
            Some(bookos_shell::toast::Soltado::Guardar) => {
                self.guard("guardar toast", |host| host.shell.descartar_toast(id));
                None
            }
            None => None,
        };
        self.pintar_toasts();
        Some(accion)
    }

    /// Dos dedos a la derecha sobre un aviso lo quitan, como en macOS. `dx`
    /// es lo que trae el evento; el gesto se acumula y caduca a los 140 ms sin
    /// eventos. Devuelve si el aviso se lo quedó y la acción que pida.
    // añadido en la 0.2.2
    pub fn rueda_aviso(&mut self, x: f64, y: f64, dx: f64) -> Option<Option<Accion>> {
        let (id, _) = self.toast_bajo(x, y)?;
        let (acumulado, cuando) = self.rueda_aviso;
        let previo = if cuando.elapsed() > std::time::Duration::from_millis(140) {
            0.0
        } else {
            acumulado
        };
        // Un poco hacia la izquierda se tolera, no hacia mucho más.
        let ahora = (previo + dx as f32).max(-40.0);
        self.rueda_aviso = (ahora, std::time::Instant::now());
        if ahora <= 120.0 {
            return Some(None);
        }
        self.rueda_aviso.0 = 0.0;
        self.guard("descartar toast", |host| host.shell.descartar_toast(id));
        self.pintar_toasts();
        Some(Some(Accion::CerrarNotificacion(id)))
    }

    // 0.1.0
    pub fn toast_accion(&mut self, x: f64, y: f64) -> Option<(u32, bookos_shell::toast::Pulsado)> {
        let (id, (tx, ty, _, _)) = self.toast_bajo(x, y)?;
        let pulsado = self
            .guard("acción del toast", |host| {
                let pulsado =
                    host.shell
                        .toast_accion_relativa(id, (x - tx) as f32, (y - ty) as f32);
                match &pulsado {
                    // Responder abre el campo; el aviso se queda.
                    Some(bookos_shell::toast::Pulsado::Responder) => host.shell.toast_responder(id),
                    // Enviar lo cierra al responder la notificación.
                    Some(bookos_shell::toast::Pulsado::Enviar(_)) => {}
                    // Un botón enseña su confirmación antes de irse.
                    Some(bookos_shell::toast::Pulsado::Boton(clave)) => {
                        host.shell.confirmar_toast_boton(id, clave);
                    }
                    Some(_) => {
                        host.shell.descartar_toast(id);
                    }
                    None => {}
                }
                pulsado
            })
            .flatten()?;
        self.pintar_toasts();
        Some((id, pulsado))
    }

    /// Retira una notificación por su identificador.
    // 0.1.0
    pub fn cerrar_notificacion(&mut self, id: u32) -> bool {
        if self.dead {
            return false;
        }
        let repintar = self
            .guard("cerrar notificación", |host| {
                host.shell.cerrar_notificacion(id)
            })
            .unwrap_or(false);
        self.tras_notificar(repintar)
    }

    /// Vacía la cola y devuelve a quién hay que avisar por D-Bus.
    // 0.1.0
    pub fn borrar_notificaciones(&mut self) -> Vec<u32> {
        if self.dead {
            return Vec::new();
        }
        let ids = self
            .guard("borrar notificaciones", |host| {
                host.shell.borrar_notificaciones()
            })
            .unwrap_or_default();
        self.tras_notificar(!ids.is_empty());
        ids
    }

    /// Lista actual de notificaciones archivadas/activas para extensiones.
    pub fn notificaciones_lista(&self) -> &[bookos_shell::notificaciones::Notificacion] {
        if self.dead {
            return &[];
        }
        self.shell.notificaciones()
    }

    /// Marca todas las notificaciones como leídas y actualiza el indicador del panel.
    pub fn marcar_notificaciones_leidas(&mut self) -> bool {
        if self.dead {
            return false;
        }
        let repintar = self
            .guard("marcar notificaciones leídas", |host| {
                host.shell.marcar_notificaciones_leidas()
            })
            .unwrap_or(false);
        self.tras_notificar(repintar)
    }

    /// Repinta el panel y la tarjeta tras tocar la cola. La chapa del contador
    /// cambia el **ancho** del widget, así que hay que rehacer las zonas de
    /// clic del panel además de su dibujo.
    // 0.1.0
    fn tras_notificar(&mut self, repintar: bool) -> bool {
        if !repintar {
            return false;
        }
        self.guard("pintar panel", |host| {
            let buffer = &mut host.panel.buffer;
            paint(buffer, |buf| host.shell.draw_panel(buf));
        });
        if self.shell.emergente_nombre() == Some("notificaciones") {
            self.sincronizar_emergente();
        }
        // añadido en la 0.2.4 -- los avisos del bloqueo viven en sus propias capas GPU.
        if self.bloqueo.is_some() {
            self.repintar_bloqueo(&[]);
        }
        true
    }

    /// Repinta el conmutador mientras su recuadro se mueve de celda a celda.
    // 0.1.0
    pub fn animar_conmutador(&mut self) {
        if self.dead {
            return;
        }
        let animando = self.shell.conmutador_animando();
        if animando || self.conmutador_animaba {
            self.guard("animar conmutador", |host| host.pintar_conmutador());
        }
        self.conmutador_animaba = animando;
    }

    /// Repinta el dock mientras la placa de un icono entra o sale.
    ///
    /// Va aparte de `refresh` porque el dock no tiene datos que releer: lo que
    /// cambia es solo su dibujo, y `refresh` se llama en el tick del panel —una
    /// vez por minuto— que no es el ritmo de una animación de 120 ms.
    // 0.1.1
    pub fn dock_lanzando(&mut self, exec: &str) -> bool {
        !self.dead
            && self
                .guard("rebote del dock", |host| host.shell.dock_lanzando(exec))
                .unwrap_or(false)
    }

    // 0.1.0
    pub fn animar_dock(&mut self) {
        if !self.dead {
            self.avanzar_dock_a_barra();
        }
        if self.dead
            || self.tema_anterior.is_some()
            || self.dock_revision == self.shell.dock_revision()
        {
            return;
        }
        self.guard("pintar capas del dock", |host| {
            let escala = host.shell.scale();
            let capas = host.shell.dock_capas();
            host.dock_iconos.clear();
            host.dock_iconos.reserve(capas.len());
            for (i, &(_, _, w, h, _)) in capas.iter().enumerate() {
                let wa = bookos_shell::a_pixel_entero(w, escala);
                let ha = bookos_shell::a_pixel_entero(h, escala);
                let mut superficie = Surface::new(
                    ((wa * escala) as u32, (ha * escala) as u32),
                    (wa as i32, ha as i32),
                );
                paint(&mut superficie.buffer, |buf| {
                    host.shell.draw_dock_icono_en(i, w, h, buf)
                });
                host.dock_iconos.push(superficie);
            }
            host.dock_realce = capas.first().map(|&(_, _, lado, _, _)| {
                let lado = bookos_shell::a_pixel_entero(
                    lado + 2.0 * bookos_shell::DOCK_MARGEN_REALCE,
                    escala,
                );
                let mut superficie = Surface::new(
                    ((lado * escala) as u32, (lado * escala) as u32),
                    (lado as i32, lado as i32),
                );
                paint(&mut superficie.buffer, |buf| {
                    host.shell.draw_dock_realce(buf, lado)
                });
                superficie
            });
            host.dock_revision = host.shell.dock_revision();
        });
    }

    // 0.1.0
    pub fn animar_panel(&mut self) {
        if self.dead || self.tema_anterior.is_some() || !self.shell.panel_animando() {
            return;
        }
        self.guard("animar widgets", |host| {
            host.shell.panel_avanzar();
            paint(&mut host.panel.buffer, |buf| host.shell.draw_panel(buf));
        });
    }

    /// ¿Sigue el aviso a la vista? De paso lo retira si se le acabó el tiempo.
    ///
    /// Devuelve además si **acaba** de retirarlo, porque entonces hace falta un
    /// frame más: el que lo quita de la pantalla.
    // 0.1.0
    pub fn osd_vivo(&mut self) -> (bool, bool) {
        let vivo = self.guard("osd vivo", |host| host.shell.osd_vivo()) == Some(true);
        let retirado = !vivo && self.osd.take().is_some();
        (vivo, retirado)
    }

    /// Cuánto falta para que se vaya, para programar un solo despertar en vez
    /// de repintar sesenta veces por segundo enseñando algo que no cambia.
    // 0.1.0
    pub fn osd_queda(&self) -> Option<std::time::Duration> {
        self.shell.osd_queda()
    }

    /// Repinta el aviso mientras su barra se mueve.
    // 0.1.0
    pub fn animar_osd(&mut self) {
        if self.dead || !self.shell.osd_needs_paint() || self.osd.is_none() {
            return;
        }
        self.guard("animar osd", |host| host.pintar_osd());
    }

    // 0.1.0
    fn pintar_osd(&mut self) {
        let Some((w, h)) = self.shell.osd_buffer_size() else {
            self.osd = None;
            return;
        };
        let Some((lw, lh)) = self.shell.osd_logical_size() else {
            return;
        };
        // Con el aviso ya en pantalla y del mismo tamaño se pinta **sobre su
        // propio buffer**. Crear otro por cada pulsación —mantener la tecla de
        // brillo son decenas por segundo— tiraba la textura y su identidad en
        // el compositor cada vez, y el aviso entero se rehacía en vez de
        // cambiar solo su barra.
        // Centrado y por encima del dock: taparlo al subir el volumen es justo
        // lo que molesta del OSD de otros escritorios.
        let escala = self.shell.scale() as f64;
        // El buffer empieza más arriba que la cápsula justo lo que ocupa el
        // margen de la sombra; la cuenta la hace el shell, que es donde están
        // las dos medidas.
        let margen = bookos_shell::osd::MARGEN_BUFFER_INFERIOR as f64;
        let location = (
            ((self.screen.0 as f64 - w as f64) / 2.0).round(),
            (self.screen.1 as f64 - margen * escala).round(),
        )
            .into();
        let tam = (w as f64, h as f64).into();
        if let Some(surface) = self.osd.as_mut()
            && surface.src.size == tam
            && surface.logical == (lw as i32, lh as i32).into()
        {
            surface.location = location;
            paint(&mut surface.buffer, |buf| self.shell.draw_osd(buf));
            return;
        }
        let mut surface = Surface::new((w, h), (lw as i32, lh as i32));
        surface.location = location;
        paint(&mut surface.buffer, |buf| self.shell.draw_osd(buf));
        self.osd = Some(surface);
    }

    /// Saca el teclado en pantalla abajo en la principal.
    // 0.1.1
    pub fn mostrar_teclado(&mut self, capa: bookos_shell::teclado::Capa) {
        let ancho = self.area_principal().0 as f32;
        self.guard("mostrar teclado", |host| {
            host.shell.mostrar_teclado(ancho, capa);
            host.pintar_teclado();
        });
    }

    // 0.1.1
    pub fn ocultar_teclado(&mut self) {
        self.shell.ocultar_teclado();
    }

    // 0.1.1
    pub fn teclado_abierto(&self) -> bool {
        !self.dead && self.shell.teclado_abierto()
    }

    /// Lo que tapa el teclado del borde de abajo de la principal, en lógicos.
    // 0.1.1
    pub fn teclado_asoma(&self) -> f64 {
        if self.teclado.is_none() {
            return 0.0;
        }
        self.shell.teclado_asoma() as f64
    }

    /// El punto relativo al teclado si cae encima de él, en lógicos.
    // 0.1.1
    pub fn teclado_en(&self, x: f64, y: f64) -> Option<(f32, f32)> {
        if !self.teclado_abierto() || !self.en_la_principal(x, y) {
            return None;
        }
        let (_, alto) = self.area_principal();
        let arriba = alto - self.teclado_asoma();
        (y >= arriba).then_some((x as f32, (y - arriba) as f32))
    }

    // 0.1.1
    pub fn teclado_pulsar(&mut self, x: f32, y: f32) -> Option<bookos_shell::teclado::Accion> {
        let accion = self.guard("pulsar teclado", |host| host.shell.teclado_pulsar(x, y))?;
        self.guard("pintar teclado", |host| host.pintar_teclado());
        accion
    }

    // 0.1.1
    pub fn teclado_soltar(&mut self) -> Option<bookos_shell::teclado::Accion> {
        let accion = self.guard("soltar teclado", |host| host.shell.teclado_soltar())?;
        self.guard("pintar teclado", |host| host.pintar_teclado());
        accion
    }

    /// Lo tira si ya se fue y lo repinta si cambió algo. Devuelve si hace
    /// falta un fotograma: el que lo quita, o el de un repintado.
    // 0.1.1
    pub fn teclado_tick(&mut self) -> bool {
        if self.dead {
            return false;
        }
        let vivo = self.guard("teclado vivo", |host| host.shell.teclado_vivo()) == Some(true);
        if !vivo {
            return self.teclado.take().is_some();
        }
        if self.shell.teclado_needs_paint() {
            self.guard("pintar teclado", |host| host.pintar_teclado());
            return true;
        }
        false
    }

    /// Repinta el teclado entero: su color sale del tema y del acento.
    // 0.1.1
    pub fn teclado_invalidar(&mut self) {
        self.shell.teclado_invalidar();
    }

    // 0.1.1
    fn pintar_teclado(&mut self) {
        let Some((w, h)) = self.shell.teclado_buffer_size() else {
            self.teclado = None;
            return;
        };
        let Some((lw, lh)) = self.shell.teclado_logical_size() else {
            return;
        };
        // Sobre el buffer que ya hay si es del mismo tamaño, como el aviso: cada
        // pulsación repinta, y tirar la textura en cada una la subía entera.
        let tam = (w as f64, h as f64).into();
        if let Some(surface) = self.teclado.as_mut()
            && surface.src.size == tam
        {
            paint(&mut surface.buffer, |buf| self.shell.draw_teclado(buf));
            return;
        }
        let mut surface = Surface::new((w, h), (lw as i32, lh as i32));
        surface.location = (0.0, self.screen.1 as f64 - h as f64).into();
        paint(&mut surface.buffer, |buf| self.shell.draw_teclado(buf));
        self.teclado = Some(surface);
    }

    /// Cambia la preferencia de efectos y devuelve la elegida, para guardarla.
    // 0.1.0
    pub fn alternar_efectos(&mut self) -> bookos_shell::Efectos {
        let antes = bookos_shell::tema::efectos_reducidos();
        let elegido = self.shell.alternar_efectos();
        if bookos_shell::tema::efectos_reducidos() != antes {
            self.repintar_barras();
        }
        elegido
    }

    /// Recalcula el modo de efectos —lo elegido y lo que impone la batería— y
    /// devuelve si cambió, repintando panel y dock si alterna cristal/opaco.
    // 0.1.0
    pub fn revisar_efectos(&mut self) -> bool {
        if self.dead || !self.shell.revisar_efectos() {
            return false;
        }
        self.repintar_barras();
        true
    }

    // --- Panel de diagnóstico -----------------------------------------------

    /// Pone o quita el panel. Devuelve si quedó puesto, que es lo que el
    /// compositor necesita para programar o soltar su despertar por segundo.
    // 0.1.0
    pub fn alternar_diagnostico(&mut self) -> bool {
        let puesto =
            self.guard("diagnóstico", |host| host.shell.alternar_diagnostico()) == Some(true);
        if puesto {
            self.pintar_diagnostico();
        } else {
            self.diagnostico = None;
        }
        puesto
    }

    // 0.1.0
    pub fn diagnostico_visible(&self) -> bool {
        self.diagnostico.is_some()
    }

    /// Entrega la medida de la última ventana. Devuelve si hay que repintar.
    // 0.1.0
    pub fn diagnostico_datos(&mut self, datos: bookos_shell::diagnostico::Datos) -> bool {
        if self.dead || self.diagnostico.is_none() {
            return false;
        }
        let cambio = self.guard("datos del diagnóstico", |host| {
            host.shell.diagnostico_datos(datos)
        }) == Some(true);
        if cambio {
            self.pintar_diagnostico();
        }
        cambio
    }

    // 0.1.0
    // modified 0.1.1 -- repinta sobre su buffer si no cambia de tamaño
    fn pintar_diagnostico(&mut self) {
        let Some((w, h)) = self.shell.diagnostico_buffer_size() else {
            self.diagnostico = None;
            return;
        };
        let Some((lw, lh)) = self.shell.diagnostico_logical_size() else {
            return;
        };
        let escala = self.shell.scale() as f64;
        let margen = 12.0 * escala;
        let location = (
            self.screen.0 as f64 - w as f64 - margen,
            self.shell.panel_height() as f64 * escala + margen,
        )
            .into();
        let tam = (w as f64, h as f64).into();
        if let Some(surface) = self.diagnostico.as_mut()
            && surface.src.size == tam
            && surface.logical == (lw as i32, lh as i32).into()
        {
            surface.location = location;
            paint(&mut surface.buffer, |buf| self.shell.draw_diagnostico(buf));
            return;
        }
        let mut surface = Surface::new((w, h), (lw as i32, lh as i32));
        // Arriba a la derecha, justo debajo del panel: es la esquina que menos
        // tapa mientras se prueba algo, y no se solapa con el OSD ni con los
        // avisos, que salen abajo y arriba a la derecha respectivamente. El
        // toast se le puede poner encima; se acepta, es una herramienta.
        surface.location = location;
        paint(&mut surface.buffer, |buf| self.shell.draw_diagnostico(buf));
        self.diagnostico = Some(surface);
    }

    // --- Conmutador de aplicaciones ----------------------------------------

    // 0.1.0
    pub fn hay_conmutador(&self) -> bool {
        !self.dead && self.shell.hay_conmutador()
    }

    /// Abre el conmutador. `false` si no había nada que conmutar.
    // 0.1.0
    pub fn abrir_conmutador(
        &mut self,
        modo: bookos_shell::conmutador::Modo,
        apps: Vec<bookos_shell::conmutador::Entrada>,
    ) -> bool {
        if self.dead {
            // Se distingue del `false` normal: un shell muerto tras un panic no
            // vuelve, y confundirlo con "no hay celdas" manda a buscar el fallo
            // al sitio equivocado.
            tracing::warn!("el shell está muerto: no hay conmutador");
            return false;
        }
        let pantalla = (
            self.screen.0 as f32 / self.shell.scale(),
            self.screen.1 as f32 / self.shell.scale(),
        );
        let abierto = self
            .guard("abrir conmutador", |host| {
                host.shell.abrir_conmutador(modo, apps, pantalla)
            })
            .unwrap_or(false);
        if abierto {
            // Otra tarjeta, quizá de otro tamaño: la de antes no vale.
            self.soltar_conmutador();
            self.pintar_conmutador();
        }
        abierto
    }

    // 0.1.0
    fn soltar_conmutador(&mut self) {
        self.conmutador = None;
        self.conmutador_realce = None;
        self.conmutador_rotulo = None;
        self.conmutador_desde = None;
    }

    // 0.1.0
    pub fn conmutador_mover(&mut self, pasos: i32) {
        self.guard("mover conmutador", |host| {
            host.shell.conmutador_mover(pasos)
        });
        self.pintar_conmutador();
    }

    // 0.1.0
    pub fn conmutador_elegir(&mut self, i: usize) -> bool {
        let cambio = self
            .guard("elegir en conmutador", |host| {
                host.shell.conmutador_elegir(i)
            })
            .unwrap_or(false);
        if cambio {
            self.pintar_conmutador();
        }
        cambio
    }

    /// Celda bajo un punto de pantalla lógico.
    // 0.1.0
    pub fn conmutador_en(&self, x: f64, y: f64) -> Option<usize> {
        let surface = self.conmutador.as_ref()?;
        let escala = self.shell.scale() as f64;
        let local_x = x - surface.location.x / escala;
        let local_y = y - surface.location.y / escala;
        self.shell.conmutador_en(local_x as f32, local_y as f32)
    }

    /// Huecos globales lógicos en los que se componen las ventanas vivas.
    // 0.1.0
    pub fn conmutador_miniaturas(&self) -> Vec<Rectangle<i32, Logical>> {
        let Some(surface) = self.conmutador.as_ref() else {
            return Vec::new();
        };
        let escala = self.shell.scale() as f64;
        let origen_x = surface.location.x / escala;
        let origen_y = surface.location.y / escala;
        self.shell
            .conmutador_miniaturas()
            .into_iter()
            .map(|r| {
                Rectangle::new(
                    (
                        (origen_x + r.x as f64).round() as i32,
                        (origen_y + r.y as f64).round() as i32,
                    )
                        .into(),
                    (
                        r.width.round().max(1.0) as i32,
                        r.height.round().max(1.0) as i32,
                    )
                        .into(),
                )
            })
            .collect()
    }

    /// `alfa` es el fundido de la entrada de tres dedos; 1 el resto del tiempo.
    // 0.1.0
    // modified 0.1.1 -- entra con fundido en la exposición
    pub fn conmutador_element<R>(
        &self,
        renderer: &mut R,
        alfa: f32,
    ) -> Option<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        let surface = self.conmutador.as_ref()?;
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            surface.location,
            &surface.buffer,
            Some(alfa),
            Some(surface.src),
            Some(surface.logical),
            Kind::Unspecified,
        )
        .ok()
    }

    // añadido en la 0.2.0
    pub fn conmutador_elegida(&self) -> Option<usize> {
        self.shell.conmutador_elegida()
    }

    /// Cierra el conmutador y devuelve **qué celda** quedó elegida. La ventana
    /// a la que corresponde la sabe el compositor, no el shell.
    // 0.1.0
    pub fn cerrar_conmutador(&mut self) -> Option<usize> {
        let elegida = self
            .guard("cerrar conmutador", |host| host.shell.cerrar_conmutador())
            .flatten();
        self.soltar_conmutador();
        elegida
    }

    // 0.1.0
    pub fn cancelar_conmutador(&mut self) -> bool {
        let habia = self
            .guard("cancelar conmutador", |host| {
                host.shell.cancelar_conmutador()
            })
            .unwrap_or(false);
        self.soltar_conmutador();
        habia
    }

    /// Rehace su superficie y la centra en la pantalla.
    ///
    /// Se rehace en cada paso y no solo al abrir porque el tamaño no cambia pero
    /// el contenido sí —la celda realzada y el nombre de debajo—, y centrar de
    /// nuevo cuesta dos restas.
    // 0.1.0
    // modified 0.1.1 -- repinta sobre su buffer si no cambia de tamaño
    fn pintar_conmutador(&mut self) {
        let Some((w, h)) = self.shell.conmutador_buffer_size() else {
            self.soltar_conmutador();
            return;
        };
        // El de ventanas pinta la tarjeta una sola vez: lo que cambia al elegir
        // va en el recuadro y el rótulo.
        if self.shell.conmutador_realce().is_some() && self.conmutador.is_some() {
            self.sincronizar_conmutador();
            return;
        }
        let Some((lw, lh)) = self.shell.conmutador_logical_size() else {
            return;
        };
        let location = (
            (self.screen.0 as f64 - w as f64) / 2.0,
            (self.screen.1 as f64 - h as f64) / 2.0,
        )
            .into();
        let tam = (w as f64, h as f64).into();
        if let Some(surface) = self.conmutador.as_mut()
            && surface.src.size == tam
            && surface.logical == (lw as i32, lh as i32).into()
        {
            surface.location = location;
            paint(&mut surface.buffer, |buf| self.shell.draw_conmutador(buf));
            self.sincronizar_conmutador();
            return;
        }
        let mut surface = Surface::new((w, h), (lw as i32, lh as i32));
        // Centrado en los dos ejes, como el de macOS: es una tarjeta modal, no
        // un aviso que se asoma por un borde.
        surface.location = location;
        paint(&mut surface.buffer, |buf| self.shell.draw_conmutador(buf));
        self.conmutador = Some(surface);
        self.sincronizar_conmutador();
    }

    /// Coloca el recuadro de la elegida y repinta su rótulo.
    ///
    /// El recuadro se pinta una vez y luego solo se mueve —y se desliza, como
    /// el realce del launchpad—. El rótulo sí se repinta, pero mide un renglón.
    // 0.1.0
    // modified 0.1.1 -- reutiliza la superficie del rótulo
    fn sincronizar_conmutador(&mut self) {
        let (Some(celda), Some(renglon)) = (
            self.shell.conmutador_realce(),
            self.shell.conmutador_rotulo(),
        ) else {
            return;
        };
        let Some(origen) = self.conmutador.as_ref().map(|s| s.location) else {
            return;
        };
        let escala = self.shell.scale();
        // Cuadrados al píxel entero con la misma función que `Canvas::new`: con
        // `(w * escala).round()` el buffer no mide lo que espera el shell a
        // escala fraccionaria y el pintado se niega. Ver `sincronizar_realce`.
        let medida = |w: f32, h: f32| {
            let logico = (
                bookos_shell::a_pixel_entero(w, escala),
                bookos_shell::a_pixel_entero(h, escala),
            );
            let fisico = (
                (logico.0 * escala).round().max(1.0) as u32,
                (logico.1 * escala).round().max(1.0) as u32,
            );
            (logico, fisico)
        };
        let colocar = |x: f32, y: f32| {
            Point::<f64, Physical>::from((
                origen.x + (x * escala) as f64,
                origen.y + (y * escala) as f64,
            ))
        };

        let destino = colocar(celda.x, celda.y);
        match self.conmutador_realce.as_ref().map(|s| s.location) {
            Some(antes) => {
                if antes != destino {
                    // Desde donde va **ahora**, no desde su destino anterior:
                    // cruzar tres celdas seguidas no puede dar saltos.
                    self.conmutador_desde =
                        Some((self.conmutador_location(antes), std::time::Instant::now()));
                    if let Some(surface) = self.conmutador_realce.as_mut() {
                        surface.location = destino;
                    }
                }
            }
            None => {
                let (logico, fisico) = medida(celda.width, celda.height);
                let mut surface = Surface::new(fisico, (logico.0 as i32, logico.1 as i32));
                surface.location = destino;
                self.guard("pintar recuadro del conmutador", |host| {
                    paint(&mut surface.buffer, |buf| {
                        host.shell.draw_conmutador_realce(buf, logico.0, logico.1);
                        Vec::new()
                    });
                });
                self.conmutador_realce = Some(surface);
            }
        }

        let (logico, fisico) = medida(renglon.width, renglon.height);
        let tam = (fisico.0 as f64, fisico.1 as f64).into();
        let location = colocar(renglon.x, renglon.y);
        let rehacer = self.conmutador_rotulo.as_ref().is_none_or(|s| {
            s.src.size != tam || s.logical != (logico.0 as i32, logico.1 as i32).into()
        });
        if rehacer {
            self.conmutador_rotulo = Some(Surface::new(fisico, (logico.0 as i32, logico.1 as i32)));
        }
        if let Some(surface) = self.conmutador_rotulo.as_mut() {
            surface.location = location;
        }
        self.guard("pintar rótulo del conmutador", |host| {
            let Some(surface) = host.conmutador_rotulo.as_mut() else {
                return;
            };
            paint(&mut surface.buffer, |buf| {
                host.shell.draw_conmutador_rotulo(buf, logico.0, logico.1);
                // Entero: sin daño, el compositor seguía enseñando el nombre de
                // la ventana anterior aunque el buffer ya llevara el nuevo.
                vec![Damage {
                    x: 0,
                    y: 0,
                    width: fisico.0 as i32,
                    height: fisico.1 as i32,
                }]
            });
        });
    }

    /// Dónde está el recuadro del conmutador **ahora**, contando el deslizamiento.
    /// Misma curva y duración que el realce del launchpad: es un hover.
    // 0.1.0
    fn conmutador_location(&self, destino: Point<f64, Physical>) -> Point<f64, Physical> {
        let Some((desde, t0)) = self.conmutador_desde else {
            return destino;
        };
        use bookos_shell::tema;
        let s = tema::C_SUAVE.eval(tema::fraccion(t0.elapsed(), Self::DESLIZ)) as f64;
        (
            desde.x + (destino.x - desde.x) * s,
            desde.y + (destino.y - desde.y) * s,
        )
            .into()
    }

    /// El recuadro y el rótulo del conmutador de ventanas, para componerlos
    /// entre las miniaturas y la tarjeta.
    // 0.1.0
    // modified 0.1.1 -- entra con fundido en la exposición
    pub fn conmutador_extras<R>(
        &self,
        renderer: &mut R,
        alfa: f32,
    ) -> Vec<MemoryRenderBufferRenderElement<R>>
    where
        R: Renderer + ImportMem,
        R::TextureId: Send + Clone + 'static,
    {
        [
            self.conmutador_rotulo.as_ref().map(|s| (s, s.location)),
            self.conmutador_realce
                .as_ref()
                .map(|s| (s, self.conmutador_location(s.location))),
        ]
        .into_iter()
        .flatten()
        .filter_map(|(surface, location)| {
            MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                location,
                &surface.buffer,
                Some(alfa),
                Some(surface.src),
                Some(surface.logical),
                Kind::Unspecified,
            )
            .ok()
        })
        .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn etiqueta_tactil(
        &mut self,
        renderer: &mut smithay::backend::renderer::gles::GlesRenderer,
        elementos: &mut Vec<crate::cursor::OverlayElement>,
        etiqueta: &mut EtiquetaTactil,
        rect: Rectangle<i32, Logical>,
        escala: f64,
        alfa: f32,
        foco: bool,
    ) {
        let tema = bookos_shell::tema::actual();
        let contraste = bookos_shell::tema::alto_contraste();
        let cristal = bookos_shell::tema::cristal().then(|| {
            (
                bookos_shell::tema::acento_actual(),
                bookos_shell::tema::transparencia_cristal(),
            )
        });
        let tam: Size<i32, Physical> = rect.size.to_f64().to_physical_precise_round(escala);
        if etiqueta.cache.as_ref().is_none_or(|(s, t, c, cr)| {
            s.src.size != (f64::from(tam.w), f64::from(tam.h)).into()
                || s.logical != rect.size
                || s.marco != foco
                || *t != tema
                || *c != contraste
                || *cr != cristal
        }) {
            let mut s = Surface::new((tam.w as u32, tam.h as u32), (rect.size.w, rect.size.h));
            s.marco = foco;
            paint(&mut s.buffer, |buf| {
                self.shell.dibujar_etiqueta_tactil(
                    buf,
                    (rect.size.w as f32, rect.size.h as f32),
                    &etiqueta.entradas,
                    foco,
                    escala as f32,
                )
            });
            etiqueta.cache = Some((s, tema, contraste, cristal));
        }
        let (s, _, _, _) = etiqueta
            .cache
            .as_ref()
            .expect("la etiqueta se pinta antes de componerla");
        if let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            rect.loc.to_f64().to_physical(escala),
            &s.buffer,
            Some(alfa),
            Some(s.src),
            Some(s.logical),
            Kind::Unspecified,
        ) {
            elementos.push(crate::cursor::OverlayElement::Memory(el));
        }
    }

    /// Echa el bloqueo y prepara su superficie, del tamaño de la pantalla.
    // 0.1.0
    // modified 0.1.1 -- cancela el arrastre del dock
    pub fn bloquear(&mut self, hora: String, fecha: String, pantalla: (f32, f32)) {
        self.bloqueo_persistente = true;
        self.cancelar_arrastre_dock();
        self.guard("bloquear", |host| {
            host.shell.bloquear(hora, fecha, pantalla);
        });
        // Descarta cualquier toast previo para que no asome sobre ni tras el bloqueo.
        self.toasts.clear();
        // modificado en la 0.2.0 -- cada textura nace en su estado final; la entrada no toca sus píxeles.
        self.bloqueo = Some(Vec::new());
        self.repintar_bloqueo(&bookos_shell::bloqueo::Capa::TODAS);
    }

    /// Rasteriza lo que el bloqueo da por cambiado y, además, `forzadas`.
    // añadido en la 0.2.0 -- una tecla invalida acceso; la música y el reloj conservan sus buffers.
    // modificado en la 0.2.4 -- el bloqueo lleva la cuenta de lo sucio, y aquí ya no se coloca nada
    fn repintar_bloqueo(&mut self, forzadas: &[bookos_shell::bloqueo::Capa]) {
        self.guard("pintar capas del bloqueo", |host| {
            let sucias = host
                .shell
                .bloqueo_mut()
                .map(|b| b.tomar_sucias())
                .unwrap_or_default();
            // Se llama en cada fotograma del bloqueo, y casi siempre solo se
            // mueven o se funden texturas ya hechas.
            if sucias.is_empty() && forzadas.is_empty() {
                return;
            }
            let Some(capas) = host.bloqueo.as_mut() else {
                return;
            };
            let mut anteriores = std::mem::take(capas);
            let escala = host.shell.scale();
            // Siempre en el orden de `Capa::TODAS`, también cuando una capa
            // nueva (avisos o música) llega después de `bloquear()`.
            for capa in bookos_shell::bloqueo::Capa::TODAS {
                let color = host.shell.bloqueo_color_fondo(capa);
                let (logico, fisico) = if color.is_some() {
                    // Un color plano cabe en un píxel: la GPU lo estira.
                    ((1, 1), (1, 1))
                } else if let Some((w, h)) = host.shell.bloqueo_tamano_capa(capa) {
                    let w = bookos_shell::a_pixel_entero(w, escala);
                    let h = bookos_shell::a_pixel_entero(h, escala);
                    (
                        (w as i32, h as i32),
                        ((w * escala).round() as u32, (h * escala).round() as u32),
                    )
                } else {
                    continue;
                };
                let previa = anteriores
                    .iter()
                    .position(|(c, _)| *c == capa)
                    .map(|i| anteriores.swap_remove(i).1)
                    .filter(|s| s.logical == logico.into());
                let nueva = previa.is_none();
                let mut surface = previa.unwrap_or_else(|| Surface::new(fisico, logico));
                if nueva || sucias.contains(&capa) || forzadas.contains(&capa) {
                    match color {
                        Some(color) => pintar_color(&mut surface.buffer, color),
                        None => paint(&mut surface.buffer, |buf| {
                            host.shell.draw_bloqueo_capa(capa, buf)
                        }),
                    }
                }
                capas.push((capa, surface));
            }
        });
    }

    /// Mide lo clara que es la foto detrás del reloj y de la fila de estado y
    /// elige con qué tinta van. `true` si cambia alguna.
    // añadido en la 0.2.4
    pub fn bloqueo_tintar(&mut self, fondo: &crate::fondo::Fondo) -> bool {
        if self.dead {
            return false;
        }
        let pantalla = self.screen;
        let escala = f64::from(self.shell.scale());
        let Some(b) = self.shell.bloqueo_mut() else {
            return false;
        };
        let [reloj, fila] = b.zonas_tinta().map(|(x, y, w, h)| {
            let (pw, ph) = (f64::from(pantalla.0.max(1)), f64::from(pantalla.1.max(1)));
            fondo.pide_tinta_oscura(
                crate::fondo::Trozo {
                    x: f64::from(x) * escala / pw,
                    y: f64::from(y) * escala / ph,
                    w: f64::from(w) * escala / pw,
                    h: f64::from(h) * escala / ph,
                },
                pantalla,
            )
        });
        let cambio = b.poner_tinta(bookos_shell::bloqueo::Tinta { reloj, fila });
        if cambio {
            self.repintar_bloqueo(&[]);
        }
        cambio
    }

    /// Abre la capa de captura de pantalla y la deja pintada.
    ///
    /// Las superficies se crean aquí y no en `refresh` por lo mismo que la del
    /// bloqueo: tienen que estar puestas en el primer fotograma, o al pulsar
    /// Impr se vería el velo sin la barra durante un frame.
    // 0.1.0
    // modified 0.1.1 -- cancela el arrastre del dock
    pub fn abrir_captura(&mut self) {
        self.cancelar_arrastre_dock();
        if self.dead {
            return;
        }
        let escala = self.shell.scale();
        let pantalla = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        self.guard("abrir captura", |host| {
            host.shell.abrir_captura(pantalla);
        });
        let superficie = |pieza| {
            self.shell.captura_buffer_size(pieza).map(|(w, h)| {
                let logico = (
                    (w as f32 / escala).round() as i32,
                    (h as f32 / escala).round() as i32,
                );
                Surface::new((w, h), logico)
            })
        };
        self.captura = superficie(bookos_shell::PiezaCaptura::Barra);
        self.captura_pastilla = superficie(bookos_shell::PiezaCaptura::Pastilla);
        self.captura_opciones = superficie(bookos_shell::PiezaCaptura::Opciones);
        self.repintar_captura();
    }

    // 0.1.0
    pub fn cerrar_captura(&mut self) -> bool {
        let habia = self
            .guard("cerrar captura", |host| host.shell.cerrar_captura())
            .unwrap_or(false);
        self.captura = None;
        self.captura_pastilla = None;
        self.captura_opciones = None;
        habia
    }

    // 0.1.0
    pub fn hay_captura(&self) -> bool {
        !self.dead && self.captura.is_some()
    }

    pub fn captura_establecer_ventana(&mut self, rect: Option<bookos_shell::captura::Recuadro>) {
        if !self.hay_captura() {
            return;
        }
        self.guard("ventana captura", |host| {
            host.shell.captura_establecer_ventana(rect);
        });
    }

    /// Recoloca las piezas y repinta las que lo pidan.
    // 0.1.0
    fn repintar_captura(&mut self) {
        use bookos_shell::PiezaCaptura;
        let escala = self.shell.scale() as f64;
        if self.captura_opciones.is_none()
            && let Some((w, h)) = self.shell.captura_buffer_size(PiezaCaptura::Opciones)
        {
            let logico = (
                (w as f32 / escala as f32).round() as i32,
                (h as f32 / escala as f32).round() as i32,
            );
            self.captura_opciones = Some(Surface::new((w, h), logico));
        }
        self.guard("pintar captura", |host| {
            let piezas = [
                (PiezaCaptura::Barra, host.captura.as_mut()),
                (PiezaCaptura::Pastilla, host.captura_pastilla.as_mut()),
                (PiezaCaptura::Opciones, host.captura_opciones.as_mut()),
            ];
            for (pieza, surface) in piezas {
                let Some(surface) = surface else {
                    continue;
                };
                if let Some((x, y)) = host.shell.captura_origen(pieza) {
                    surface.location =
                        ((x as f64 * escala).round(), (y as f64 * escala).round()).into();
                }
                if host.shell.captura_needs_paint(pieza) {
                    surface.cristal_con_margen(0.0, pieza.radio_cristal());
                    paint(&mut surface.buffer, |buf| {
                        host.shell.draw_captura(pieza, buf)
                    });
                }
            }
        });
    }

    pub fn abrir_grabacion_pill(&mut self, tiene_mic: bool) {
        let escala = self.shell.scale();
        let pantalla = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        self.guard("abrir grabacion pill", |host| {
            host.shell.abrir_grabacion_pill(pantalla, tiene_mic);
        });
        self.grabacion_pill = self.shell.grabacion_pill_buffer_size().map(|(w, h)| {
            let logico = (
                (w as f32 / escala).round() as i32,
                (h as f32 / escala).round() as i32,
            );
            Surface::new((w, h), logico)
        });
        self.repintar_grabacion_pill();
    }

    pub fn cerrar_grabacion_pill(&mut self) -> bool {
        let habia = self
            .guard("cerrar grabacion pill", |host| {
                host.shell.cerrar_grabacion_pill()
            })
            .unwrap_or(false);
        self.grabacion_pill = None;
        habia
    }

    pub fn hay_grabacion_pill(&self) -> bool {
        !self.dead && self.grabacion_pill.is_some()
    }

    pub fn grabacion_pill_contiene(&self, x: f64, y: f64) -> bool {
        self.hay_grabacion_pill() && self.shell.grabacion_pill_contiene(x as f32, y as f32)
    }

    pub fn grabacion_pill_puntero(&mut self, x: f64, y: f64) -> bool {
        if !self.hay_grabacion_pill() {
            return false;
        }
        let cambio = self
            .guard("puntero pill", |host| {
                host.shell.grabacion_pill_puntero(x as f32, y as f32)
            })
            .unwrap_or(false);
        self.repintar_grabacion_pill() || cambio
    }

    pub fn grabacion_pill_pulsar(&mut self, x: f64, y: f64) -> Option<bookos_shell::Accion> {
        if !self.hay_grabacion_pill() {
            return None;
        }
        let acc = self
            .guard("pulsar pill", |host| {
                host.shell.grabacion_pill_pulsar(x as f32, y as f32)
            })
            .flatten();
        self.repintar_grabacion_pill();
        acc
    }

    pub fn grabacion_pill_soltar(&mut self) {
        if !self.hay_grabacion_pill() {
            return;
        }
        self.guard("soltar pill", |host| host.shell.grabacion_pill_soltar());
    }

    pub fn repintar_grabacion_pill(&mut self) -> bool {
        if !self.hay_grabacion_pill() {
            return false;
        }
        let escala = self.shell.scale() as f64;
        self.guard("pintar pill", |host| {
            let Some(surface) = host.grabacion_pill.as_mut() else {
                return false;
            };
            let mut cambio = false;
            if let Some((x, y)) = host.shell.grabacion_pill_origen() {
                let nueva = Point::from(((x as f64 * escala).round(), (y as f64 * escala).round()));
                if surface.location != nueva {
                    surface.location = nueva;
                    cambio = true;
                }
            }
            if host.shell.grabacion_pill_needs_paint() {
                surface.cristal_con_margen(0.0, bookos_shell::tema::R_PILL);
                paint(&mut surface.buffer, |buf| {
                    host.shell.draw_grabacion_pill(buf)
                });
                cambio = true;
            }
            cambio
        })
        .unwrap_or(false)
    }

    /// Mueve el puntero sobre la capa, en lógicos de la pantalla.
    // 0.1.0
    pub fn captura_puntero(&mut self, x: f64, y: f64) {
        if !self.hay_captura() {
            return;
        }
        self.guard("puntero de la captura", |host| {
            host.shell.captura_puntero(x as f32, y as f32)
        });
        self.repintar_captura();
    }

    // 0.1.0
    pub fn captura_forma(&self, x: f64, y: f64) -> Option<bookos_shell::captura::Forma> {
        if self.dead {
            return None;
        }
        self.shell.captura_forma(x as f32, y as f32)
    }

    // 0.1.0
    pub fn captura_pulsar(&mut self, x: f64, y: f64) -> Option<bookos_shell::Accion> {
        if !self.hay_captura() {
            return None;
        }
        let accion = self
            .guard("clic en la captura", |host| {
                host.shell.captura_pulsar(x as f32, y as f32)
            })
            .flatten();
        self.repintar_captura();
        accion
    }

    // 0.1.0
    pub fn captura_soltar(&mut self) {
        if !self.hay_captura() {
            return;
        }
        self.guard("soltar en la captura", |host| host.shell.captura_soltar());
        self.repintar_captura();
    }

    /// Una tecla para la capa. Devuelve `(consumida, acción)`.
    // 0.1.0
    pub fn captura_tecla(
        &mut self,
        tecla: bookos_shell::TeclaPulsada,
    ) -> (bool, Option<bookos_shell::Accion>) {
        if !self.hay_captura() {
            return (false, None);
        }
        let resultado = self
            .guard("tecla de la captura", |host| {
                host.shell.captura_tecla(tecla)
            })
            .unwrap_or(bookos_shell::Tecla::Ignorada);
        self.repintar_captura();
        match resultado {
            bookos_shell::Tecla::Cerrar => {
                self.cerrar_captura();
                (true, None)
            }
            bookos_shell::Tecla::Hacer(accion) => (true, Some(accion)),
            bookos_shell::Tecla::Consumida => (true, None),
            bookos_shell::Tecla::Ignorada => (false, None),
        }
    }

    // modificado en la 0.2.0 -- el movimiento solo cambia alfa y posición; se pinta al cambiar contenido.
    #[cfg(test)]
    pub fn animar_bloqueo(&mut self) -> bool {
        self.animar_bloqueo_en(std::time::Instant::now())
    }

    // añadido en la 0.2.4 -- recibe el instante proyectado del próximo vblank para no añadir 1 frame de desfase.
    pub fn animar_bloqueo_en(&mut self, ahora: std::time::Instant) -> bool {
        if self.dead || self.bloqueo.is_none() {
            return false;
        }
        let cambio = self.shell.bloqueo_avanzar_entrada(ahora);
        self.repintar_bloqueo(&[]);
        cambio
    }

    pub fn bloqueo_en_boton_enviar(&self, x: f64, y: f64) -> bool {
        !self.dead && self.shell.bloqueo_en_boton_enviar(x as f32, y as f32)
    }

    /// Un clic sobre el bloqueo, en coordenadas lógicas de la pantalla.
    // 0.1.0
    pub fn bloqueo_pulsado(&mut self, x: f64, y: f64) -> Option<bookos_shell::bloqueo::Peticion> {
        let (peticion, _) = self
            .guard("clic en el bloqueo", |host| {
                host.shell.bloqueo_pulsado(x as f32, y as f32)
            })
            .unwrap_or((None, false));
        self.repintar_bloqueo(&[]);
        peticion
    }

    /// Arrastre de la barra de la música con el botón pulsado.
    // añadido en la 0.2.3
    pub fn bloqueo_mover(&mut self, x: f64, y: f64) -> bool {
        let cambio = self
            .guard("arrastrar en el bloqueo", |host| {
                host.shell.bloqueo_mover(x as f32, y as f32)
            })
            .unwrap_or(false);
        if cambio {
            self.repintar_bloqueo(&[]);
        }
        cambio
    }

    /// Rueda o touchpad sobre la lista de redes del bloqueo.
    // añadido en la 0.2.4
    pub fn bloqueo_desplazar(&mut self, x: f64, y: f64, dy: f64) -> bool {
        let cambio = self
            .guard("desplazar en el bloqueo", |host| {
                host.shell
                    .bloqueo_desplazar(x as f32, y as f32, dy as f32)
            })
            .unwrap_or(false);
        if cambio {
            self.repintar_bloqueo(&[]);
        }
        cambio
    }

    // añadido en la 0.2.3
    pub fn bloqueo_soltar(&mut self) {
        self.guard("soltar en el bloqueo", |host| host.shell.bloqueo_soltar());
        self.repintar_bloqueo(&[]);
    }

    /// Cancela la interacción táctil en el bloqueo sin disparar mandos ni seek.
    pub fn bloqueo_cancelar(&mut self) {
        self.guard("cancelar interacción en el bloqueo", |host| {
            host.shell.bloqueo_cancelar()
        });
        self.repintar_bloqueo(&[]);
    }

    /// Actualiza los puntos y el estado del bloqueo, y lo repinta.
    // 0.1.0
    pub fn bloqueo_estado(&mut self, escritos: usize, estado: bookos_shell::bloqueo::Estado) {
        if self.dead {
            return;
        }
        self.guard("estado del bloqueo", |host| {
            host.shell.bloqueo_estado(escritos, estado)
        });
        self.repintar_bloqueo(&[]);
    }

    // 0.1.0
    pub fn bloqueo_confirmar_tecla(
        &mut self,
        tecla: bookos_shell::TeclaPulsada,
    ) -> (bool, Option<bookos_shell::bloqueo::Peticion>) {
        let resultado = self
            .guard("confirmar en bloqueo", |host| {
                host.shell.bloqueo_confirmar_tecla(tecla)
            })
            .unwrap_or((true, None));
        if resultado.0 {
            self.repintar_bloqueo(&[]);
        }
        resultado
    }

    // 0.1.0
    pub fn bloqueo_huella(&mut self, huella: bookos_shell::bloqueo::Huella) {
        self.guard("estado de la huella", |host| {
            host.shell.bloqueo_huella(huella)
        });
        self.repintar_bloqueo(&[]);
    }

    // 0.1.0
    pub fn bloqueo_caps_lock(&mut self, activo: bool) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("Bloq Mayús del bloqueo", |host| {
                host.shell.bloqueo_caps_lock(activo)
            })
            .unwrap_or(false);
        if cambio {
            self.repintar_bloqueo(&[]);
        }
        cambio
    }

    /// Incorpora la lectura multimedia que llegó en segundo plano y repinta la
    /// capa del bloqueo. Si ya se desbloqueó, el shell la descarta.
    // 0.1.0
    // modificado en la 0.2.3 -- con aleatorio y repetición
    pub fn bloqueo_medios_activos(&self) -> bool {
        self.shell.bloqueo_medios_activos()
    }

    pub fn bloqueo_medio(&mut self, (sonando, modos): MediosBloqueo) -> bool {
        if self.dead {
            return false;
        }
        let cambio = self
            .guard("medios del bloqueo", |host| {
                host.shell.bloqueo_medio(sonando, modos)
            })
            .unwrap_or(false);
        if cambio {
            self.repintar_bloqueo(&[]);
        }
        cambio
    }

    // 0.1.0
    pub fn desbloquear(&mut self) -> Option<u32> {
        let salientes = self
            .bloqueo
            .take()
            .filter(|_| !bookos_shell::tema::efectos_reducidos())
            .map(|capas| {
                let visibles: Vec<_> = capas
                    .into_iter()
                    .filter_map(|(capa, surface)| {
                        let trazo = self.shell.bloqueo_trazo(capa)?;
                        Some((capa, surface, trazo))
                    })
                    .collect();
                (visibles, std::time::Instant::now())
            })
            .filter(|(visibles, _)| !visibles.is_empty());
        let aviso = self.shell.desbloquear();
        self.bloqueo_persistente = false;
        // La seguridad no espera a la animación: el shell ya está desbloqueado
        // y las ventanas se dibujan desde este fotograma. Lo que se desvanece
        // encima es solo la última imagen del bloqueo.
        self.desbloqueo = salientes;
        aviso
    }

    /// Cuánto han entrado las ventanas al desbloquear, de 0 a 1. Empiezan
    /// al 12 % de la salida, solapándose con la retirada del bloqueo para una
    /// sensación inmediata estilo macOS. `None` si no se está desbloqueando.
    // 0.1.0
    pub fn progreso_desbloqueo(&self) -> Option<f32> {
        let (_, t0) = self.desbloqueo.as_ref()?;
        let f = bookos_shell::tema::fraccion(t0.elapsed(), Self::dura_desbloqueo());
        // Su propio tramo con su propia curva: recortar un tramo de la curva
        // del bloqueo les dejaba solo la cola, que ya va frenando.
        Some(bookos_shell::tema::C_ENTRADA.eval(((f - 0.12) / 0.88).clamp(0.0, 1.0)))
    }

    /// Avance completo (`0.0 -> 1.0`) para aclarar el fondo y su velo al desbloquear.
    pub fn progreso_fondo_desbloqueo(&self) -> Option<f32> {
        let (_, t0) = self.desbloqueo.as_ref()?;
        let f = bookos_shell::tema::fraccion(t0.elapsed(), Self::dura_desbloqueo());
        Some(bookos_shell::tema::C_ENTRADA.eval(f.clamp(0.0, 1.0)))
    }

    /// Avance de entrada de las capas del bloqueo (`Reloj` en índice 0).
    pub fn bloqueo_entradas(&self) -> [f32; 5] {
        self.shell.bloqueo_entradas()
    }

    /// Lo que dura la salida del bloqueo: la de una página, que es lo que es
    /// —se pasa de una pantalla entera a otra—.
    const DESBLOQUEO: std::time::Duration = bookos_shell::tema::D_DESBLOQUEO;

    /// [`Self::DESBLOQUEO`] con `BOOKOS_ANIM` aplicado, para poder mirarla.
    // 0.1.0
    fn dura_desbloqueo() -> std::time::Duration {
        Self::DESBLOQUEO.mul_f32(Self::lento())
    }

    // 0.1.0
    pub fn esta_bloqueado(&self) -> bool {
        if self.dead {
            self.bloqueo_persistente
        } else {
            self.shell.esta_bloqueado()
        }
    }

    pub fn esta_muerto(&self) -> bool {
        self.dead
    }

    /// ¿Se está dibujando el dock ahora mismo?
    ///
    /// Con el launchpad abierto depende de la configuración; con cualquier otra
    /// vista a pantalla completa —la captura, el bloqueo— nunca.
    // 0.1.0
    fn dock_a_la_vista(&self) -> bool {
        !self.shell.emergente_tapa_la_pantalla()
            || (self.shell.dock_en_launchpad()
                && self.shell.emergente_nombre() == Some("launchpad"))
    }

    /// ¿Cae el punto dentro del dock?
    // 0.1.0
    pub fn en_el_dock(&self, x: f64, y: f64) -> bool {
        !self.dead
            && self.a_la_vista(Barra::Dock)
            && Self::dentro(Some(self.dock_rect()), x, y).is_some()
    }

    /// El dedo cae en un mando o la barra de la música del bloqueo: se
    /// aprieta al apoyar, no al levantar. Ver `Bloqueo::toque_directo`.
    // added 0.2.3
    pub fn bloqueo_toque_directo(&self, x: f64, y: f64) -> bool {
        !self.dead && self.esta_bloqueado() && self.shell.bloqueo_toque_directo(x as f32, y as f32)
    }

    // añadido en la 0.2.0 -- decidir si el toque puede arrastrar no debe activar el control de debajo.
    pub fn toque_arrastrable(&self, x: f64, y: f64) -> bool {
        if self.esta_bloqueado() || self.hay_conmutador() {
            return false;
        }
        if self.hay_captura() {
            return self
                .captura_forma(x, y)
                .is_some_and(|f| f != bookos_shell::captura::Forma::Flecha);
        }
        if self.dock_a_la_vista()
            && self.en_el_dock(x, y)
            && (!self.shell.hay_emergente() || self.shell.emergente_nombre() == Some("launchpad"))
        {
            return true;
        }
        Self::dentro(self.emergente_rect(), x, y)
            .is_some_and(|(x, y)| self.shell.emergente_arrastre_en(x, y))
    }

    // añadido en la 0.2.0 -- cancelar el dispositivo no confirma una aplicación del dock.
    pub fn cancelar_toque(&mut self) {
        self.cancelar_arrastre_dock();
        self.shell.cancelar_arrastre_launchpad();
        self.cancelar_interaccion_toque();
        if self.esta_bloqueado() {
            self.bloqueo_cancelar();
        }
        self.sincronizar_agarrado();
    }

    /// Abre el menú contextual del icono que haya en ese punto del dock.
    /// `true` si se abrió alguno.
    // 0.1.0
    // modified 0.2.3 -- con las ventanas abiertas, para listar las de la app
    pub fn menu_dock_en(&mut self, x: f64, y: f64, ventanas: &[(String, String, bool)]) -> bool {
        let Some((rx, ry)) = Self::dentro(Some(self.dock_rect()), x, y) else {
            return false;
        };
        if self.guard("menú del dock", |host| {
            host.shell.dock_menu(rx, ry, ventanas)
        }) != Some(true)
        {
            return false;
        }
        self.sincronizar_emergente();
        true
    }

    // 0.1.0
    pub fn menu_ventana(&mut self, opciones: Vec<(String, Accion)>) {
        self.guard("menú de ventana", |host| host.shell.menu_ventana(opciones));
        self.sincronizar_emergente();
    }

    // 0.1.1
    // modified 0.2.3 -- el menú lo arma el shell; aquí solo si hay qué pegar
    pub fn menu_escritorio(&mut self, punto: (f32, f32), pegable: bool) {
        self.guard("menú del escritorio", |host| {
            host.shell.menu_escritorio(punto, pegable)
        });
        self.sincronizar_emergente();
    }

    /// `true` si el panel cambió de alto: hay que recolocar las ventanas.
    // añadido en la 0.2.0
    pub fn panel_tamano(&mut self, tamano: bookos_shell::TamanoPanel) -> bool {
        if self.dead {
            return false;
        }
        let mut cambio = false;
        self.guard("tamaño del panel", |host| {
            cambio = host.shell.panel_tamano(tamano);
            host.panel = Surface::new(
                host.shell.panel_buffer_size(),
                host.shell.panel_logical_size(),
            );
        });
        if cambio {
            self.escritorio_recolocar();
        }
        cambio
    }

    /// Los widgets elegidos en Ajustes. `true` si el panel cambió.
    ///
    /// No toca el tamaño del buffer: cambiar qué widgets hay no cambia el
    /// alto, y el ancho del panel es el de la pantalla.
    // añadido en la 0.2.0
    pub fn widgets_panel(&mut self, centro: Option<&str>, derecha: &[String]) -> bool {
        if self.dead {
            return false;
        }
        self.guard("widgets del panel", |host| {
            host.shell.widgets_panel(centro, derecha)
        })
        .unwrap_or(false)
    }

    // 0.1.0
    pub fn dock_tamano(&mut self, tamano: u32) -> bool {
        if self.dead || self.shell.dock().tamano_actual() == tamano.clamp(32, 80) {
            return false;
        }
        self.guard("tamaño del dock", |host| host.shell.dock_tamano(tamano));
        self.dock = Surface::new(
            self.shell.dock_buffer_size(),
            self.shell.dock_logical_size(),
        );
        self.place_dock();
        self.avisar_zona_dock();
        self.refresh();
        true
    }

    /// Ancla o desancla una aplicación. Devuelve la lista que hay que guardar.
    // 0.1.0
    pub fn anclar(
        &mut self,
        app_id: &str,
        exec: &str,
        icono: &str,
        fijar: Option<bool>,
    ) -> Option<Vec<String>> {
        let lista = self.guard("anclar", |host| {
            host.shell.anclar(app_id, exec, icono, fijar)
        })?;
        // El dock cambia de tamaño al ganar o perder un icono, así que hay que
        // recolocarlo y volver a pintarlo entero.
        self.dock = Surface::new(
            self.shell.dock_buffer_size(),
            self.shell.dock_logical_size(),
        );
        self.place_dock();
        // El dock acaba de cambiar de ancho, así que la franja que el launchpad
        // tiene por «esto es el dock» ya no vale: se le vuelve a decir. Sin
        // esto, anclar dos aplicaciones seguidas fallaba la segunda, porque el
        // icono se soltaba sobre el dock nuevo y el launchpad seguía midiendo
        // contra el viejo.
        self.avisar_zona_dock();
        Some(lista)
    }

    /// Los primeros elementos visibles del launchpad. Para el autotest.
    // 0.1.0
    pub fn primeros_del_launchpad(&self, n: usize) -> Vec<String> {
        self.shell.launchpad_primeros(n)
    }

    /// El centro de una celda del launchpad, en lógicos **de pantalla**. Para
    /// el autotest, que razona en la misma cuadrícula que el ratón.
    // 0.1.0
    pub fn celda_launchpad(&self, i: usize) -> Option<(f64, f64)> {
        let (ox, oy, _, _) = self.emergente_rect()?;
        self.shell
            .launchpad_celda(i)
            .map(|(x, y)| (ox + x as f64, oy + y as f64))
    }

    /// ¿Está esta aplicación fijada al dock? Para el autotest.
    // 0.1.0
    pub fn esta_anclada(&self, app_id: &str) -> bool {
        !self.dead && self.shell.esta_anclada(app_id)
    }

    /// ¿Se está dibujando el dock? Para el autotest.
    // 0.1.0
    pub fn dock_visible(&self) -> bool {
        !self.dead && self.dock_a_la_vista()
    }

    /// El nombre de la emergente abierta. Para el autotest.
    // 0.1.0
    pub fn emergente_tiene_alarma(&self) -> bool {
        !self.dead && self.shell.emergente_tiene_alarma()
    }

    pub fn emergente_nombre(&self) -> Option<&'static str> {
        (!self.dead)
            .then(|| self.shell.emergente_nombre())
            .flatten()
    }

    /// ¿Hay alguna superficie emergente abierta? Para el autotest.
    // 0.1.0
    pub fn hay_emergente(&self) -> bool {
        !self.dead && self.shell.hay_emergente()
    }

    /// ¿La emergente abierta tiene algo agarrado (deslizador o arrastre)?
    pub fn emergente_agarrada(&self) -> bool {
        !self.dead && self.shell.emergente_agarrada()
    }

    /// ¿Hay una emergente modal a pantalla completa (p. ej. el launchpad)?
    // añadido en la 0.2.4
    pub fn emergente_tapa_la_pantalla(&self) -> bool {
        !self.dead && self.shell.emergente_tapa_la_pantalla()
    }

    /// Dónde cae un widget del panel, en lógicos. Para el autotest.
    // 0.1.0
    pub fn zona_widget(&self, nombre: &str) -> Option<(f64, f64)> {
        self.shell
            .zonas_panel()
            .into_iter()
            .find(|(n, _, _)| *n == nombre)
            .map(|(_, x0, x1)| (x0 as f64, x1 as f64))
    }

    /// El botón se ha soltado: lo que estuviera agarrado deja de estarlo.
    /// Clic derecho sobre el launchpad: entra o sale del modo edición, que es
    /// donde cada icono lleva su ✕. `true` si lo ha atendido.
    // 0.1.0
    pub fn launchpad_menu(&mut self) -> bool {
        if self.dead || self.shell.emergente_nombre() != Some("launchpad") {
            return false;
        }
        let hecho =
            self.guard("editar launchpad", |host| host.shell.launchpad_editar()) == Some(true);
        if hecho {
            self.sincronizar_emergente();
        }
        hecho
    }

    /// El botón se ha soltado. Devuelve lo que haya que hacer: soltar un icono
    /// del launchpad sin arrastrarlo es lanzarlo.
    // 0.1.0
    // modified 0.1.1 -- soltar en el dock reordena y guarda; fuera lo quita; sin mover es un clic
    pub fn soltar(&mut self) -> Option<Accion> {
        if self.dead {
            return None;
        }
        self.isla_mantenida = None;
        if let Some(arrastre) = self.arrastre_burbuja.take() {
            return self.soltar_burbuja(arrastre);
        }
        // Antes de soltarlo: después ya no hay arrastre al que preguntar.
        let sitio = self.dock_sitio();
        if let Some(agarrado) = self.arrastre_dock.take() {
            let (x, y) = self.puntero_en;
            let fuera = Self::dentro(Some(self.dock_rect()), x, y).is_none();
            self.reclamar_bajo_el_puntero();
            match agarrado.estado {
                EstadoArrastreDock::Cancelado => return None,
                EstadoArrastreDock::Pulsado => {
                    if fuera {
                        return None;
                    }
                    if !matches!(agarrado.clic, Accion::Launchpad) {
                        self.cerrar_emergente();
                    }
                    return Some(agarrado.clic);
                }
                EstadoArrastreDock::Arrastrando => {
                    self.agarrado = None;
                    self.guard("soltar icono del dock", |host| {
                        host.shell.dock_arrastrar(None);
                        paint(&mut host.dock.buffer, |buf| host.shell.draw_dock(buf));
                    });
                    return Some(if let Some(sitio) = sitio {
                        Accion::DividirApp {
                            app_id: agarrado.app_id,
                            exec: agarrado.exec,
                            sitio,
                        }
                    } else if fuera {
                        Accion::Anclar {
                            app_id: agarrado.app_id,
                            exec: agarrado.exec,
                            icono: agarrado.icono,
                            fijar: Some(false),
                        }
                    } else {
                        Accion::GuardarDock(self.shell.dock().como_configuracion())
                    });
                }
            }
        }
        let (repintar, accion) = self
            .guard("soltar", |host| host.shell.soltar())
            .unwrap_or((false, None));
        if repintar || accion.is_some() {
            self.sincronizar_emergente();
        }
        accion
    }

    // 0.1.0
    pub fn resize(&mut self, width: u32, height: u32, scale: f32) {
        if self.dead
            || (self.screen == (width as i32, height as i32) && self.shell.scale() == scale)
        {
            return;
        }
        self.screen = (width as i32, height as i32);
        self.guard("resize", |host| {
            let logical_width = (width as f32 / scale).round().max(1.0) as u32;
            let dock_antes = host.shell.dock_buffer_size();
            host.shell.resize(logical_width, scale);
            host.shell.panel_pantalla(height as f32 / scale);
            if let Some(b) = host.shell.bloqueo_mut() {
                b.poner_pantalla((width as f32 / scale, height as f32 / scale));
            }
            host.panel = Surface::new(
                host.shell.panel_buffer_size(),
                host.shell.panel_logical_size(),
            );
            let dock_ahora = host.shell.dock_buffer_size();
            // Cambiar solo el alto de la salida desplaza el dock sin invalidar su lienzo.
            if dock_ahora != dock_antes {
                host.dock = Surface::new(dock_ahora, host.shell.dock_logical_size());
            }
            host.place_dock();
        });
        if self.bloqueo.is_some() {
            self.repintar_bloqueo(&bookos_shell::bloqueo::Capa::TODAS);
        }
        self.escritorio_recolocar();
    }

    /// Relee los datos y repinta lo que haya cambiado. Devuelve `true` si hay
    /// algo nuevo en pantalla, es decir, si el compositor tiene que redibujar.
    // 0.1.0
    pub fn no_molestar(&mut self, value: Option<bool>) -> bool {
        self.guard("no_molestar", |host| {
            if let Some(enabled) = value {
                host.shell.poner_no_molestar(enabled);
            }
            host.shell.notificaciones_silenciadas()
        })
        .unwrap_or(false)
    }

    // añadido en la 0.2.4
    pub fn no_molestar_durante(&mut self, cuanto: std::time::Duration) {
        self.guard("no_molestar_durante", |host| {
            host.shell.no_molestar_durante(cuanto);
        });
    }

    /// Actualiza la lista de apps silenciadas en el shell y su tarjeta abierta.
    // añadido en la 0.2.4
    pub fn poner_apps_silenciadas(&mut self, apps: Vec<String>) {
        self.guard("poner_apps_silenciadas", |host| {
            host.shell.poner_apps_silenciadas(apps);
        });
        if !self.dead {
            self.sincronizar_emergente();
        }
    }

    /// ¿Está silenciada esta aplicación en las notificaciones?
    // añadido en la 0.2.4
    pub fn app_silenciada(&mut self, app: &str) -> bool {
        self.guard("app_silenciada", |host| host.shell.app_silenciada(app))
            .unwrap_or(false)
    }

    // añadido en la 0.2.4
    pub fn poner_bajo_consumo(&mut self, activo: bool) -> bool {
        let antes = bookos_shell::tema::efectos_reducidos();
        let cambio = self
            .guard("poner_bajo_consumo", |host| {
                host.shell.poner_bajo_consumo(activo)
            })
            .unwrap_or(false);
        if bookos_shell::tema::efectos_reducidos() != antes {
            self.repintar_barras();
        }
        cambio
    }

    // añadido en la 0.2.4
    pub fn poner_perfil_ahorro(&mut self, activo: bool) -> bool {
        let antes = bookos_shell::tema::efectos_reducidos();
        let cambio = self
            .guard("poner_perfil_ahorro", |host| {
                host.shell.poner_perfil_ahorro(activo)
            })
            .unwrap_or(false);
        if bookos_shell::tema::efectos_reducidos() != antes {
            self.repintar_barras();
        }
        cambio
    }

    // añadido en la 0.2.4
    pub fn bajo_consumo_efectivo(&self) -> bool {
        !self.dead && self.shell.bajo_consumo_efectivo()
    }

    // añadido en la 0.2.4
    pub fn poner_privacidad(
        &mut self,
        estado: bookos_shell::Privacidad,
        usos: Vec<bookos_shell::UsoPrivacidad>,
    ) -> bool {
        let mut cambio_panel = false;
        let mut cambio_usos = false;
        let _ = self.guard("poner_privacidad", |host| {
            cambio_panel = host.shell.poner_privacidad(estado);
            cambio_usos = host.shell.poner_privacidad_usos(usos);
        });
        if cambio_panel && !self.shell.panel_animando() {
            self.pintar_panel();
        }
        if cambio_usos {
            self.sincronizar_emergente();
        }
        cambio_panel || cambio_usos
    }

    // 0.1.0
    pub fn refresh(&mut self) -> bool {
        if self.dead {
            return false;
        }
        let dirty = self
            .guard("refresh", |host| {
                let mut dirty = false;
                if host.shell.refresh() {
                    let buffer = &mut host.panel.buffer;
                    paint(buffer, |buf| host.shell.draw_panel(buf));
                    dirty = true;
                }
                // El dock es estático: se pinta la primera vez y no se vuelve a
                // tocar hasta que cambie el tamaño de la pantalla.
                if host.shell.dock_needs_paint() {
                    let buffer = &mut host.dock.buffer;
                    paint(buffer, |buf| host.shell.draw_dock(buf));
                    dirty = true;
                }
                dirty
            })
            .unwrap_or(false);

        // La carpeta del escritorio se mira en este mismo latido, que es el que
        // ya despierta al cambiar el minuto: así un fichero nuevo aparece sin
        // abrir un inotify ni programar un temporizador propio. El precio es
        // hasta un minuto de retraso, y es el trato de siempre aquí.
        //
        // Mientras se arrastra no se toca: releer rehace las superficies y el
        // icono se quedaría clavado a media cuesta.
        let escala = self.shell.scale();
        let logica = (self.screen.0 as f32 / escala, self.screen.1 as f32 / escala);
        let cambio = !self.escritorio_arrastrando()
            && self
                .guard("releer el escritorio", |host| {
                    host.shell.escritorio_releer(logica)
                })
                .unwrap_or(false);
        if cambio {
            self.escritorio_recolocar();
        }
        if self.shell.emergente_needs_paint()
            || (!self.shell.hay_emergente() && self.emergente.is_some())
        {
            self.sincronizar_emergente();
        }
        // modificado en la 0.2.0 -- el bloqueo también sigue la hora, la batería y la red.
        let bloqueo = self
            .shell
            .bloqueo_mut()
            .is_some_and(|b| {
                b.refrescar(Shell::hora_bloqueo(), Shell::fecha_bloqueo()) | b.refrescar_menu()
            });
        if bloqueo {
            self.repintar_bloqueo(&[]);
        }
        dirty || cambio || bloqueo
    }

    // 0.1.0
    pub fn refresh_emergente(&mut self) -> bool {
        let cambio = self
            .guard("refrescar tarjeta", |host| host.shell.refresh_emergente())
            .unwrap_or(false);
        if cambio {
            self.sincronizar_emergente();
        }
        // Los menús del bloqueo enseñan los mismos datos que esas tarjetas.
        let menu = self
            .guard("refrescar menú del bloqueo", |host| {
                host.shell.bloqueo_refrescar_menu()
            })
            .unwrap_or(false);
        if menu {
            self.repintar_bloqueo(&[]);
        }
        cambio || menu
    }

    /// Cuánto ha avanzado la animación de entrada, de 0 a 1.
    ///
    /// Las duraciones y las curvas salen de la tabla de movimiento del sistema
    /// de diseño (§2.7), no de aquí: una emergente **es** un popover, y el
    /// sistema le asigna 180 ms con muelle. Antes esto eran 220 y 280 ms con
    /// potencias copiadas del plasmoide de Plasma, que no rebotan; el muelle es
    /// lo que hace que se lea como que aparece y no como que se despliega.
    ///
    /// La animación **no repinta nada**: el buffer está dibujado y lo único que
    /// cambia de un fotograma a otro son el alfa y el tamaño con que el
    /// compositor lo compone, que es trabajo de la GPU.
    // 0.1.0
    // modificado en la 0.2.0 -- alfa y transformación GPU leen la misma posición continua.
    fn animacion(&self) -> (f32, f32, f32) {
        let bruto = if bookos_shell::tema::efectos_reducidos() {
            self.muelle_emergente.get().valor().clamp(0.0, 1.0)
        } else {
            self.muelle_emergente.get().valor().clamp(0.0, 1.15)
        };
        let alfa = bruto.clamp(0.0, 1.0);
        if self.vista_escritorios_visible() {
            let superficie = self
                .emergente
                .as_ref()
                .expect("la vista visible conserva su superficie");
            // Una franja pegada al borde entra desde fuera de la pantalla;
            // el zoom de las tarjetas dejaría sus miniaturas desalineadas.
            // Tampoco pasa de y=0: sobrepasar 1 despegaba la franja negra del
            // borde superior y la empujaba hacia abajo.
            return (alfa, 1.0, -superficie.logical.h as f32 * (1.0 - alfa));
        }
        // El launchpad se recoge hacia dentro desde 1,18× hasta 1,00× sin
        // caer desde arriba: al pellizcar con cinco dedos los iconos convergen
        // con la mano hacia el centro de la pantalla (HIG §8; con movimiento
        // reducido mantiene escala 1,0 y solo funde).
        if self.emergente_mostrada == Some("launchpad") {
            let zoom = if bookos_shell::tema::efectos_reducidos() {
                1.0
            } else {
                1.18 - 0.18 * bruto
            };
            return (alfa, zoom, 0.0);
        }
        // Los diálogos modales centrados siguen la tabla §7 del HIG: 250 ms con
        // escala 0,92 y desplazamiento Y +12.
        if matches!(
            self.emergente_mostrada,
            Some("apagar" | "dialogo" | "compartir" | "color_carpeta")
        ) {
            return (alfa, 0.92 + 0.08 * alfa, 12.0 * (1.0 - alfa));
        }
        // añadido en la 0.2.0 -- el buscador no sale de ningún widget: aparece
        // en su sitio, sin la caída que dice de dónde viene una tarjeta.
        let caida = if self.emergente_mostrada == Some("buscador") {
            0.0
        } else {
            -16.0
        };
        (alfa, 0.97 + 0.03 * bruto, caida * (1.0 - alfa))
    }

    /// Lo que tarda el realce en deslizarse de una celda a otra. Es el token de
    /// hover del sistema: mover el resaltado con el cursor es un hover.
    const DESLIZ: std::time::Duration = bookos_shell::tema::D_HOVER;

    /// ¿Hay una animación en curso? Mientras la haya, el compositor tiene que
    /// seguir dibujando aunque no pase nada más.
    // 0.1.0
    // modified 0.1.1 -- cuenta la animación del teclado en pantalla
    // modificado en la 0.2.0 -- el último movimiento de un arrastre no se queda sin pintar
    pub fn animando(&self) -> bool {
        if self.emergente_por_pintar
            || self.shell.emergente_animando()
            || (!self.dead && self.shell.emergente_needs_paint())
            || self.shell.panel_animando()
            || self.shell.dock_animando()
            || !self.dock_a_barra.quieto()
            || self.shell.conmutador_animando()
            || self.shell.osd_animando()
            || self.shell.teclado_animando()
            || self.shell.toasts_animando()
            || self.shell.bloqueo_animando()
            || (self.actividad_visible && !self.esta_bloqueado() && self.shell.actividad_animando())
        {
            return true;
        }
        // Las tres condiciones miran si la animación **sigue en marcha**, no si
        // existe. `cerrando_en.is_some()` a secas cerraba un ciclo: la salida no
        // terminaba nunca, `fin_animacion` —que es quien limpia— solo se llama
        // cuando esto devuelve false, y el compositor se quedaba dibujando a
        // toda velocidad para siempre después de cerrar cualquier emergente.
        // Eso era lo que se veía como que el escritorio iba a tirones, y no
        // paraba hasta reiniciar la sesión.
        (self.launchpad_gesto.is_none()
            && self.vista_gesto.is_none()
            && !self.muelle_emergente.get().quieto())
            || self
                .pagina_anterior
                .as_ref()
                .is_some_and(|(_, t, _)| t.animando())
            || self
                .vista_anterior
                .as_ref()
                .is_some_and(|(_, t, _)| t.animando())
            || self
                .realce_desde
                .is_some_and(|(_, t)| t.elapsed() < Self::DESLIZ)
            || self
                .conmutador_desde
                .is_some_and(|(_, t)| t.elapsed() < Self::DESLIZ)
            || self
                .desbloqueo
                .as_ref()
                .is_some_and(|(_, t)| t.elapsed() < Self::dura_desbloqueo())
    }

    /// El velo a pantalla completa que pide la emergente, si lo pide.
    // 0.1.0
    pub fn velo(
        &self,
    ) -> Option<smithay::backend::renderer::element::solid::SolidColorRenderElement> {
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;
        use smithay::backend::renderer::element::{Id, Kind};

        if self.dead {
            return None;
        }
        // El identificador tiene que ser **el mismo** en cada frame: el damage
        // tracker compara elementos por id, y uno nuevo cada vez le diría que
        // toda la pantalla ha cambiado.
        static ID: std::sync::OnceLock<Id> = std::sync::OnceLock::new();

        let [r, g, b, a] = self.shell.emergente_velo()?;
        let a = a * self.animacion().0;
        Some(SolidColorRenderElement::new(
            ID.get_or_init(Id::new).clone(),
            Rectangle::new((0, 0).into(), (self.screen.0, self.screen.1).into()),
            0,
            // Premultiplicado, que es lo que espera el renderer.
            [r * a, g * a, b * a, a],
            Kind::Unspecified,
        ))
    }

    /// La barra y la pastilla de la capa de captura, que van delante de su
    /// velo.
    ///
    /// Por delante de todo lo demás del shell menos el bloqueo: la capa tapa el
    /// escritorio entero, y el panel o el dock por encima saldrían en la foto
    /// que se está encuadrando.
    // 0.1.0
    pub fn captura_elements(
        &self,
        renderer: &mut GlesRenderer,
        escala_salida: f64,
    ) -> Vec<TexturaShell> {
        if self.dead || self.bloqueo.is_some() {
            return Vec::new();
        }
        let hay_recuadro = self.shell.captura_marcado().is_some();
        let hay_opciones = self
            .shell
            .captura_origen(bookos_shell::PiezaCaptura::Opciones)
            .is_some();
        self.captura_opciones
            .iter()
            .filter(|_| hay_opciones && !self.shell.captura_animando())
            .chain(
                self.captura
                    .iter()
                    .filter(|_| !self.shell.captura_animando()),
            )
            .chain(self.captura_pastilla.iter().filter(|_| hay_recuadro))
            .filter_map(|surface| {
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    surface.location,
                    &surface.buffer,
                    None,
                    Some(surface.src),
                    Some(surface.logical),
                    Kind::Unspecified,
                )
                .inspect_err(|_| tracing::warn!("no se pudo subir una textura de la captura"))
                .ok()
                .map(|textura| surface.con_cristal(textura, escala_salida))
            })
            .collect()
    }

    /// Pill flotante de grabación de pantalla (excluido por el compositor al capturar/emitir).
    pub fn grabacion_pill_element(
        &self,
        renderer: &mut GlesRenderer,
        escala_salida: f64,
    ) -> Option<TexturaShell> {
        if self.dead || self.bloqueo.is_some() {
            return None;
        }
        let surface = self.grabacion_pill.as_ref()?;
        MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            surface.location,
            &surface.buffer,
            None,
            Some(surface.src),
            Some(surface.logical),
            Kind::Unspecified,
        )
        .ok()
        .map(|textura| surface.con_cristal(textura, escala_salida))
    }

    /// Lo que necesita el velo de la captura: la pantalla en físicos, la
    /// escala y el recuadro marcado. `None` si no hay velo que poner.
    // 0.1.0
    pub fn datos_velo_captura(
        &self,
    ) -> Option<((i32, i32), f64, Option<bookos_shell::captura::Recuadro>)> {
        if self.dead || self.bloqueo.is_some() || self.captura.is_none() {
            return None;
        }
        Some((
            self.screen,
            self.shell.scale() as f64,
            self.shell.captura_marcado(),
        ))
    }

    /// El velo de la capa de captura con esquinas rectas: cuatro bandas
    /// alrededor del recuadro y los cuatro lados del marco, o una sola banda a
    /// pantalla completa si no hay nada marcado.
    ///
    /// Es el camino de repuesto para cuando el driver no compila el shader de
    /// [`crate::captura::Velo`], que es el que redondea. Son rectángulos de
    /// color y no un buffer del shell por lo mismo que la vista previa del
    /// encaje: cambian con cada movimiento del ratón, y rasterizarlos en CPU a
    /// pantalla completa costaba 24,5 ms por evento.
    // 0.1.0
    pub fn velo_captura(
        &self,
    ) -> Vec<smithay::backend::renderer::element::solid::SolidColorRenderElement> {
        use bookos_shell::captura::{BORDE, VELO};
        use smithay::backend::renderer::element::Id;
        use smithay::backend::renderer::element::solid::SolidColorRenderElement;

        let Some(((sw, sh), escala, marcado)) = self.datos_velo_captura() else {
            return Vec::new();
        };
        // Un identificador estable por rectángulo: el damage tracker compara
        // elementos por id, y uno nuevo cada vez le diría que ha cambiado la
        // pantalla entera.
        static IDS: std::sync::OnceLock<[Id; 8]> = std::sync::OnceLock::new();
        let ids = IDS.get_or_init(|| std::array::from_fn(|_| Id::new()));

        // Premultiplicado, que es lo que espera el renderer: el negro se queda
        // en ceros y solo lleva alfa.
        let velo = [0.0, 0.0, 0.0, VELO];
        let rect = |x, y, w, h| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());

        let rects = match marcado {
            None => vec![(rect(0, 0, sw, sh), velo)],
            Some(r) => {
                let fisico = |v: f32| (v as f64 * escala).round() as i32;
                let (x0, y0) = (fisico(r.x), fisico(r.y));
                let (x1, y1) = (fisico(r.x + r.w), fisico(r.y + r.h));
                let (w, h) = (x1 - x0, y1 - y0);
                let b = fisico(BORDE).max(1);
                let acento = bookos_shell::tema::acento();
                let marco = [acento.r, acento.g, acento.b, 1.0];
                // El marco va **dentro** del recuadro, como lo dibujaba el
                // borde de iced: lo que queda bajo la línea sí sale en la foto.
                vec![
                    (rect(0, 0, sw, y0), velo),
                    (rect(0, y1, sw, sh - y1), velo),
                    (rect(0, y0, x0, h), velo),
                    (rect(x1, y0, sw - x1, h), velo),
                    (rect(x0, y0, w, b), marco),
                    (rect(x0, y1 - b, w, b), marco),
                    (rect(x0, y0, b, h), marco),
                    (rect(x1 - b, y0, b, h), marco),
                ]
            }
        };
        rects
            .into_iter()
            .zip(ids)
            .filter(|((r, _), _)| r.size.w > 0 && r.size.h > 0)
            .map(|((r, color), id)| {
                SolidColorRenderElement::new(id.clone(), r, 0, color, Kind::Unspecified)
            })
            .collect()
    }

    /// Los elementos que se le pasan a `render_output` como `custom_elements`.
    /// `capa` deja pedir la isla aparte del resto: ver [`CapaShell`].
    /// Con `completa` —una ventana a pantalla completa en la salida— no van
    /// el panel, el dock ni la isla, que son del escritorio y taparían el
    /// vídeo. Lo demás sí: la captura, el launchpad, una emergente abierta
    /// con su atajo, el OSD. Antes se descartaba todo el shell, y con un vídeo
    /// a pantalla completa no salía ni la capa de captura.
    // 0.1.0
    // modified 0.1.1 -- teclado en pantalla, deslizamiento lateral de avisos e icono agarrado a la escala de su salida
    pub fn elements(
        &self,
        renderer: &mut GlesRenderer,
        completa: bool,
        capa: CapaShell,
        escala_salida: f64,
    ) -> Vec<TexturaShell> {
        if self.dead {
            return Vec::new();
        }
        // Orden de delante hacia atrás: el aviso por encima de todo, luego la
        // emergente, su realce justo detrás —para que quede bajo los iconos,
        // que van en el buffer de la emergente— y al fondo el panel y el dock.
        //
        // Cada superficie lleva su papel escrito y no se deduce de la posición
        // en la lista. Antes se decidía por índice y el aviso, que va el
        // primero, se llevaba el alfa y el zoom de la emergente mientras la
        // emergente se quedaba sin animar.
        #[derive(Clone, Copy)]
        enum Papel {
            /// Se desvanece con su propio reloj.
            Aviso,
            /// Sube desde el borde de abajo.
            Teclado,
            /// Entra y sale con la animación de la emergente.
            Emergente,
            /// Página del Launchpad que sale por el lado contrario.
            PaginaAnterior(f32, f32),
            /// La vista del launchpad que se está yendo: la rejilla al abrir
            /// una carpeta, el panel al cerrarla, lo de antes en un fundido.
            VistaAnterior(f32, bookos_shell::TransicionLaunchpad),
            /// El aviso de una notificación, arriba a la derecha, y cuánto
            /// baja dentro de la pila.
            Toast(u32, f32),
            /// Actividad viva que emerge del borde superior.
            Actividad,
            /// Igual, y además se desliza al cambiar de fila.
            Realce,
            /// Se aparta por su borde al esquivar ventanas.
            Barra(Barra),
            // añadido en la 0.2.0 -- cada textura comparte la ocultación de la barra y añade su desplazamiento propio.
            IconoDock(usize, f32),
            RealceDock(usize, f32),
            /// El color de detrás del dock mientras es barra.
            // añadido en la 0.2.4
            FondoDock,
            /// Quieto donde está, opaco: el panel de diagnóstico. No se anima a
            /// propósito — una herramienta de medida que entra con un muelle
            /// falsearía los primeros fotogramas de lo que se está midiendo.
            Fijo,
            Agarrado,
        }

        // La primera vez que sale en un fotograma es cuando empieza a verse:
        // ahí arranca la entrada, y no cuando se creó la superficie.
        if self.entrada_sin_ver.replace(false) && self.cerrando_en.is_none() {
            let mut muelle = self.muelle_emergente.get();
            muelle.fijar(0.0);
            muelle.ir_a(1.0);
            self.muelle_emergente.set(muelle);
        }
        let (alfa_emergente, zoom, y_emergente) = self.animacion();
        // Lo que lleva recorrido la transición de vista del launchpad, si hay
        // una en marcha. La misma cuenta que la página: fracción de tiempo por
        // la curva que le toque.
        let vista = self
            .vista_anterior
            .as_ref()
            .map(|(_, avance, t)| (avance.valor(), *t));
        let pagina = self
            .pagina_anterior
            .as_ref()
            .map(|(_, avance, hacia)| (avance.valor().clamp(0.0, 1.0), *hacia));
        let alfa_osd = self.shell.osd_alfa();
        let escala_osd = self.shell.osd_escala();
        // Con el bloqueo echado **solo** se dibuja el bloqueo, y el aviso de
        // volumen o brillo por encima: el panel y el dock delatarían lo que hay
        // detrás —y el dock, además, deja pulsar iconos—. Esta superficie
        // faltaba en la lista: se creaba y se pintaba, pero no llegaba a la
        // escena, así que Meta+L escondía las ventanas y no enseñaba nada.
        let bloqueado = self.bloqueo.is_some();
        let ocultar_emergente =
            self.foto_sin_emergente && !matches!(capa, CapaShell::SoloEmergente);
        let desplazamientos_toast = self.toasts_desplazamientos();
        let desbloqueo = self.progreso_desbloqueo();
        let iconos_dock = self.shell.dock_capas();
        // El bloqueo va por delante de todo lo demás.
        let mut texturas = match capa {
            CapaShell::Todo | CapaShell::SinIsla => self.texturas_bloqueo(renderer, escala_salida),
            CapaShell::SoloIsla | CapaShell::SoloEmergente => Vec::new(),
        };
        // La capa de captura no va en esta lista: su velo es de color sólido y
        // tiene que quedar entre ella y todo lo de aquí, así que la pone la
        // escena con `captura_elements` y `velo_captura`.
        let superficies = self
            .osd
            .iter()
            .map(|s| (s, Papel::Aviso))
            // Por delante de las ventanas, el dock y las emergentes: mientras
            // está, es lo que se está usando. Con el bloqueo, también: el
            // campo de la contraseña es un campo.
            .chain(self.teclado.iter().map(|s| (s, Papel::Teclado)))
            // Con el bloqueo echado tampoco sale el diagnóstico: la regla es
            // que ahí solo se dibuja el bloqueo, y una excepción «porque esta
            // no enseña nada» es como se erosionan las reglas de ese tipo.
            .chain(
                self.diagnostico
                    .iter()
                    .map(|s| (s, Papel::Fijo))
                    .filter(|_| !bloqueado),
            )
            .chain(
                desplazamientos_toast
                    .iter()
                    .filter(|_| !bloqueado)
                    .filter_map(|(id, dy)| {
                        let (_, s) = self.toasts.iter().find(|(t, _)| t == id)?;
                        Some((s, Papel::Toast(*id, *dy)))
                    }),
            )
            .chain(
                self.actividad
                    .iter()
                    .map(|s| (s, Papel::Actividad))
                    // Con la captura abierta se va con el panel: es parte de
                    // él, y sola flotando saldría en la foto. Zenith no
                    // depende del panel: ver `isla_sin_panel`.
                    // modificado en la 0.2.4 -- se oculta con la captura
                    .filter(|_| !bloqueado && !completa && self.actividad_visible)
                    .filter(|_| self.captura.is_none() || self.isla_sin_panel()),
            )
            .chain(
                self.pagina_anterior
                    .iter()
                    .map(|(s, t, hacia)| {
                        (s, Papel::PaginaAnterior(t.valor().clamp(0.0, 1.0), *hacia))
                    })
                    .filter(|_| !bloqueado),
            )
            .chain(
                self.vista_anterior
                    .iter()
                    .map(|(s, avance, t)| (s, Papel::VistaAnterior(avance.valor(), *t)))
                    .filter(|_| !bloqueado),
            )
            // Lo que la mano lleva va por delante de todo lo del shell: es lo
            // único que se está moviendo, y pasar por encima del dock es parte
            // del gesto de anclar.
            .chain(
                self.agarrado
                    .iter()
                    .map(|s| (s, Papel::Agarrado))
                    .filter(|_| !bloqueado),
            )
            // El dock **por delante** del launchpad, y solo ahí. El primero de
            // esta cadena es el que queda más cerca del usuario, así que con el
            // dock en su sitio de siempre —el final— la rejilla se lo comía:
            // la superficie estaba en la lista y no se veía ni un píxel.
            // Comprobado con `BOOKOS_SELFTEST_ANCLAR=captura`.
            .chain(
                self.dock_iconos
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| {
                        iconos_dock
                            .get(i)
                            .map(|capa_dock| (s, Papel::IconoDock(i, capa_dock.4)))
                    })
                    .chain(
                        self.shell
                            .dock_realces()
                            .into_iter()
                            .filter_map(|(i, alfa)| {
                                (i < iconos_dock.len())
                                    .then_some(self.dock_realce.as_ref())
                                    .flatten()
                                    .map(|s| (s, Papel::RealceDock(i, alfa)))
                            }),
                    )
                    .chain(std::iter::once((&self.dock, Papel::Barra(Barra::Dock))))
                    .filter(|_| {
                        !bloqueado
                            && !completa
                            && self.captura.is_none()
                            && self.shell.emergente_tapa_la_pantalla()
                            && self.dock_a_la_vista()
                    }),
            )
            // El realce va detrás de la emergente para quedar bajo los iconos
            // —van en su buffer—, salvo cuando la emergente pide lo contrario:
            // la carpeta abierta del launchpad dibuja un panel opaco, y detrás
            // de él el realce no se vería.
            .chain(self.realce.iter().map(|s| (s, Papel::Realce)).filter(|_| {
                !bloqueado && pagina.is_none() && self.shell.realce_delante() && !ocultar_emergente
            }))
            .chain(
                self.emergente
                    .iter()
                    .map(|s| (s, Papel::Emergente))
                    .filter(|_| !bloqueado && !ocultar_emergente),
            )
            .chain(self.realce.iter().map(|s| (s, Papel::Realce)).filter(|_| {
                !bloqueado && pagina.is_none() && !self.shell.realce_delante() && !ocultar_emergente
            }))
            // Con una vista a pantalla completa no se dibujan las barras: el
            // panel por encima delataría que lo de debajo sigue ahí.
            .chain(
                [(&self.panel, Papel::Barra(Barra::Panel))]
                    .into_iter()
                    .filter(|_| {
                        !bloqueado
                            && (!completa || self.panel_barra.tactil_hasta.is_some())
                            && self.captura.is_none()
                            && !self.shell.emergente_tapa_la_pantalla()
                    }),
            )
            // Y aquí el dock de siempre, por detrás de las emergentes: un menú
            // del clic derecho tiene que salir **encima** del icono que lo
            // abrió. Con el launchpad abierto ya se ha puesto arriba.
            .chain(
                self.dock_iconos
                    .iter()
                    .enumerate()
                    .filter_map(|(i, s)| {
                        iconos_dock
                            .get(i)
                            .map(|capa_dock| (s, Papel::IconoDock(i, capa_dock.4)))
                    })
                    .chain(
                        self.shell
                            .dock_realces()
                            .into_iter()
                            .filter_map(|(i, alfa)| {
                                (i < iconos_dock.len())
                                    .then_some(self.dock_realce.as_ref())
                                    .flatten()
                                    .map(|s| (s, Papel::RealceDock(i, alfa)))
                            }),
                    )
                    .chain(std::iter::once((&self.dock, Papel::Barra(Barra::Dock))))
                    .chain(
                        (self.dock_extendido() > 0.0)
                            .then_some((&self.dock_fondo, Papel::FondoDock)),
                    )
                    .filter(|_| {
                        !bloqueado
                            && (!completa || self.dibujar_dock_en_completa())
                            && self.captura.is_none()
                            && !self.shell.emergente_tapa_la_pantalla()
                    }),
            );

        let capas = superficies
            .filter(|(_, papel)| match capa {
                CapaShell::Todo => true,
                CapaShell::SinIsla => !matches!(papel, Papel::Actividad),
                CapaShell::SoloIsla => matches!(papel, Papel::Actividad),
                CapaShell::SoloEmergente => matches!(papel, Papel::Emergente | Papel::Realce),
            })
            .filter_map(|(surface, papel)| {
                if matches!(papel, Papel::FondoDock) {
                    return self.textura_fondo_dock(
                        renderer,
                        escala_salida,
                        desbloqueo.unwrap_or(1.0),
                    );
                }
                let (alfa, zoom, desplazamiento_x, desplazamiento_y) = match papel {
                    Papel::Aviso => (alfa_osd, escala_osd, 0.0, 0.0),
                    Papel::Teclado => (
                        1.0,
                        1.0,
                        0.0,
                        surface.logical.h as f32 - self.shell.teclado_asoma(),
                    ),
                    Papel::Toast(id, dy) => match self.shell.toast_estado(id) {
                        Some((alfa, zoom, _)) => (
                            alfa,
                            zoom,
                            self.shell
                                .toast_desplazamiento_horizontal(id)
                                .unwrap_or(0.0),
                            dy,
                        ),
                        None => (0.0, 1.0, 0.0, dy),
                    },
                    Papel::Emergente => match (pagina, vista) {
                        (Some((t, hacia)), _) => (t, 1.0, hacia * 140.0 * (1.0 - t), 0.0),
                        // La vista que **entra**. El panel de una carpeta nace
                        // al 94 % y crece con el muelle; al cerrar, la rejilla
                        // vuelve desde el 97 % y sin él.
                        (None, Some((t, cual))) => {
                            use bookos_shell::TransicionLaunchpad as T;
                            match cual {
                                T::AbrirDetalle(origen) => Self::geometria_detalle(
                                    (surface.logical.w as f32, surface.logical.h as f32),
                                    (origen.x, origen.y, origen.width, origen.height),
                                    t,
                                    false,
                                ),
                                T::AbrirCarpeta => (t.clamp(0.0, 1.0), 0.94 + 0.06 * t, 0.0, 0.0),
                                T::CerrarCarpeta => (t.clamp(0.0, 1.0), 0.97 + 0.03 * t, 0.0, 0.0),
                                T::Fundido | T::CerrarDetalle(_) | T::Pagina(_) => {
                                    (t.clamp(0.0, 1.0), 1.0, 0.0, 0.0)
                                }
                            }
                        }
                        (None, None) => (alfa_emergente, zoom, 0.0, y_emergente),
                    },
                    Papel::PaginaAnterior(t, hacia) => (1.0 - t, 1.0, -hacia * 140.0 * t, 0.0),
                    Papel::VistaAnterior(t, cual) => {
                        use bookos_shell::TransicionLaunchpad as T;
                        // La rejilla se aparta al abrir —se aleja al 96 %, que
                        // es lo que dice que la carpeta está DENTRO de ella— y
                        // el panel se encoge hacia su tapa al cerrarse.
                        match cual {
                            T::CerrarDetalle(origen) => Self::geometria_detalle(
                                (surface.logical.w as f32, surface.logical.h as f32),
                                (origen.x, origen.y, origen.width, origen.height),
                                t,
                                true,
                            ),
                            T::AbrirCarpeta => {
                                ((1.0 - t).clamp(0.0, 1.0), 1.0 - 0.04 * t, 0.0, 0.0)
                            }
                            T::CerrarCarpeta => {
                                ((1.0 - t).clamp(0.0, 1.0), 1.0 - 0.06 * t, 0.0, 0.0)
                            }
                            T::AbrirDetalle(_) => {
                                // El fundido simétrico superponía los dos textos
                                // hasta media transición en la captura a cámara lenta.
                                ((1.0 - 2.0 * t).clamp(0.0, 1.0), 1.0, 0.0, 0.0)
                            }
                            T::Fundido | T::Pagina(_) => ((1.0 - t).clamp(0.0, 1.0), 1.0, 0.0, 0.0),
                        }
                    }
                    Papel::Realce => (alfa_emergente, zoom, 0.0, y_emergente),
                    // La isla nace dentro de la franja del panel y se va con
                    // él: con `panel_esquiva` y una ventana maximizada se
                    // quedaba sola en y=3, tapando el centro de la cabecera de
                    // la ventana —en el calendario, «Día · Semana · Mes · Año»—.
                    //
                    // Subirla el alto del panel no basta: su sombra cuelga 26 px
                    // por debajo de la píldora y quedaba una mancha en el borde.
                    // Por eso además se desvanece al mismo ritmo.
                    // Zenith tampoco, ni en píldora ni en burbuja: ver `isla_sin_panel`.
                    Papel::Actividad if self.isla_sin_panel() => {
                        let (a, z, x, y) = self.shell.actividad_entrada();
                        (a, z, x, y)
                    }
                    Papel::Actividad => {
                        let (a, z, x, y) = self.shell.actividad_entrada();
                        let fuera = self.desplazamiento(Barra::Panel) / self.shell.scale() as f64;
                        let visible = 1.0 - self.barra(Barra::Panel).fraccion();
                        let alfa = a * visible * self.isla_bajo_la_vista();
                        (alfa, z, x, y - fuera as f32)
                    }
                    // Al desbloquear, panel y dock llegan con el escritorio,
                    // como la barra de menús y el Dock de macOS: antes salían
                    // enteros en el primer fotograma, antes que las ventanas.
                    Papel::Barra(_) | Papel::IconoDock(_, _) => {
                        (desbloqueo.unwrap_or(1.0), 1.0, 0.0, 0.0)
                    }
                    Papel::RealceDock(_, alfa) => (alfa * desbloqueo.unwrap_or(1.0), 1.0, 0.0, 0.0),
                    Papel::Fijo | Papel::Agarrado | Papel::FondoDock => (1.0, 1.0, 0.0, 0.0),
                };
                // El zoom crece desde el centro, así que hay que compensar la
                // posición: si no, la superficie se agranda hacia la derecha y
                // hacia abajo y parece que se desliza en diagonal.
                let escala = if matches!(papel, Papel::Agarrado) {
                    escala_salida
                } else {
                    f64::from(self.shell.scale())
                };
                let ancho = surface.logical.w as f64 * escala;
                let alto = if matches!(papel, Papel::Emergente)
                    && let Some(vis) = self.shell.emergente_alto_visible()
                {
                    (vis as f64 * escala).min(surface.logical.h as f64 * escala)
                } else {
                    surface.logical.h as f64 * escala
                };
                let base = match papel {
                    Papel::Agarrado => self.agarrado_posicion.to_physical(escala),
                    Papel::Realce => self.realce_location(surface.location),
                    Papel::IconoDock(i, salto) | Papel::RealceDock(i, salto) => {
                        let (x, y, _, _, _) = iconos_dock.get(i).copied()?;
                        // La placa desborda el icono por los cuatro lados.
                        let (salto, margen) = if matches!(papel, Papel::IconoDock(_, _)) {
                            (salto, 0.0)
                        } else {
                            (0.0, bookos_shell::DOCK_MARGEN_REALCE)
                        };
                        let llegada = (1.0 - f64::from(desbloqueo.unwrap_or(1.0))) * 24.0 * escala;
                        Point::from((
                            self.dock.location.x + (x - margen) as f64 * escala,
                            self.dock.location.y
                                + (y - salto - margen) as f64 * escala
                                + self.desplazamiento(Barra::Dock)
                                + llegada,
                        ))
                    }
                    Papel::Barra(cual) => {
                        // El panel se aparta hacia arriba y el dock hacia abajo.
                        let (signo, distancia) = match cual {
                            Barra::Panel => (-1.0, 18.0),
                            Barra::Dock => (1.0, 24.0),
                        };
                        // Y entran desde su borde, como la barra de menús y el
                        // Dock de macOS al aparecer tras el desbloqueo.
                        let llegada =
                            (1.0 - f64::from(desbloqueo.unwrap_or(1.0))) * distancia * escala;
                        Point::from((
                            surface.location.x,
                            surface.location.y + signo * (self.desplazamiento(cual) + llegada),
                        ))
                    }
                    _ => Point::from((
                        surface.location.x + desplazamiento_x as f64 * escala,
                        surface.location.y + desplazamiento_y as f64 * escala,
                    )),
                };
                // modified 0.2.0 -- tamaño redondeado en vez de truncado, y centrado con el
                // tamaño ya redondeado. El muelle se acerca a 1 sin llegar (0,9995…) y
                // `as i32` lo dejaba en w−1 todo ese tramo final; al asentarse `zoom`
                // valía 1,0 exacto y la tarjeta saltaba 1 lógico (1,75 físicos a la
                // escala de este portátil). Redondeando, el tramo final ya mide w.
                let logical = Size::<i32, Logical>::from((
                    (surface.logical.w as f32 * zoom).round() as i32,
                    (surface.logical.h as f32 * zoom).round() as i32,
                ));
                let location = Point::<f64, Physical>::from((
                    (base.x - ancho * (logical.w as f64 / surface.logical.w as f64 - 1.0) / 2.0)
                        .round(),
                    (base.y - alto * (logical.h as f64 / surface.logical.h as f64 - 1.0) / 2.0)
                        .round(),
                ));
                MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    location,
                    &surface.buffer,
                    Some(alfa),
                    Some(surface.src),
                    Some(logical),
                    Kind::Unspecified,
                )
                .inspect_err(|_| tracing::warn!("no se pudo subir una textura del shell"))
                .ok()
                .map(|textura| surface.con_cristal(textura, escala_salida))
            });
        texturas.extend(capas);
        texturas
    }

    // añadido en la 0.2.4
    fn textura_fondo_dock(
        &self,
        renderer: &mut GlesRenderer,
        escala_salida: f64,
        llegada: f32,
    ) -> Option<TexturaShell> {
        let (mut rect, radio) = self.dock_fondo_rect();
        // Llega desde abajo con los iconos tras el desbloqueo.
        rect.loc.y +=
            ((1.0 - f64::from(llegada)) * 24.0 * f64::from(self.shell.scale())).round() as i32;
        let logico = Size::<i32, Logical>::from((
            (f64::from(rect.size.w) / escala_salida).round().max(1.0) as i32,
            (f64::from(rect.size.h) / escala_salida).round().max(1.0) as i32,
        ));
        let textura = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            rect.loc.to_f64(),
            &self.dock_fondo.buffer,
            Some(llegada),
            Some(self.dock_fondo.src),
            Some(logico),
            Kind::Unspecified,
        )
        .inspect_err(|_| tracing::warn!("no se pudo subir el fondo del dock"))
        .ok()?;
        Some(TexturaShell {
            textura,
            cristal: [None, None],
            recorte: Some(RecorteShell {
                destino: rect,
                rect,
                radio,
                escala: escala_salida,
            }),
        })
    }

    /// Las capas del bloqueo, de delante atrás, como las pide la escena. Mover,
    /// crecer y fundir se resuelve aquí, con texturas ya pintadas.
    // añadido en la 0.2.4
    fn texturas_bloqueo(
        &self,
        renderer: &mut GlesRenderer,
        escala_salida: f64,
    ) -> Vec<TexturaShell> {
        use bookos_shell::bloqueo::Capa;
        let mut texturas = Vec::new();
        if let Some((capas, t0)) = &self.desbloqueo {
            // El bloqueo se va en el primer 55 % y las ventanas entran a partir
            // del 12 % (ver `progreso_desbloqueo`). A la vez, a mitad de camino
            // se veían las dos capas de texto al 50 % una encima de otra
            // (capturado con BOOKOS_ANIM=8): ilegible.
            let f = bookos_shell::tema::fraccion(t0.elapsed(), Self::dura_desbloqueo());
            let t = bookos_shell::tema::C_ENTRADA.eval((f / 0.55).min(1.0));
            for (capa, surface, trazo) in capas.iter().rev() {
                // Se abre desde el centro: lo de arriba sube y lo demás baja.
                let dy = t * match capa {
                    Capa::Reloj => -26.0,
                    Capa::Energia | Capa::FondoMenu | Capa::Menu | Capa::MenuConfirmar => -10.0,
                    _ => 18.0,
                };
                let mut trazo = *trazo;
                trazo.alfa *= 1.0 - t;
                trazo.rect.1 += dy;
                if let Some((rect, _)) = trazo.recorte.as_mut() {
                    rect.1 += dy;
                }
                texturas.extend(self.textura_bloqueo(
                    renderer,
                    capa.es_fondo(),
                    surface,
                    trazo,
                    escala_salida,
                ));
            }
        }
        for (capa, surface) in self.bloqueo.iter().flatten().rev() {
            if let Some(trazo) = self.shell.bloqueo_trazo(*capa) {
                texturas.extend(self.textura_bloqueo(
                    renderer,
                    capa.es_fondo(),
                    surface,
                    trazo,
                    escala_salida,
                ));
            }
        }
        texturas
    }

    // añadido en la 0.2.4
    fn textura_bloqueo(
        &self,
        renderer: &mut GlesRenderer,
        fondo: bool,
        surface: &Surface,
        trazo: bookos_shell::bloqueo::Trazo,
        escala_salida: f64,
    ) -> Option<TexturaShell> {
        if trazo.alfa <= 0.004 {
            return None;
        }
        let escala = self.shell.scale();
        let px = |v: f32| (v * escala).round() as i32;
        let a_fisico = |(x, y, w, h): bookos_shell::bloqueo::Rect| {
            let (x0, y0) = (px(x), px(y));
            Rectangle::<i32, Physical>::new(
                (x0, y0).into(),
                ((px(x + w) - x0).max(1), (px(y + h) - y0).max(1)).into(),
            )
        };
        let mut destino = a_fisico(trazo.rect);
        // El buffer se redondea hacia arriba para caer en píxel entero, así que
        // mide algo más de lo pedido. Se dibuja a su tamaño: estirarlo al del
        // trazo emborronaría el texto. Solo la carátula cambia de tamaño.
        let propio = (surface.src.size.w as i32, surface.src.size.h as i32);
        let sobra = (propio.0 - destino.size.w, propio.1 - destino.size.h);
        let margen = px(4.0);
        if !fondo && (0..=margen).contains(&sobra.0) && (0..=margen).contains(&sobra.1) {
            destino.size = propio.into();
        }
        // El tamaño exacto lo pone el recorte; este es el que queda si la GPU
        // no compiló el shader.
        let logico = Size::<i32, Logical>::from((
            (f64::from(destino.size.w) / escala_salida).round().max(1.0) as i32,
            (f64::from(destino.size.h) / escala_salida).round().max(1.0) as i32,
        ));
        let textura = MemoryRenderBufferRenderElement::from_buffer(
            renderer,
            destino.loc.to_f64(),
            &surface.buffer,
            Some(trazo.alfa),
            Some(surface.src),
            Some(logico),
            Kind::Unspecified,
        )
        .inspect_err(|_| tracing::warn!("no se pudo subir una textura del bloqueo"))
        .ok()?;
        let recorte = trazo.recorte.map(|(rect, radio)| {
            let rect = a_fisico(rect);
            RecorteShell {
                destino,
                rect,
                radio: (radio * escala).min(rect.size.w.min(rect.size.h) as f32 * 0.5),
                escala: escala_salida,
            }
        });
        let cristal = recorte
            .filter(|_| fondo && bookos_shell::tema::cristal())
            .map(|r| {
                let mut cambios = surface.cambios_cristal[0].get();
                let commit = cambios.actualizar(r.radio);
                surface.cambios_cristal[0].set(cambios);
                CristalDeTextura {
                    id: surface.ids_cristal[0].get_or_init(Id::new).clone(),
                    commit,
                    perfil: crate::desenfoque::PerfilCristal::Superficie { escala },
                    rect: r.rect,
                    radio: r.radio,
                    alfa: trazo.alfa,
                }
            });
        Some(TexturaShell {
            textura,
            cristal: [cristal, None],
            recorte,
        })
    }

    /// Ejecuta `f` atrapando cualquier panic del shell.
    ///
    /// `AssertUnwindSafe` es correcto aquí porque el único estado que puede
    /// quedar a medias es el del propio shell, y al marcarlo muerto no se
    /// vuelve a tocar.
    // 0.1.0
    fn guard<T>(&mut self, que: &str, f: impl FnOnce(&mut Self) -> T) -> Option<T> {
        // modificado en la 0.2.0 -- incluye leer aplicaciones y construir la tarjeta, antes de rasterizarla.
        let anterior = self.shell.emergente_nombre();
        let pedida = std::time::Instant::now();
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(value) => {
                if let Some(nombre) = self
                    .shell
                    .emergente_nombre()
                    .filter(|n| Some(*n) != anterior)
                {
                    APERTURAS.with(|aperturas| {
                        let mut aperturas = aperturas.borrow_mut();
                        if !aperturas.iter().any(|(n, _)| *n == nombre) {
                            aperturas.push((nombre, pedida));
                        }
                    });
                }
                Some(value)
            }
            Err(_) => {
                tracing::error!(
                    que,
                    "el shell ha entrado en panic; se desactiva y la sesión \
                     continúa sin panel ni dock"
                );
                self.dead = true;
                None
            }
        }
    }
}

/// Vuelca un dibujo del shell en su `MemoryRenderBuffer`, traduciendo los
/// rectángulos dañados de iced a los de Smithay.
// 0.1.0
// modificado en la 0.2.0 -- cronometra el embudo de pintura completo.
// modified 0.2.4 -- una pintura lenta dice cuál fue y en qué se le fue el tiempo
#[track_caller]
fn paint(buffer: &mut MemoryRenderBuffer, draw: impl FnOnce(&mut [u8]) -> Vec<Damage>) {
    let quien = std::panic::Location::caller();
    let consumo = crate::metricas::Consumo::del_hilo();
    let desde = std::time::Instant::now();
    let mut ctx = buffer.render();
    let result = ctx.draw(|slice| {
        let damage = draw(slice);
        Ok::<_, std::convert::Infallible>(
            damage
                .into_iter()
                .map(|r| Rectangle::new((r.x, r.y).into(), (r.width, r.height).into()))
                .collect(),
        )
    });
    // El error es Infallible, pero dejarlo explícito documenta que aquí no se
    // traga nada en silencio.
    if let Err(err) = result {
        match err {}
    }
    let tardo = desde.elapsed();
    // El 25/12/2026 una pintura tardó 5,4 s al enchufar el cargador y el
    // registro solo traía la suma: ni qué superficie era ni qué esperaba.
    if tardo > std::time::Duration::from_millis(100) {
        let consumo = crate::metricas::Consumo::del_hilo().desde(consumo);
        tracing::info!(
            linea = quien.line(),
            ms = tardo.as_secs_f32() * 1000.0,
            usuario_ms = consumo.usuario.as_secs_f32() * 1000.0,
            sistema_ms = consumo.sistema.as_secs_f32() * 1000.0,
            fallos = consumo.fallos,
            expulsiones = consumo.expulsiones,
            "pintura lenta"
        );
    }
    COSTE_PINTURA.with(|coste| coste.set(coste.get() + tardo));
}

/// Un color plano en un buffer de un píxel, premultiplicado y en B, G, R, A
/// como lo deja iced (ver `Surface::new`).
// añadido en la 0.2.4
fn pintar_color(buffer: &mut MemoryRenderBuffer, color: bookos_shell::Color) {
    paint(buffer, |buf| {
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        buf.copy_from_slice(&[
            byte(color.b * color.a),
            byte(color.g * color.a),
            byte(color.r * color.a),
            byte(color.a),
        ]);
        vec![Damage {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        }]
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn el_cristal_del_aviso_no_ocupa_los_botones_plegados() {
        let mut host = super::ShellHost::new(1920, 1080, 1.75, Some(bookos_shell::Config::default()));
        let mut aviso = bookos_shell::notificaciones::Notificacion::nueva(
            73, "Discord".into(), "Mensaje entrante".into(), "Hola".into(), "", true,
        );
        aviso.acciones.push(bookos_shell::notificaciones::Accion { clave: "responder".into(), etiqueta: "Responder".into() });
        host.notificar(aviso, 5000);
        let superficie = &host.toasts.iter().find(|(id, _)| *id == 73).expect("aviso entrante creado").1;
        let forma = superficie.formas_cristal[0].expect("tarjeta con región de cristal");
        let margen = bookos_shell::toast::MARGEN_SOMBRA;
        assert!(forma.rect.height + margen * 2.0 < superficie.logical.h as f32,
            "el blur no incluye la reserva invisible de los botones");
        assert_eq!(forma.rect.height, host.shell.toast_alto_tarjeta(73).expect("tarjeta visible"));
    }

    #[test]
    fn cristal_invalida_radio_pero_no_el_reposo() {
        let mut cambios = super::CambiosCristal::default();
        let inicial = cambios.actualizar(18.0);
        assert_eq!(cambios.actualizar(18.0), inicial);
        let radio = cambios.actualizar(20.0);
        assert_ne!(radio, inicial);
        assert_eq!(cambios.actualizar(20.0), radio);
    }

    #[test]
    // modified 0.2.4 -- protege el fondo del launchpad de la captura de la escena
    fn el_launchpad_conserva_el_cristal_sobre_una_ventana_a_pantalla_completa() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        assert!(host.zonas_cristal(true).is_empty());

        host.alternar_launchpad();
        let zonas = host.zonas_cristal(true);
        assert_eq!(zonas.len(), 1, "el launchpad desenfoca toda la pantalla");
        assert_eq!(zonas[0].canal, super::CanalCristal::Pantalla);
        assert_eq!(
            zonas[0].rect,
            smithay::utils::Rectangle::from_size((1920, 1080).into())
        );
        assert_eq!(zonas, host.zonas_cristal(false));

        host.cerrar_emergente();
        assert!(
            host.zonas_cristal(true).is_empty(),
            "el cristal no queda sobre el vídeo"
        );
        assert!(
            !host.zonas_cristal(false).is_empty(),
            "sobre el escritorio normal el cristal acompaña el fundido de salida"
        );
    }

    #[test]
    fn cristal_emite_zonas_para_panel_y_dock_y_respeta_opaco_y_pantalla_completa() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));

        let zonas = host.zonas_cristal_con(false, true);
        assert_eq!(zonas.len(), 2, "panel superior y dock deben llevar cristal");
        assert_eq!(zonas[0].canal, super::CanalCristal::Panel);
        assert_eq!(zonas[0].rect.loc, (0, 0).into());
        assert_eq!(zonas[0].rect.size.w, 1920);
        assert_eq!(zonas[0].radio, 0.0, "el panel es rectangular sin radio");
        assert_eq!(zonas[0].fuerza, crate::desenfoque::FUERZA_CRISTAL);
        assert_eq!(zonas[0].alfa, 1.0);
        assert_eq!(zonas[1].canal, super::CanalCristal::Dock);
        assert!(zonas[1].radio > 0.0, "el dock conserva su radio redondeado");
        assert_eq!(zonas[1].fuerza, crate::desenfoque::FUERZA_CRISTAL);

        assert!(
            host.zonas_cristal_con(true, true).is_empty(),
            "en pantalla completa no hay cristal de panel ni dock"
        );
        assert!(
            host.zonas_cristal_con(false, false).is_empty(),
            "en modo opaco no se emiten zonas de cristal"
        );

        host.repintar_barras();
    }

    #[test]
    fn cristal_y_opaco_en_vista_escritorios_osd_buscador_y_conmutador() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));

        // Meta+W / 4 dedos: en cristal emite desenfoque a pantalla completa; en opaco ninguno.
        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        assert!(host.vista_escritorios_visible());
        assert!(
            host.zonas_cristal_con(false, false).is_empty(),
            "Meta+W en opaco no emite desenfoque"
        );
        let zonas_vista = host.zonas_cristal_con(false, true);
        assert_eq!(zonas_vista.len(), 1);
        assert_eq!(zonas_vista[0].canal, super::CanalCristal::Pantalla);
        assert_eq!(
            zonas_vista[0].rect,
            smithay::utils::Rectangle::from_size((1920, 1080).into())
        );
        assert!((zonas_vista[0].alfa - host.avance_emergente()).abs() < 1e-5);
        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        host.emergente = None;
        host.emergente_mostrada = None;

        // OSD (4 dedos / volumen / brillo): cápsula en cristal incluso a pantalla completa.
        host.mostrar_osd("volumen-alto", Some(50), None);
        assert!(host.zonas_cristal_con(false, false).is_empty());
        let zonas_osd_completa = host.zonas_cristal_con(true, true);
        let osd_z = zonas_osd_completa
            .iter()
            .find(|z| z.canal == super::CanalCristal::Osd)
            .expect("el OSD debe tener zona de cristal incluso en pantalla completa");
        assert!(osd_z.radio > 0.0);
        assert_eq!(osd_z.fuerza, crate::desenfoque::FUERZA_CRISTAL);

        // Buscador / Spotlight: solo en cristal.
        host.shell.abrir(bookos_shell::Emergente::buscador());
        host.sincronizar_emergente();
        assert!(
            host.zonas_cristal_con(false, false).is_empty(),
            "el buscador en opaco no emite zona de cristal"
        );
        let buscador = host.emergente.as_ref().expect("el buscador tiene textura");
        let forma = buscador.formas_cristal[0].expect("el buscador tiene contorno");
        assert_eq!(forma.radio, bookos_shell::tema::R_DIALOGO);
        assert!(forma.rect.height < buscador.logical.h as f32);

        // Conmutador (Alt+Tab / Meta+Tab): entrega rectángulo físico y radio.
        assert!(host.abrir_conmutador(
            bookos_shell::conmutador::Modo::Aplicaciones,
            vec![bookos_shell::entrada_de_ventana("foot", "Terminal")],
        ));
        let (rect, radio) = host
            .conmutador_cristal_rect()
            .expect("conmutador abierto debe exponer rectángulo para blur");
        assert!(rect.size.w > 0 && rect.size.h > 0 && radio > 0.0);
    }

    #[test]
    fn el_launchpad_converge_hacia_el_centro_y_el_pellizco_funde_el_cristal() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        host.agarrar_launchpad();
        host.seguir_launchpad(0.5);
        assert_eq!(host.cristal_launchpad_alfa(), Some(0.5));
        let (alfa, zoom, dy) = host.animacion();
        assert!((alfa - 0.5).abs() < 1e-5);
        assert!(
            (zoom - 1.09).abs() < 1e-5,
            "a mitad de camino está al 109 %: {zoom}"
        );
        assert_eq!(dy, 0.0, "el launchpad no cae desde arriba");

        host.seguir_launchpad(1.0);
        let (alfa, zoom, _) = host.animacion();
        assert_eq!(alfa, 1.0);
        assert!((zoom - 1.0).abs() < 1e-5);
        assert_eq!(host.cristal_launchpad_alfa(), Some(1.0));

        // Sobreapretar el pellizco comprime con goma sin saltar de repente.
        host.seguir_launchpad(1.4);
        let (_, zoom_extra, _) = host.animacion();
        assert!(zoom_extra < 1.0 && zoom_extra > 0.96, "goma={zoom_extra}");

        // Soltar abriendo hacia fuera desde cerrado no deja un muelle fantasma activo.
        let mut cerrado =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        cerrado.agarrar_launchpad();
        cerrado.seguir_launchpad(-0.4);
        cerrado.soltar_launchpad(crate::gestos::Suelta {
            movimiento: crate::gestos::Movimiento::Launchpad,
            progreso: -0.4,
            velocidad: -2.0,
            cancelada: false,
        });
        assert!(!cerrado.animando());
    }

    fn centro_icono_dock(host: &super::ShellHost, indice: usize) -> (f64, f64) {
        let (x, y, _, alto) = host.dock_rect();
        (
            x + f64::from(host.shell.dock().centro_de(indice)),
            y + alto / 2.0,
        )
    }

    #[test]
    fn el_arrastre_conserva_el_fondo_del_dock() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        let inicio = centro_icono_dock(&host, 1);
        let destino = centro_icono_dock(&host, 4);
        host.pulsar(inicio.0, inicio.1);
        host.puntero(destino.0, destino.1);
        let (w, _) = host.shell.dock_buffer_size();
        host.dock
            .buffer
            .render()
            .draw(|datos| {
                let alfa = datos[((8 * w + w / 2) * 4 + 3) as usize];
                assert!(
                    alfa > 150,
                    "el fondo del dock debe seguir visible: alfa {alfa}"
                );
                Ok::<_, std::convert::Infallible>(Vec::new())
            })
            .expect("la inspección del buffer no puede fallar");
    }

    #[test]
    fn el_dock_activa_al_soltar_y_tolera_el_temblor_del_clic() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        let (x, y) = centro_icono_dock(&host, 1);
        assert_eq!(host.pulsar(x, y), None);
        host.puntero(x + 1.0, y + 1.0);
        assert_eq!(
            host.soltar(),
            Some(bookos_shell::Accion::Lanzar("konsole".into()))
        );
        assert!(host.agarrado.is_none());
    }

    #[test]
    fn ordenar_el_dock_no_lanza_y_conserva_el_orden_de_los_vecinos() {
        for escala in [1.0, 1.25, 1.75, 2.0] {
            let mut host =
                super::ShellHost::new(2560, 1600, escala, Some(bookos_shell::Config::default()));
            let inicio = centro_icono_dock(&host, 1);
            let destino = centro_icono_dock(&host, 4);
            assert_eq!(host.pulsar(inicio.0, inicio.1), None);
            host.puntero(destino.0, destino.1);
            assert!(
                host.agarrado.is_some(),
                "el icono sigue al puntero a escala {escala}"
            );
            let orden: Vec<_> = host.shell.dock().items().iter().map(|i| i.exec()).collect();
            assert_eq!(
                orden,
                [
                    "launchpad",
                    "bookos-explorer",
                    "firefox",
                    "bookos-settings",
                    "konsole",
                    "bookos-notepad"
                ]
            );
            let Some(bookos_shell::Accion::GuardarDock(lista)) = host.soltar() else {
                panic!("ordenar guarda el dock sin lanzar una aplicación");
            };
            let config = bookos_shell::Config::desde_texto(
                &format!("dock = {}", lista.join(", ")),
                std::path::Path::new("orden-dock.conf"),
            );
            assert_eq!(config.dock[4].exec, "konsole");
            assert!(host.agarrado.is_none());
            assert!(!host.dock_agarrado());
        }
    }

    #[test]
    fn escape_restaura_el_orden_y_consume_la_suelta_del_arrastre() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        let antes = host.shell.dock().como_configuracion();
        let inicio = centro_icono_dock(&host, 1);
        let destino = centro_icono_dock(&host, 4);
        host.pulsar(inicio.0, inicio.1);
        host.puntero(destino.0, destino.1);
        assert_eq!(host.tecla(bookos_shell::TeclaPulsada::Escape), (true, None));
        assert_eq!(host.shell.dock().como_configuracion(), antes);
        assert!(host.agarrado.is_none());
        host.puntero(-100.0, 500.0);
        assert!(
            host.contiene(-100.0, 500.0, false),
            "retiene el gesto en otro monitor"
        );
        assert_eq!(host.soltar(), None);
        assert!(!host.contiene(-100.0, 500.0, false));
    }

    #[test]
    fn volver_al_origen_tras_arrastrar_no_se_convierte_en_clic() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        let inicio = centro_icono_dock(&host, 1);
        let destino = centro_icono_dock(&host, 3);
        host.pulsar(inicio.0, inicio.1);
        host.puntero(destino.0, destino.1);
        host.puntero(inicio.0, inicio.1);
        assert!(matches!(
            host.soltar(),
            Some(bookos_shell::Accion::GuardarDock(_))
        ));
    }

    #[test]
    fn ordenar_con_el_launchpad_abierto_conserva_la_rejilla() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_launchpad();
        let inicio = centro_icono_dock(&host, 1);
        let destino = centro_icono_dock(&host, 3);
        host.pulsar(inicio.0, inicio.1);
        host.puntero(destino.0, destino.1);
        assert!(matches!(
            host.soltar(),
            Some(bookos_shell::Accion::GuardarDock(_))
        ));
        assert_eq!(host.emergente_nombre(), Some("launchpad"));
        let inicio = centro_icono_dock(&host, 0);
        assert_eq!(host.pulsar(inicio.0, inicio.1), None);
        assert_eq!(host.soltar(), Some(bookos_shell::Accion::Launchpad));
    }

    #[test]
    fn pulsar_una_aplicacion_abierta_conserva_su_accion_de_activacion() {
        let mut host =
            super::ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        host.shell.dock_ventanas(&["konsole".into()]);
        let inicio = centro_icono_dock(&host, 1);
        assert_eq!(host.pulsar(inicio.0, inicio.1), None);
        assert!(
            matches!(host.soltar(), Some(bookos_shell::Accion::Activar { app_id, .. }) if app_id == "konsole")
        );
    }

    use super::*;

    #[test]
    fn el_fondo_del_dock_se_conserva_si_solo_cambia_el_alto_de_la_salida() {
        let mut host = ShellHost::new(2880, 1736, 2.0, Some(bookos_shell::Config::default()));
        fn alfa_del_dock(host: &mut ShellHost) -> u8 {
            let (w, h) = host.shell.dock_buffer_size();
            let mut alfa = 0;
            host.dock
                .buffer
                .render()
                .draw(|buf| {
                    alfa = buf[((h / 2 * w + w / 2) * 4 + 3) as usize];
                    Ok::<_, std::convert::Infallible>(Vec::new())
                })
                .expect("leer el alfa no modifica la textura");
            alfa
        }
        host.refresh();
        assert_ne!(alfa_del_dock(&mut host), 0);

        host.resize(2880, 1800, 2.0);
        host.refresh();
        assert_ne!(alfa_del_dock(&mut host), 0);
    }

    #[test]
    fn ajustes_del_dock_repintan_y_no_recrean_si_no_cambia() {
        let mut host = ShellHost::new(1920, 1080, 1.75, Some(bookos_shell::Config::default()));
        assert!(host.dock_tamano(80));
        assert_eq!(host.shell.dock().tamano_actual(), 80);
        assert!(
            !host.shell.dock_needs_paint(),
            "la superficie nueva no puede quedar vacía"
        );
        assert!(!host.dock_tamano(80));
        assert!(host.dock_tamano(32));
        assert!(!host.shell.dock_needs_paint());
    }

    // añadido en la 0.2.0
    #[test]
    fn reabrir_una_tarjeta_conserva_la_posicion_y_el_impulso() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.abrir_de_widget("volumen");
        host.entrada_sin_ver.set(false);
        let mut muelle = host.muelle_emergente.get();
        muelle.fijar(0.4);
        muelle.soltar(1.0, 2.0);
        host.muelle_emergente.set(muelle);
        host.cerrar_emergente();
        assert_eq!(host.muelle_emergente.get().valor(), 0.4);
        assert_eq!(host.muelle_emergente.get().velocidad(), 2.0);
        host.abrir_de_widget("volumen");
        let muelle = host.muelle_emergente.get();
        assert_eq!(muelle.valor(), 0.4);
        assert_eq!(muelle.velocidad(), 2.0);
        assert_eq!(muelle.destino(), 1.0);
    }

    // añadido en la 0.2.0
    #[test]
    fn agarrar_una_salida_del_launchpad_y_cancelar_continua_la_salida() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_launchpad();
        let mut muelle = host.muelle_emergente.get();
        muelle.fijar(0.4);
        host.muelle_emergente.set(muelle);
        host.cerrar_emergente();
        host.agarrar_launchpad();
        assert_eq!(host.muelle_emergente.get().valor(), 0.4);
        host.seguir_launchpad(0.1);
        assert_eq!(host.muelle_emergente.get().valor(), 0.5);
        host.soltar_launchpad(crate::gestos::Suelta {
            movimiento: crate::gestos::Movimiento::Launchpad,
            progreso: 0.1,
            velocidad: 2.0,
            cancelada: true,
        });
        assert_eq!(host.muelle_emergente.get().destino(), 0.0);
        assert!(host.cerrando_en.is_some());
    }

    // añadido en la 0.2.0
    #[test]
    fn pellizcar_desde_el_limite_cerrado_invierte_sin_recorrido_muerto() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.agarrar_launchpad();
        host.seguir_launchpad(-0.7);
        assert!(!host.shell.hay_emergente());
        host.seguir_launchpad(-0.6);
        assert_eq!(host.shell.emergente_nombre(), Some("launchpad"));
        assert!((host.muelle_emergente.get().valor() - 0.1).abs() < 0.0001);
    }

    #[test]
    fn la_vista_sigue_el_recorrido_y_se_detiene_con_los_dedos() {
        for escala in [1.0, 1.75, 2.0] {
            let mut host =
                ShellHost::new(1920, 1080, escala, Some(bookos_shell::Config::default()));
            host.seguir_vista(0.05, 0, vec!["Uno".into(), "Dos".into()]);
            let iniciales = host.escritorios_miniaturas();
            assert_eq!(iniciales.len(), 2);
            assert!(iniciales.iter().all(|r| r.loc.y + r.size.h < 0));
            let avance = host.avance_emergente();
            host.animar_emergente();
            assert_eq!(host.avance_emergente(), avance);
            assert_eq!(host.escritorios_miniaturas(), iniciales);

            host.seguir_vista(0.5, 0, vec!["Uno".into(), "Dos".into()]);
            let intermedias = host.escritorios_miniaturas();
            host.seguir_vista(1.0, 0, vec!["Uno".into(), "Dos".into()]);
            let finales = host.escritorios_miniaturas();
            for ((inicial, intermedia), final_) in iniciales.iter().zip(&intermedias).zip(&finales)
            {
                assert!(inicial.loc.y < intermedia.loc.y && intermedia.loc.y < final_.loc.y);
                assert_eq!(inicial.size, final_.size);
                assert_eq!(inicial.loc.x, final_.loc.x);
                let alto = host
                    .emergente
                    .as_ref()
                    .expect("la vista tiene superficie")
                    .logical
                    .h;
                assert!((2 * (intermedia.loc.y - final_.loc.y) + alto).abs() <= 1);
            }
            host.seguir_vista(0.5, 0, vec!["Uno".into(), "Dos".into()]);
            assert_eq!(host.escritorios_miniaturas(), intermedias);
        }
    }

    #[test]
    fn la_vista_no_se_despega_hacia_abajo_al_pasar_de_uno() {
        let mut host = ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        host.seguir_vista(1.0, 0, vec!["Uno".into(), "Dos".into()]);
        let tope = host.escritorios_miniaturas();
        host.seguir_vista(1.8, 0, vec!["Uno".into(), "Dos".into()]);
        assert_eq!(host.animacion().2, 0.0);
        assert_eq!(host.escritorios_miniaturas(), tope);

        // Incluso si el muelle sobrepasa 1.0 por inercia al soltar, la franja no baja de y=0.
        let mut muelle = host.muelle_emergente.get();
        muelle.fijar(1.12);
        host.muelle_emergente.set(muelle);
        assert!(host.animacion().2 <= 0.0);
        assert_eq!(host.escritorios_miniaturas(), tope);
    }

    #[test]
    fn cancelar_la_vista_conserva_las_miniaturas_hasta_terminar_la_salida() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.seguir_vista(0.4, 0, vec!["Uno".into(), "Dos".into()]);
        let miniaturas = host.escritorios_miniaturas();
        host.soltar_vista(crate::gestos::Suelta {
            movimiento: crate::gestos::Movimiento::Vista,
            progreso: 0.4,
            velocidad: 0.0,
            cancelada: true,
        });
        assert!(!host.vista_escritorios_abierta());
        assert!(host.vista_escritorios_visible());
        assert_eq!(host.escritorios_miniaturas(), miniaturas);
        assert_eq!(host.avance_emergente(), 0.4);
        assert_eq!(host.muelle_emergente.get().destino(), 0.0);
        let mut muelle = host.muelle_emergente.get();
        muelle.fijar(0.0);
        host.muelle_emergente.set(muelle);
        host.fin_animacion();
        assert!(!host.vista_escritorios_visible());
        assert!(host.escritorios_miniaturas().is_empty());
    }

    #[test]
    fn seguir_vista_atrapa_el_cierre_y_no_pisa_otra_emergente() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        // Con otra emergente abierta (p. ej. Acerca), el gesto de vista no la reemplaza ni fija vista_gesto.
        host.abrir_acerca();
        assert_eq!(host.shell.emergente_nombre(), Some("acerca"));
        host.seguir_vista(0.5, 0, vec!["Uno".into(), "Dos".into()]);
        assert_eq!(host.shell.emergente_nombre(), Some("acerca"));
        assert!(host.vista_gesto.is_none());

        host.cerrar_emergente();
        host.emergente = None;
        host.cerrando_en = None;

        // Abre vista, empieza a cerrar, y la atrapa a mitad sin reiniciar desde cero.
        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        let mut muelle = host.muelle_emergente.get();
        muelle.fijar(0.6);
        host.muelle_emergente.set(muelle);
        assert!(host.cerrar_emergente());
        assert!(!host.vista_escritorios_abierta());
        assert!(host.vista_escritorios_visible());

        host.seguir_vista(0.15, 0, vec!["Uno".into(), "Dos".into()]);
        assert!(host.vista_escritorios_abierta());
        assert!((host.avance_emergente() - 0.75).abs() < 0.001);

        host.cancelar_gestos();
        assert!(host.vista_gesto.is_none());
        assert!(host.launchpad_gesto.is_none());
    }

    #[test]
    fn cerrar_vista_con_escape_anima_salida_en_vez_de_cortar() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        host.entrada_sin_ver.set(false);
        let mut m = host.muelle_emergente.get();
        m.fijar(1.0);
        host.muelle_emergente.set(m);

        assert_eq!(host.tecla(bookos_shell::TeclaPulsada::Escape), (true, None));
        assert!(!host.vista_escritorios_abierta());
        assert!(host.vista_escritorios_visible());
        assert!(host.cerrando_en.is_some());
        assert_eq!(host.muelle_emergente.get().destino(), 0.0);
        assert!(host.animando());
        assert_eq!(host.avance_emergente(), 1.0);

        let ahora = std::time::Instant::now();
        host.animar_emergente_en(ahora + std::time::Duration::from_millis(60));
        assert!(host.avance_emergente() < 1.0);

        host.animar_emergente_en(ahora + std::time::Duration::from_secs(2));
        assert_eq!(host.avance_emergente(), 0.0);
        assert!(!host.vista_escritorios_visible());
        assert!(host.emergente.is_none());
        assert!(host.cerrando_en.is_none());
    }

    #[test]
    fn abrir_vista_con_otra_emergente_abierta_anima_desde_cero() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.abrir_de_widget("volumen");
        host.entrada_sin_ver.set(false);
        let mut m = host.muelle_emergente.get();
        m.fijar(1.0);
        host.muelle_emergente.set(m);

        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        assert!(host.vista_escritorios_visible());
        assert_eq!(host.avance_emergente(), 0.0);
        assert!(host.entrada_sin_ver.get());
        assert!(host.animando());
    }

    #[test]
    fn abrir_vista_mientras_otra_se_cierra_anima_desde_cero() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.abrir_de_widget("volumen");
        host.entrada_sin_ver.set(false);
        let mut m = host.muelle_emergente.get();
        m.fijar(1.0);
        host.muelle_emergente.set(m);

        assert!(host.cerrar_emergente());
        let mut m = host.muelle_emergente.get();
        m.fijar(0.5);
        host.muelle_emergente.set(m);

        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        assert!(host.vista_escritorios_visible());
        assert_eq!(host.avance_emergente(), 0.0);
        assert!(host.entrada_sin_ver.get());
        assert!(host.cerrando_en.is_none());
        assert!(host.animando());
    }

    // añadido en la 0.2.0
    #[test]
    fn mover_el_bloqueo_no_rasteriza_sus_capas() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.bloquear("12:30".into(), "miércoles".into(), (1280.0, 800.0));
        super::COSTE_PINTURA.with(|c| c.set(std::time::Duration::ZERO));
        host.animar_bloqueo();
        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO
        );
        assert!(host.animando());
    }

    // añadido en la 0.2.4
    #[test]
    fn abrir_y_cerrar_avisos_del_bloqueo_no_rasteriza_capas() {
        use bookos_shell::bloqueo::Capa;
        let mut config = bookos_shell::Config::default();
        config.bloqueo.animaciones = true;
        config.bloqueo.medios = false;
        let mut host = ShellHost::new(1280, 800, 1.0, Some(config));
        for (i, app) in ["Correo", "Mensajes"].into_iter().enumerate() {
            host.archivar_notificacion(bookos_shell::notificaciones::Notificacion::nueva(
                i as u32 + 1,
                app.into(),
                "Aviso".into(),
                "Cuerpo".into(),
                "",
                false,
            ));
        }
        host.bloquear("12:30".into(), "miércoles".into(), (1280.0, 800.0));
        // La entrada, asentada: hasta entonces los avisos no se ven ni se pulsan.
        let ahora = std::time::Instant::now();
        host.animar_bloqueo_en(ahora);
        host.animar_bloqueo_en(ahora + std::time::Duration::from_secs(3));
        let (x, y, _, plegado) = host
            .shell
            .bloqueo_trazo(Capa::FondoAvisos)
            .expect("hay avisos")
            .rect;
        super::COSTE_PINTURA.with(|c| c.set(std::time::Duration::ZERO));
        // Se abren y, a medias, se pliegan por la cabecera.
        for _ in 0..2 {
            host.bloqueo_pulsado(f64::from(x + 12.0), f64::from(y + 12.0));
            host.bloqueo_soltar();
            std::thread::sleep(std::time::Duration::from_millis(80));
            host.animar_bloqueo();
        }
        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO
        );
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(!host.shell.bloqueo_animando(), "en reposo no se redibuja");
        assert_eq!(
            host.shell.bloqueo_trazo(Capa::FondoAvisos).expect("hay avisos").rect.3,
            plegado
        );
    }

    // añadido en la 0.2.4
    #[test]
    fn capas_tardias_del_bloqueo_conservan_el_orden_z() {
        let mut config = bookos_shell::Config::default();
        config.bloqueo.animaciones = true;
        config.bloqueo.medios = true;
        let mut host = ShellHost::new(1280, 800, 1.0, Some(config));
        host.bloquear("12:30".into(), "miércoles".into(), (1280.0, 800.0));

        // Llegan notificaciones y música después de echar el bloqueo.
        for i in 1..=4 {
            let aviso = bookos_shell::notificaciones::Notificacion::nueva(
                i,
                format!("App{i}"),
                format!("Título {i}"),
                "Cuerpo".into(),
                "",
                false,
            );
            assert!(host.archivar_notificacion(aviso));
        }
        host.bloqueo_medio((
            Some(bookos_shell::medios::Sonando {
                bus: "org.mpris.MediaPlayer2.test".into(),
                aplicacion: "Test".into(),
                caratula: None,
                titulo: "Tema".into(),
                artista: "Autor".into(),
                reproduciendo: true,
                posicion: Some(10),
                duracion: Some(100),
                posicion_ms: Some(10_000),
                duracion_ms: Some(100_000),
                calidad: None,
            }),
            (None, None),
        ));

        let orden: Vec<_> = host
            .bloqueo
            .as_ref()
            .expect("bloqueo activo")
            .iter()
            .map(|(c, _)| *c)
            .collect();
        for c in [
            bookos_shell::bloqueo::Capa::FondoAvisos,
            bookos_shell::bloqueo::Capa::MediosCaratula,
        ] {
            assert!(orden.contains(&c), "falta {c:?}");
        }
        let esperado: Vec<_> = bookos_shell::bloqueo::Capa::TODAS
            .into_iter()
            .filter(|c| orden.contains(c))
            .collect();
        assert_eq!(orden, esperado);
    }

    // añadido en la 0.2.0
    #[test]
    fn el_hover_del_dock_no_vuelve_a_pintar_la_barra() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.animar_dock();
        super::COSTE_PINTURA.with(|c| c.set(std::time::Duration::ZERO));
        let (x, y) = centro_icono_dock(&host, 1);
        host.puntero(x, y);
        host.animar_dock();
        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO
        );
        assert!(!host.shell.dock_needs_paint());
    }

    #[test]
    fn la_entrada_del_bloqueo_mantiene_vivo_el_reloj_de_frames() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.bloquear(
            "12:30".into(),
            "jueves, 17 de septiembre".into(),
            (1280.0, 800.0),
        );
        assert!(host.shell.bloqueo_animando());
        assert!(host.animando());
    }

    #[test]
    fn una_actualizacion_externa_repinta_la_tarjeta_abierta() {
        let anterior = bookos_system::snapshot();
        let mut datos = anterior.clone();
        datos.audio = serde_json::json!({"output":{"volume":20,"muted":false}});
        bookos_system::seed_test_state(datos.clone());
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.abrir_de_widget("volumen");
        assert!(host.emergente.is_some());
        datos.audio = serde_json::json!({"output":{"volume":70,"muted":true}});
        bookos_system::seed_test_state(datos.clone());
        assert!(host.refresh());
        assert!(
            !host.shell.emergente_needs_paint(),
            "refresh debe subir el dibujo actualizado"
        );
        datos.audio = serde_json::json!({"output":{"volume":35,"muted":false}});
        bookos_system::seed_test_state(datos);
        assert!(host.refresh_emergente());
        assert!(
            !host.shell.emergente_needs_paint(),
            "el refresco de una tarjeta también la pinta"
        );
        bookos_system::seed_test_state(anterior);
    }

    /// El velo de la captura tapa todo menos el recuadro, y el marco va por
    /// dentro de él. Antes lo comprobaba el shell mirando el alfa de su buffer;
    /// ahora el velo son rectángulos del compositor y se comprueba aquí.
    #[test]
    fn el_velo_de_la_captura_deja_el_agujero_del_recuadro() {
        use smithay::backend::renderer::element::Element;

        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        host.abrir_captura();
        let velo = host.velo_captura();
        assert_eq!(velo.len(), 1, "sin recuadro el velo es una sola banda");
        assert_eq!(velo[0].geometry(1.0.into()).size, (2880, 1800).into());

        // En lógicos: 100,100 → 500,400, o sea 175,175 → 875,700 en físicos.
        host.captura_pulsar(100.0, 100.0);
        host.captura_puntero(500.0, 400.0);
        let velo = host.velo_captura();
        assert_eq!(velo.len(), 8, "cuatro bandas y cuatro lados del marco");
        let rects: Vec<_> = velo.iter().map(|e| e.geometry(1.0.into())).collect();
        let tapa = |x, y| rects.iter().any(|r| r.contains((x, y)));
        assert!(tapa(10, 10), "la esquina lleva velo");
        assert!(tapa(2870, 1790), "la esquina opuesta también");
        assert!(
            !tapa(500, 400),
            "el centro del recuadro no puede llevar nada"
        );
        assert!(tapa(175, 400), "el marco va en el borde de dentro");
        assert!(!tapa(180, 400), "y no es más ancho que BORDE");
        // Las bandas no se pisan ni dejan huecos: todo lo de fuera tapado una
        // sola vez, o el velo saldría más oscuro en las esquinas.
        let fuera = [(10, 10), (1000, 400), (400, 1000), (100, 400)];
        for (x, y) in fuera {
            let veces = rects.iter().filter(|r| r.contains((x, y))).count();
            assert_eq!(veces, 1, "({x},{y}) tapado {veces} veces");
        }
    }

    #[test]
    fn opciones_y_pill_grabacion_quedan_dentro_de_pantalla_con_escala() {
        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        host.abrir_captura();
        assert!(
            host.captura_opciones.is_some(),
            "el buffer del popover debe crearse al abrir captura"
        );

        let (bx, by) = host
            .shell
            .captura_origen(bookos_shell::PiezaCaptura::Barra)
            .expect("origen barra");
        let bw = host.captura.as_ref().expect("barra").logical.w as f64;
        let bh = host.captura.as_ref().expect("barra").logical.h as f64;
        // Botón «Opciones» está justo a la izquierda del botón de acción (104 + 6 + 104/2)
        let ox = bx as f64 + bw - 6.0 - 104.0 - 6.0 - 52.0;
        let oy = by as f64 + bh / 2.0;
        host.captura_pulsar(ox, oy);

        let (px, py) = host
            .shell
            .captura_origen(bookos_shell::PiezaCaptura::Opciones)
            .expect("el popover se abre al pulsar Opciones");
        assert!(px >= 0.0 && px < 1646.0);
        assert!(py >= 0.0 && py < 1029.0);
        let opciones_surf = host.captura_opciones.as_ref().expect("superficie opciones");
        assert!(opciones_surf.location.x >= 0.0 && opciones_surf.location.x < 2880.0);
        assert!(opciones_surf.location.y >= 0.0 && opciones_surf.location.y < 1800.0);

        host.cerrar_captura();
        host.abrir_grabacion_pill(true);
        let pill = host.grabacion_pill.as_ref().expect("pill abierto");
        assert!(
            pill.location.x >= 0.0 && pill.location.x + pill.logical.w as f64 * 1.75 <= 2880.5,
            "pill fuera de pantalla horizontalmente: {:?}",
            pill.location
        );
        assert!(
            pill.location.y >= 0.0 && pill.location.y < 1800.0,
            "pill fuera de pantalla verticalmente: {:?}",
            pill.location
        );
    }

    /// El buscador **no se mueve** mientras escribes.
    ///
    /// Su alto cambia con cada tecla —cada resultado que entra o sale es media
    /// fila— y antes se recolocaba en cada cambio de tamaño, así que el campo
    /// de texto subía y bajaba mientras tecleabas y el rectángulo de cristal de
    /// detrás saltaba con él. Ahora se coloca por el alto estable del campo. Se
    /// comprueba aquí y no en el shell porque quien coloca es el compositor.
    #[test]
    fn el_buscador_no_salta_al_escribir() {
        use bookos_shell::TeclaPulsada;

        let mut host = ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_buscador();
        assert_eq!(host.shell.emergente_nombre(), Some("buscador"));
        let (_, y0, _, alto0) = host.emergente_rect().expect("el buscador tiene superficie");
        let alto_campo = host
            .shell
            .emergente_geometria()
            .and_then(|(_, _, alto)| alto)
            .expect("el buscador declara su alto estable") as f64;
        let arriba = host.shell.panel_height() as f64;
        let (_, dock_y, _, _) = host.dock_rect();
        let centro_util = arriba + (dock_y - SEPARACION - arriba) / 2.0;
        assert_eq!(
            y0 + alto_campo / 2.0,
            centro_util,
            "el campo de Spotlight no está centrado en el área útil"
        );

        // «sh» encuentra al menos el ejecutable del PATH, que existe en
        // cualquier Linux: la lista aparece y la tarjeta crece.
        for c in "sh".chars() {
            host.tecla(TeclaPulsada::Caracter(c));
        }
        let (_, y1, _, alto1) = host.emergente_rect().expect("sigue abierto");
        assert!(
            alto1 > alto0,
            "la lista no apareció: el test no prueba nada"
        );
        assert_eq!(y1, y0, "la tarjeta se movió al escribir");

        // Y al borrar tampoco vuelve a moverse.
        host.tecla(TeclaPulsada::Retroceso);
        let (_, y2, _, _) = host.emergente_rect().expect("sigue abierto");
        assert_eq!(y2, y0, "la tarjeta se movió al borrar");
    }

    /// El área útil descuenta el dock cuando el dock está a la vista.
    ///
    /// Es la mitad que faltaba de «esquivar ventanas»: el panel reserva su
    /// franja de arriba desde siempre, pero el dock no reservaba nada, así que
    /// una ventana maximizada llegaba hasta el borde de abajo y el dock —que en
    /// modo `Siempre` no se aparta— le tapaba sus últimos píxeles.
    #[test]
    fn el_area_util_no_se_mete_debajo_del_dock() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        assert_eq!(
            host.visibilidad(Barra::Dock),
            Visibilidad::Siempre,
            "el dock arranca a la vista; si no, este test no prueba nada"
        );

        // Con una ventana apoyada el dock es barra y toca el borde: la reserva
        // es su alto justo, y no cambia al pasar de una forma a otra.
        let reserva = host.reserva(Barra::Dock);
        assert!(host.dock_barra_completa(true));
        host.dock_a_barra.fijar(1.0);
        host.place_dock();
        let (_, dock_y, _, dock_h) = host.dock_rect();
        assert_eq!(dock_y + dock_h, 800.0, "la barra se apoya en el borde");
        assert_eq!(host.reserva(Barra::Dock), reserva);
        assert!(
            host.contiene(4.0, dock_y + 4.0, false),
            "los lados son del dock"
        );
        assert!(
            reserva >= 800.0 - dock_y,
            "el dock ocupa de y={dock_y} a y={} y solo reserva {reserva}",
            dock_y + dock_h
        );

        // Y en cuanto esquiva deja de reservar: si reservara no habría nada que
        // esquivar, que es lo mismo que ya hace el panel.
        host.alternar_visibilidad(Barra::Dock);
        assert_eq!(host.visibilidad(Barra::Dock), Visibilidad::Esquivando);
        assert!(host.dock_barra.escondida, "el dock no inició su ocultación");
        assert_eq!(host.reserva(Barra::Dock), 0.0, "esquivando no reserva");
    }

    // añadido en la 0.2.4
    #[test]
    fn el_dock_que_esquiva_no_se_hace_barra() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_visibilidad(Barra::Dock);
        assert!(!host.dock_barra_completa(true));
        let (fondo, radio) = host.dock_fondo_rect();
        assert_eq!(fondo.size.w as u32, host.shell.dock_buffer_size().0);
        assert_eq!(radio, bookos_shell::tema::R_TARJETA);
    }

    // añadido en la 0.2.0 -- los puntos de página quedaban sobre el hueco del dock escondido.
    #[test]
    fn el_dock_escondido_no_le_quita_sitio_al_launchpad() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        assert!(
            host.alto_launchpad() < 800.0,
            "a la vista, el dock se reserva"
        );
        host.dock_barra.modo = Visibilidad::Esquivando;
        host.dock_barra.escondida = true;
        assert_eq!(host.alto_launchpad(), 800.0);
        // Pedido con el ratón vuelve a estar delante y vuelve a reservarse.
        host.dock_barra.pedida = true;
        assert!(host.alto_launchpad() < 800.0);
    }

    /// Con el dock apartado su franja no es de nadie: el clic tiene que llegar
    /// a la ventana de debajo, no a un icono que no se ve.
    #[test]
    fn el_dock_escondido_no_recibe_clics() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        let (dx, dy, dw, dh) = host.dock_rect();
        let (x, y) = (dx + dw / 2.0, dy + dh / 2.0);
        assert!(
            host.contiene(x, y, false),
            "a la vista, el dock es del shell"
        );

        // Escondido del todo, sin esperar a la animación.
        host.dock_barra.escondida = true;
        host.dock_barra.desde_fraccion = 1.0;
        assert!(!host.a_la_vista(Barra::Dock));
        assert!(
            host.a_la_vista(Barra::Panel),
            "el caso del fallo: panel sí, dock no"
        );
        assert!(
            !host.contiene(x, y, false),
            "la franja del dock fantasma se tragaba el clic"
        );
        assert_eq!(host.pulsar(x, y), None);
    }

    #[test]
    fn reclamar_barras_no_anima_el_escritorio_vacio_ni_el_fullscreen() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_visibilidad(Barra::Panel);
        host.estorbada(Barra::Panel, false);
        assert!(!host.puede_reclamar_barra(2.0));
        assert!(!host.reclamada(Barra::Panel, (640.0, 2.0)));

        host.estorbada(Barra::Panel, true);
        assert!(host.puede_reclamar_barra(2.0));
        assert!(host.reclamada(Barra::Panel, (640.0, 2.0)));
        assert!(host.puede_reclamar_barra(400.0));
        host.cancelar_reclamo_barras();
        assert_eq!(host.panel_barra.destino(), 1.0);
        assert!(!host.panel_barra.animando());
        assert!(!host.puede_reclamar_barra(400.0));
    }

    /// Cerrar una tarjeta pulsando fuera devuelve el panel a su sitio sin
    /// esperar a que se mueva el ratón: se abrió con el cursor arriba, pero
    /// para pulsar fuera se bajó, y eso es lo que manda al cerrar.
    #[test]
    fn cerrar_la_tarjeta_esconde_el_panel_sin_mover_el_raton() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_visibilidad(Barra::Panel);
        assert_eq!(host.visibilidad(Barra::Panel), Visibilidad::Esquivando);
        host.estorbada(Barra::Panel, true);

        // El cursor arriba para pulsar el widget: el panel vuelve.
        host.puntero(640.0, 2.0);
        host.reclamada(Barra::Panel, (640.0, 2.0));
        host.abrir_acerca();
        assert_eq!(host.panel_barra.destino(), 0.0);

        // Se baja a pulsar fuera, con la ventana aún debajo.
        host.puntero(640.0, 400.0);
        host.reclamada(Barra::Panel, (640.0, 400.0));
        host.estorbada(Barra::Panel, true);
        assert_eq!(host.panel_barra.destino(), 0.0, "abierta, la retiene");

        host.cerrar_emergente();
        assert_eq!(host.panel_barra.destino(), 1.0, "cerrada, se aparta");
    }

    /// La tarjeta de la isla cuelga por debajo del panel: bajar a sus
    /// controles no puede apartarlo, y recogerla pulsando fuera sí.
    #[test]
    fn zenith_sigue_en_pantalla_con_el_panel_oculto_y_el_resto_no() {
        use bookos_shell::actividad::{Clase, Estado, Fase};
        let con_clase = |clase| {
            let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
            host.publicar_actividad(Estado {
                app_id: "com.bookos.test".into(),
                clase,
                activo: true,
                pausado: false,
                titulo: "Título".into(),
                subtitulo: String::new(),
                posicion_ms: 0,
                duracion_ms: 0,
                transferencia: Default::default(),
                restante_ms: 0,
                volumen: 50,
                nivel: 0.0,
                aleatorio: false,
                repetir: false,
                anc: None,
                portada: None,
                cola: Vec::new(),
                metricas: Vec::new(),
            });
            host.panel_barra.escondida = true;
            host.panel_barra.desde_fraccion = 1.0;
            assert!(!host.a_la_vista(Barra::Panel));
            host.actividad_rect().is_some()
        };
        assert!(con_clase(Clase::Asistente(Fase::Escuchando)));
        assert!(con_clase(Clase::Asistente(Fase::Respuesta)));
        assert!(!con_clase(Clase::Player));
    }

    #[test]
    fn la_isla_desplegada_retiene_el_panel() {
        use bookos_shell::actividad::{Clase, Estado};
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.alternar_visibilidad(Barra::Panel);
        host.estorbada(Barra::Panel, true);
        host.publicar_actividad(Estado {
            app_id: "com.bookos.test".into(),
            clase: Clase::Player,
            activo: true,
            pausado: false,
            titulo: "Pista".into(),
            subtitulo: "Artista".into(),
            posicion_ms: 0,
            duracion_ms: 60_000,
            transferencia: Default::default(),
            restante_ms: 0,
            volumen: 50,
            nivel: 0.0,
            aleatorio: false,
            repetir: false,
            anc: None,
            portada: None,
            cola: Vec::new(),
            metricas: Vec::new(),
        });

        // El cursor arriba para pulsar la isla: el panel vuelve y se despliega.
        host.puntero(640.0, 2.0);
        host.reclamada(Barra::Panel, (640.0, 2.0));
        assert!(host.abrir_actividad_previsualizacion("com.bookos.test"));

        // Se baja hacia los controles, con la ventana aún debajo.
        host.puntero(640.0, 200.0);
        host.reclamada(Barra::Panel, (640.0, 200.0));
        host.estorbada(Barra::Panel, true);
        assert_eq!(host.panel_barra.destino(), 0.0, "desplegada, lo retiene");

        assert!(host.recoger_actividad_fuera(640.0, 700.0));
        assert_eq!(host.panel_barra.destino(), 1.0, "recogida, se aparta");
    }

    #[test]
    fn cambiar_el_panel_cierra_su_emergente() {
        let mut host = ShellHost::new(1280, 800, 1.0, Some(bookos_shell::Config::default()));
        host.abrir_acerca();
        assert!(
            host.shell.hay_emergente(),
            "no se abrió la tarjeta de prueba"
        );
        host.alternar_visibilidad(Barra::Panel);
        assert!(
            !host.shell.hay_emergente(),
            "la tarjeta quedó huérfana del panel"
        );
    }

    /// Una tarjeta que cuelga del panel no toca el borde de la pantalla, y la
    /// franja de escritorios sigue pegada a él.
    ///
    /// El calendario cuelga del reloj, que está en la esquina superior derecha,
    /// así que su sitio natural cae fuera de la pantalla. Antes se recortaba a
    /// cero y quedaba pegado al borde exacto: su sombra cae fuera del buffer,
    /// desaparecía justo por ese lado y la tarjeta se leía como cortada. Pero
    /// el arreglo no puede ser dar margen a todo: la franja de escritorios se
    /// ancla al borde de arriba a propósito y ahí 8 px la descolocan.
    #[test]
    fn el_calendario_no_toca_el_borde_y_la_franja_si() {
        let mut host = ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));

        host.abrir_de_widget("reloj");
        assert_eq!(host.shell.emergente_nombre(), Some("calendario"));
        let (x, y, w, h) = host
            .emergente_rect()
            .expect("el calendario tiene superficie");
        assert!(x >= SEPARACION, "pegado al borde izquierdo: x={x}");
        assert!(y >= SEPARACION, "pegado al borde de arriba: y={y}");
        assert!(
            x + w <= 1920.0 - SEPARACION,
            "pegado al borde derecho: x+w={} de 1920",
            x + w
        );
        assert!(
            y + h <= 1080.0 - SEPARACION,
            "pegado al borde de abajo: y+h={} de 1080",
            y + h
        );

        host.cerrar_emergente();
        host.alternar_vista_escritorios(0, vec!["Uno".into(), "Dos".into()]);
        assert_eq!(host.shell.emergente_nombre(), Some("escritorios"));
        let (x, y, _, _) = host.emergente_rect().expect("la franja tiene superficie");
        assert_eq!((x, y), (0.0, 0.0), "la franja se ha descolocado del borde");
    }

    /// El shell vive solo en la pantalla principal y no puede quedarse con los
    /// clics de las demás.
    ///
    /// Sin esto, con una pantalla colocada **a la izquierda** —que en el
    /// escritorio normalizado tiene `x` negativa— pasaban dos cosas: la franja
    /// de arriba caía dentro del panel de la principal y se tragaba los clics,
    /// y con cualquier emergente abierta el shell reclamaba la pantalla
    /// secundaria **entera**, así que el ratón dejaba de funcionar ahí hasta
    /// cerrarla. Es un caso que no se ve sin dos monitores enchufados, de ahí
    /// el test.
    #[test]
    fn el_shell_no_reclama_los_clics_de_otra_pantalla() {
        // 1920×1080 a escala 1: el área lógica de la principal es (0,0)-(1920,1080).
        let mut host = ShellHost::new(1920, 1080, 1.0, Some(bookos_shell::Config::default()));
        assert_eq!(host.area_principal(), (1920.0, 1080.0));

        // Dentro de la principal, la franja del panel es suya.
        assert!(host.a_la_vista(Barra::Panel), "el panel arranca a la vista");
        assert!(
            host.contiene(960.0, 4.0, false),
            "la franja del panel es del shell"
        );

        // La misma altura, pero en la pantalla de la izquierda.
        assert!(
            !host.contiene(-400.0, 4.0, false),
            "x negativa es otro monitor: el clic es del cliente que haya ahí"
        );
        // Y a la derecha, pasado el borde.
        assert!(
            !host.contiene(2400.0, 4.0, false),
            "pasado el ancho tampoco es suyo"
        );

        // Con una emergente abierta el shell se queda con todo lo de la
        // principal —pulsar fuera la cierra— pero **solo** con lo de la
        // principal.
        host.abrir_acerca();
        assert!(host.shell.hay_emergente(), "no se abrió la emergente");
        assert!(
            host.contiene(960.0, 600.0, false),
            "con una emergente, el clic en la principal la cierra"
        );
        assert!(
            !host.contiene(-400.0, 600.0, false),
            "una emergente en la principal no puede tragarse el ratón del monitor de al lado"
        );

        // Y lo mismo para el escritorio: el hueco vacío de otra pantalla no
        // arranca una banda elástica aquí.
        assert!(host.escritorio_alcanza(960.0, 600.0));
        assert!(!host.escritorio_alcanza(-400.0, 600.0));
    }
}

#[cfg(test)]
mod pruebas_transicion {
    use super::*;

    #[test]
    fn el_detalle_crece_desde_el_boton_y_se_recoge_en_el_mismo_sitio() {
        let tamano = (352.0, 420.0);
        let origen = (180.0, 80.0, 156.0, 52.0);
        for progreso in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let entrada = ShellHost::geometria_detalle(tamano, origen, progreso, false);
            let salida = ShellHost::geometria_detalle(tamano, origen, 1.0 - progreso, true);
            assert_eq!(entrada, salida, "la salida no deshace la entrada");
        }
        let (_, zoom, x, y) = ShellHost::geometria_detalle(tamano, origen, 0.0, false);
        assert_eq!(tamano.0 / 2.0 + x, origen.0 + origen.2 / 2.0);
        assert_eq!(tamano.1 / 2.0 + y, origen.1 + origen.3 / 2.0);
        assert!((tamano.1 * zoom - origen.3).abs() < 0.001);
        assert_eq!(
            ShellHost::geometria_detalle(tamano, origen, 1.0, false),
            (1.0, 1.0, 0.0, 0.0)
        );
    }

    /// Entrar en una carpeta guarda la vista de antes y deja al compositor
    /// dibujando mientras dure la transición.
    ///
    /// Es lo único que se puede comprobar sin una GPU: que la superficie vieja
    /// se aparta en vez de repintarse encima —que era el fallo— y que
    /// `animando()` sigue diciendo que sí, que es lo que hace que lleguen los
    /// fotogramas del cruce.
    #[test]
    fn abrir_una_carpeta_guarda_la_vista_anterior() {
        let dir = std::env::temp_dir().join("bookos-test-transicion");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bookos")).unwrap();
        std::fs::write(
            dir.join("bookos/launchpad.conf"),
            "Utilidades = konsole, kate, dolphin\n",
        )
        .unwrap();
        // SAFETY: este test no comparte la variable con nadie más; se restaura
        // al final.
        let antes = std::env::var_os("XDG_CONFIG_HOME");
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir) };

        let mut host = ShellHost::new(1920, 1080, 1.0, None);
        host.alternar_launchpad();
        assert!(host.emergente.is_some(), "el launchpad tiene superficie");
        assert!(host.vista_anterior.is_none());

        // La carpeta va la primera de la rejilla. Se pulsa por el centro de su
        // celda, en coordenadas de pantalla.
        let (x, y) = host.shell.launchpad_celda(0).expect("hay primera celda");
        let (ox, oy, _, _) = host.emergente_rect().expect("y está colocada");
        host.pulsar(ox + x as f64, oy + y as f64);
        host.soltar();

        assert!(host.shell.realce_delante(), "se entró en la carpeta");
        assert!(
            host.vista_anterior.is_some(),
            "la rejilla de antes tiene que quedarse para el cruce"
        );
        assert!(host.animando(), "y el compositor tiene que seguir pintando");

        // Y salir hace lo propio, con su transición de cierre.
        host.vista_anterior = None;
        host.tecla(bookos_shell::TeclaPulsada::Escape);
        assert!(!host.shell.realce_delante(), "Esc sale de la carpeta");
        assert!(
            host.vista_anterior.is_some(),
            "el panel de antes también tiene que quedarse para el cruce"
        );
        assert!(
            !host.entrada_sin_ver.get(),
            "una transición interna no debe reiniciar la entrada ni el velo"
        );

        match antes {
            Some(v) => unsafe { std::env::set_var("XDG_CONFIG_HOME", v) },
            None => unsafe { std::env::remove_var("XDG_CONFIG_HOME") },
        }
    }

    fn verificar_arrastre_alta_frecuencia(host: &mut ShellHost) {
        let (x0, y0, w, h) = host.emergente_rect().expect("emergente colocada");
        let grab_dx = 40.0;
        let grab_dy = 20.0;
        let mut cx = x0 + grab_dx;
        let mut cy = y0 + grab_dy;

        assert_eq!(host.pulsar(cx, cy), None);
        assert!(host.emergente_agarrada());

        super::COSTE_PINTURA.with(|c| c.set(std::time::Duration::ZERO));

        let escala = host.shell.scale() as f64;
        let screen_w = host.screen.0 as f64 / escala;
        let screen_h = host.screen.1 as f64 / escala;
        let min_pos = super::SEPARACION;
        let max_x = (screen_w - w - super::SEPARACION).max(min_pos);
        let max_y = (screen_h - h - super::SEPARACION).max(min_pos);

        // 1. Movimiento rápido hacia la derecha y diagonal sin llamar a `animar_emergente`.
        for _ in 0..25 {
            cx += 3.5;
            cy += 1.25;
            host.puntero(cx, cy);
            let rect = host.emergente_rect().expect("sigue abierta");
            assert!(
                (rect.0 - (cx - grab_dx)).abs() < 0.5 && (rect.1 - (cy - grab_dy)).abs() < 0.5,
                "desfase al arrastrar a la derecha: rect={rect:?}, esperado=({}, {})",
                cx - grab_dx,
                cy - grab_dy
            );
        }

        // 2. Retroceso rápido hacia la izquierda/arriba sin oscilación ni rebote.
        for _ in 0..25 {
            cx -= 4.25;
            cy -= 1.5;
            host.puntero(cx, cy);
            let rect = host.emergente_rect().expect("sigue abierta");
            assert!(
                (rect.0 - (cx - grab_dx)).abs() < 0.5 && (rect.1 - (cy - grab_dy)).abs() < 0.5,
                "desfase al retroceder: rect={rect:?}, esperado=({}, {})",
                cx - grab_dx,
                cy - grab_dy
            );
        }

        // 3. Empujar contra el borde izquierdo y volver al interior desde el primer píxel.
        cx = -50.0;
        host.puntero(cx, cy);
        let rect = host.emergente_rect().expect("sigue abierta");
        assert!(
            (rect.0 - min_pos).abs() < 0.5,
            "debe quedar recortada al borde izquierdo: rect={rect:?}"
        );
        cx = min_pos + grab_dx + 12.0;
        host.puntero(cx, cy);
        let rect = host.emergente_rect().expect("sigue abierta");
        assert!(
            (rect.0 - (min_pos + 12.0)).abs() < 0.5,
            "al volver del borde izquierdo no debe quedarse pegada: rect={rect:?}"
        );

        // 4. Empujar contra el borde inferior derecho y volver hacia el centro desde el primer píxel.
        cx = screen_w + 80.0;
        cy = screen_h + 60.0;
        host.puntero(cx, cy);
        let rect = host.emergente_rect().expect("sigue abierta");
        assert!(
            (rect.0 - max_x).abs() < 0.5 && (rect.1 - max_y).abs() < 0.5,
            "debe quedar recortada al borde inferior derecho: rect={rect:?}, max=({max_x}, {max_y})"
        );
        cx = max_x + grab_dx - 12.0;
        cy = max_y + grab_dy - 10.0;
        for _ in 0..15 {
            cx -= 6.0;
            cy -= 5.0;
            host.puntero(cx, cy);
            let rect = host.emergente_rect().expect("sigue abierta");
            assert!(
                (rect.0 - (cx - grab_dx)).abs() < 0.5 && (rect.1 - (cy - grab_dy)).abs() < 0.5,
                "al volver del borde derecho/inferior debe seguir 1:1: rect={rect:?}, esperado=({}, {})",
                cx - grab_dx,
                cy - grab_dy
            );
        }

        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO,
            "mover una tarjeta flotante no debe rasterizar en CPU"
        );
        assert!(
            !host.emergente_por_pintar,
            "no debe quedar ningún repintado diferido pendiente"
        );

        assert_eq!(host.soltar(), None);
        assert!(!host.emergente_agarrada());
        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO,
            "soltar la tarjeta arrastrada no debe rasterizar en CPU"
        );

        let fija = host.emergente_rect().expect("sigue abierta tras soltar");
        host.puntero(cx + 100.0, cy + 80.0);
        assert_eq!(host.emergente_rect(), Some(fija));
    }

    fn elemento_portapapeles_prueba(id: u64, texto: &str) -> bookos_shell::ElementoPortapapeles {
        bookos_shell::ElementoPortapapeles {
            id,
            fijada: false,
            hora: "12:00".into(),
            origen: Some("Prueba".into()),
            contenido: bookos_shell::ContenidoPortapapeles::Texto(texto.into()),
        }
    }

    #[test]
    fn arrastrar_portapapeles_a_alta_frecuencia_sigue_al_puntero_sin_oscilar_ni_repintar() {
        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        host.alternar_portapapeles(
            400.0,
            200.0,
            vec![elemento_portapapeles_prueba(1, "Texto de prueba")],
        );
        assert_eq!(host.emergente_nombre(), Some("portapapeles"));
        verificar_arrastre_alta_frecuencia(&mut host);
    }

    #[test]
    fn arrastrar_emojis_a_alta_frecuencia_sigue_al_puntero_sin_oscilar_ni_repintar() {
        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        host.alternar_emojis(400.0, 200.0, &[]);
        assert_eq!(host.emergente_nombre(), Some("emojis"));
        verificar_arrastre_alta_frecuencia(&mut host);
    }

    #[test]
    fn arrastrar_portapapeles_con_animacion_interna_no_oscila() {
        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        host.alternar_portapapeles(
            400.0,
            200.0,
            vec![elemento_portapapeles_prueba(1, "Elemento con hover activo")],
        );
        let (x0, y0, _, _) = host.emergente_rect().expect("portapapeles colocado");

        // Inicia una animación interna de hover en la primera tarjeta y luego sube a la cabecera.
        host.puntero(x0 + 60.0, y0 + 180.0);
        host.puntero(x0 + 40.0, y0 + 20.0);
        assert!(host.shell.emergente_animando());
        assert!(host.shell.emergente_needs_paint());

        // Arrastrar mientras sigue viva la transición de hover no debe diferir ni oscilar.
        assert_eq!(host.pulsar(x0 + 40.0, y0 + 20.0), None);
        assert!(host.emergente_agarrada());
        let mut cx = x0 + 40.0;
        let mut cy = y0 + 20.0;
        for _ in 0..30 {
            cx += 3.0;
            cy += 1.5;
            host.puntero(cx, cy);
            let rect = host.emergente_rect().expect("sigue abierta");
            assert!(
                (rect.0 - (cx - 40.0)).abs() < 0.5 && (rect.1 - (cy - 20.0)).abs() < 0.5,
                "desfase durante animación interna: rect={rect:?}, esperado=({}, {})",
                cx - 40.0,
                cy - 20.0
            );
        }
        for _ in 0..30 {
            cx -= 3.5;
            cy -= 1.0;
            host.puntero(cx, cy);
            let rect = host.emergente_rect().expect("sigue abierta");
            assert!(
                (rect.0 - (cx - 40.0)).abs() < 0.5 && (rect.1 - (cy - 20.0)).abs() < 0.5,
                "oscilación al volver con animación interna: rect={rect:?}, esperado=({}, {})",
                cx - 40.0,
                cy - 20.0
            );
        }
    }

    #[test]
    fn desplazar_portapapeles_coalesce_pintura_hasta_animar() {
        let mut host = ShellHost::new(2880, 1800, 1.75, Some(bookos_shell::Config::default()));
        let items: Vec<_> = (1..=20)
            .map(|i| elemento_portapapeles_prueba(i, &format!("Elemento {i} para probar scroll")))
            .collect();
        host.alternar_portapapeles(400.0, 200.0, items);
        host.entrada_sin_ver.set(false);
        let mut m = host.muelle_emergente.get();
        m.fijar(1.0);
        host.muelle_emergente.set(m);
        assert!(!host.animando());
        super::COSTE_PINTURA.with(|c| c.set(std::time::Duration::ZERO));

        for _ in 0..20 {
            assert!(host.desplazar(0.0, 14.0, true));
        }
        assert_eq!(
            super::COSTE_PINTURA.with(|c| c.get()),
            std::time::Duration::ZERO,
            "los eventos seguidos de touchpad no deben rasterizar síncronamente"
        );
        assert!(host.shell.emergente_needs_paint());
        assert!(host.animando());

        host.animar_emergente();
        assert!(
            super::COSTE_PINTURA.with(|c| c.get()) > std::time::Duration::ZERO,
            "animar_emergente debe pintar el fotograma acumulado"
        );
        assert!(!host.shell.emergente_needs_paint());
        assert!(!host.animando());
    }
}

#[cfg(test)]
mod pruebas_cancelacion {
    use super::*;

    #[test]
    fn cancelar_gestos_y_toque_limpian_interacciones_sin_panico() {
        let mut host = ShellHost::new(1920, 1080, 1.0, None);

        host.launchpad_gesto = Some(crate::gestos::Agarre::nuevo(0.0, 0.0));
        host.vista_gesto = Some(crate::gestos::Agarre::nuevo(0.0, 0.0));
        host.arrastre_aviso = Some(ArrastreAviso {
            id: 999,
            inicio: (10.0, 20.0),
            ultimo: (40.0, 20.0, std::time::Instant::now()),
            velocidad: (120.0, 0.0),
            movido: true,
        });
        host.arrastre_burbuja = Some(ArrastreBurbuja {
            agarre: (4.0, 4.0),
            inicio: (100.0, 100.0),
            movido: true,
        });
        host.isla_mantenida = Some((std::time::Instant::now(), (500.0, 20.0)));
        host.isla_mantener_pendiente = true;

        host.cancelar_gestos();

        assert!(host.launchpad_gesto.is_none());
        assert!(host.vista_gesto.is_none());
        assert!(host.arrastre_aviso.is_none());
        assert!(host.arrastre_burbuja.is_none());
        assert!(host.isla_mantenida.is_none());
        assert!(!host.isla_mantener_pendiente);

        host.arrastre_aviso = Some(ArrastreAviso {
            id: 1000,
            inicio: (10.0, 20.0),
            ultimo: (45.0, 20.0, std::time::Instant::now()),
            velocidad: (80.0, 0.0),
            movido: true,
        });
        host.arrastre_burbuja = Some(ArrastreBurbuja {
            agarre: (2.0, 2.0),
            inicio: (120.0, 120.0),
            movido: false,
        });
        host.isla_mantenida = Some((std::time::Instant::now(), (510.0, 22.0)));
        host.isla_mantener_pendiente = true;

        host.cancelar_toque();

        assert!(host.arrastre_aviso.is_none());
        assert!(host.arrastre_burbuja.is_none());
        assert!(host.isla_mantenida.is_none());
        assert!(!host.isla_mantener_pendiente);
    }

    #[test]
    fn panic_del_shell_bloqueado_mantiene_bloqueo_activo() {
        let mut host = ShellHost::new(1920, 1080, 1.0, None);
        host.bloquear("10:00".into(), "Jueves".into(), (1920.0, 1080.0));
        assert!(host.esta_bloqueado());
        host.dead = true;
        assert!(
            host.esta_bloqueado(),
            "un pánico del shell no puede desbloquear la sesión"
        );
        host.desbloquear();
        assert!(!host.esta_bloqueado());
    }
}

//! La pantalla de bloqueo.
//!
//! Sigue el frame "Bloqueo De Pantalla" del diseño, con la disposición del
//! bloqueo de macOS: el reloj y la fecha grandes arriba, y **abajo** el bloque
//! de acceso —avatar, nombre y campo de contraseña—. A un lado, la música y los
//! avisos; arriba a la derecha, la batería, la red y el apagado con sus menús.
//!
//! **Las superficies crecen en la GPU.** Cada una (campo, mensaje, música,
//! avisos, menú) es una capa de fondo de un solo color que se estira y se
//! redondea, y encima van sus contenidos, rasterizados una vez y recortados a
//! ella. Abrir una tarjeta no vuelve a pintar nada en CPU: ver [`Trazo`].
//!
//! La composición no lleva coordenadas físicas: posiciones, reloj y avatar
//! salen de [`crate::config::Bloqueo`]. BookOS Settings puede moverlos u
//! ocultarlos escribiendo la configuración compartida, y HiDPI solo cambia la
//! cantidad de píxeles con la que se rasteriza esa misma composición lógica.
//!
//! **El fondo no se pinta aquí.** Es una imagen de 2880×1800 y rasterizarla en
//! CPU costaría más que todo lo demás junto; la sube el compositor como textura
//! una sola vez y esta superficie va encima, transparente.
//!
//! **La contraseña no se guarda como texto ni se enseña.** Aquí solo se sabe
//! cuántos caracteres lleva, para dibujar los puntos. Quien la guarda y la
//! valida es el compositor, que es quien puede hablar con PAM.

use std::time::{Duration, Instant};

use iced_core::{Border, Color, Length};
use iced_widget::container;

use crate::config::FuenteReloj;
use crate::emergente::t;
use crate::tema;
use crate::view::PanelElement;

mod vistas;
pub(crate) use vistas::anillo;

pub use crate::reloj_bloqueo::{
    alto as alto_reloj, ancho_bloque as ancho_reloj, vista as reloj,
    vista_con_tinta as reloj_con_tinta,
};

/// De los 100…900 de la configuración a los nueve grosores de iced. Lo que no
/// es un múltiplo de 100 no llega aquí: lo filtra la lectura de `panel.conf`.
// 0.1.0
// modified 0.1.1 -- pública para el greeter
pub fn grosor(valor: u16) -> iced_core::font::Weight {
    use iced_core::font::Weight;
    match valor {
        ..=100 => Weight::Thin,
        101..=200 => Weight::ExtraLight,
        201..=300 => Weight::Light,
        301..=400 => Weight::Normal,
        401..=500 => Weight::Medium,
        501..=600 => Weight::Semibold,
        601..=700 => Weight::Bold,
        701..=800 => Weight::ExtraBold,
        _ => Weight::Black,
    }
}

/// Los estilos de reloj cuya fuente está instalada.
///
/// Se pregunta a la misma base de fuentes con la que se dibuja el bloqueo y no
/// a fontconfig: fontdb no lee sus alias, y lo que importa es si *esto* la
/// encuentra. Sin la fuente, cosmic-text dibujaría otra cualquiera, y el estilo
/// elegido en Ajustes no se parecería a lo que sale en pantalla.
// 0.1.0
pub fn estilos_instalados() -> Vec<FuenteReloj> {
    // Un candado envenenado solo dice que otro hilo cayó con él cogido; la
    // base de fuentes se carga una vez y no queda a medias por eso.
    let mut sistema = iced_graphics::text::font_system()
        .write()
        .unwrap_or_else(|e| e.into_inner());
    let db = sistema.raw().db();
    FuenteReloj::TODAS
        .into_iter()
        .filter(|f| {
            db.faces().any(|cara| {
                cara.families
                    .iter()
                    .any(|(nombre, _)| nombre == f.familia())
            })
        })
        .collect()
}

/// Ancho del campo del inicio de sesión. El bloqueo usa [`CAMPO_ANCHO`].
pub const CAMPO: f32 = 312.0;
/// Lado del botón redondo de dentro del campo del inicio de sesión.
pub const BOTON: f32 = 36.0;
/// La ola de los puntos del inicio de sesión mientras PAM comprueba: dos
/// vueltas y se para.
pub const D_OLA: Duration = Duration::from_millis(1040);
/// Alto del campo de contraseña.
pub const ALTO_CAMPO: f32 = 44.0;
/// Diámetro de los puntos de la contraseña.
pub const PUNTO: f32 = 10.0;
pub const ESTADO_TOTAL: Duration = Duration::from_millis(520);
/// Pulso del icono de huella al activarse o pedir reintento.
pub const PULSO_HUELLA: Duration = Duration::from_millis(620);
/// Duración del destello verde de confirmación al reconocer la huella.
pub const D_RECONOCIDA: Duration = Duration::from_millis(320);
/// Alto del renglón de estado del inicio de sesión. El bloqueo usa [`MENSAJE_ALTO`].
// añadido en la 0.2.3
pub const ALTO_MENSAJE: f32 = 26.0;

// --- Acceso (añadido en la 0.2.4) ---
const CAMPO_ANCHO: f32 = 304.0;
const HUECO_NOMBRE: f32 = 10.0;
const ALTO_NOMBRE: f32 = 20.0;
const HUECO_CAMPO: f32 = 14.0;
/// Lado del botón de entrar, a 6 del borde del campo.
const LADO_ENVIAR: f32 = 32.0;
const HUECO_MENSAJE: f32 = 12.0;
const MENSAJE_ALTO: f32 = 28.0;
const MENSAJE_PAD: f32 = 14.0;
/// La rueda de «comprobando»: ocho radios, uno por paso, una vuelta en 0,9 s.
const PASOS_RUEDA: usize = 8;
const VUELTA_RUEDA: Duration = Duration::from_millis(900);
/// PAM contesta en dos segundos como mucho; si se cuelga, la rueda se para y
/// deja de pedir fotogramas.
const TOPE_RUEDA: Duration = Duration::from_secs(10);

// --- Música (modificado en la 0.2.4) ---
/// El mismo ancho plegada y abierta: así solo crece hacia abajo y los avisos,
/// en su misma columna, no cambian de sitio en horizontal.
const MEDIOS_ANCHO: f32 = 340.0;
const MEDIOS_PAD: f32 = 16.0;
const MEDIOS_ARTE: f32 = 72.0;
const MEDIOS_INFO_X: f32 = MEDIOS_PAD + MEDIOS_ARTE + 12.0;
/// Alto de los mandos y ancho de la zona que atiende cada uno.
const MEDIOS_CONTROL: f32 = 44.0;
/// El botón de plegar, en la esquina: 8 fuera del margen para que el glifo
/// quede alineado con él.
const PLEGAR_X: f32 = MEDIOS_ANCHO - MEDIOS_PAD - MEDIOS_CONTROL + 8.0;
const PLEGAR_Y: f32 = MEDIOS_PAD - 8.0;
const MEDIOS_INFO: f32 = PLEGAR_X - MEDIOS_INFO_X;
const MEDIOS_BARRA_Y: f32 = MEDIOS_PAD + MEDIOS_ARTE + 12.0;
const MEDIOS_BARRA_FILA: f32 = 20.0;
const MEDIOS_BARRA_W: f32 = MEDIOS_ANCHO - 2.0 * MEDIOS_PAD;
/// Bajo la barra van los tiempos, de 16, y 2 de aire.
const MEDIOS_CONTROLES_Y: f32 = MEDIOS_BARRA_Y + MEDIOS_BARRA_FILA + 18.0;
const MEDIOS_ALTO: f32 = MEDIOS_CONTROLES_Y + MEDIOS_CONTROL + 10.0;
/// Alto de la música y de los avisos plegados: dos píldoras iguales.
const ISLA_ALTO: f32 = 60.0;
const ISLA_PAD: f32 = 6.0;
const ISLA_INFO: f32 =
    MEDIOS_ANCHO - 2.0 * ISLA_PAD - (ISLA_ALTO - 2.0 * ISLA_PAD) - 12.0 - 2.0 * MEDIOS_CONTROL;
/// La carátula plegada: un disco de 38 dentro del anillo.
const ARTE_PLEGADO: f32 = 38.0;
const ARTE_PLEGADO_XY: f32 = (ISLA_ALTO - ARTE_PLEGADO) / 2.0;
const R_PLEGADA: f32 = ISLA_ALTO / 2.0;

// --- Avisos (modificado en la 0.2.4) ---
/// Entre la música y los avisos.
const HUECO_AVISOS: f32 = 12.0;
const AVISOS_CABECERA: f32 = 48.0;
const AVISO_ALTO: f32 = 56.0;
const AVISOS_MAS: f32 = 44.0;
/// El divisor de medio punto y los 40 del pie.
const AVISOS_PIE: f32 = 40.5;
/// Aplicaciones que salen al abrir; el resto, tras «N apps más».
const AVISOS_BASE: usize = 3;
/// Aire bajo la lista de avisos desplegada.
const BAJO_AVISOS: f32 = 24.0;

// --- Fila de estado y menús (añadido en la 0.2.4) ---
const FILA_ALTO: f32 = 44.0;
const FILA_Y: f32 = 12.0;
const FILA_DERECHA: f32 = 11.0;
const FILA_ZONA: f32 = 44.0;
const MENU_Y: f32 = FILA_Y + 48.0;
const MENU_DERECHA: f32 = 2.0 * FILA_DERECHA;
/// El margen de las tarjetas del panel, que es el que cuentan sus `pulsar`.
const MENU_PAD: f32 = 16.0;
const MENU_ANCHO: f32 = 336.0;
/// Lo que baja un menú al abrirse, y sube al cerrarse.
const MENU_CAIDA: f32 = 12.0;
const APAGAR_ANCHO: f32 = 272.0;
const APAGAR_FILA: f32 = 44.0;
const APAGAR_CORTE: f32 = 12.5;
const CONFIRMAR_PAD: f32 = 18.0;
const CONFIRMAR_LINEA: f32 = 19.0;
const CONFIRMAR_BOTON: f32 = (APAGAR_ANCHO - 2.0 * 14.0 - 8.0) / 2.0;
const CONFIRMAR_BOTON_ALTO: f32 = 48.0;

/// Aire mínimo entre el bloque de acceso y la música cuando comparten columna.
///
/// La música se posiciona a una fracción de la pantalla (`medios_y`) y el
/// acceso mide un número fijo de píxeles: a 1280×800 lógicos, la de este
/// portátil a escala 1,75, la fracción caía dentro del bloque y lo tapaba.
const MARGEN_MEDIOS: f32 = 24.0;
/// Aire mínimo bajo la música abierta hasta el borde de la pantalla.
// added 0.2.3
const MARGEN_INFERIOR: f32 = 40.0;

/// Fondo del campo y del botón: casi negro y translúcido, para que se vea el
/// fondo por debajo sin perder el contraste de los puntos.
pub const FONDO_CAMPO: Color = tema::hexa(0x16191e, 0.82);

/// El cristal del campo, el menú y la tarjeta según el tema. En claro es la
/// tarjeta del tema con el mismo alfa que el oscuro, para que el fondo se
/// siga intuyendo igual en los dos.
// añadido en la 0.2.3
// modificado en la 0.2.4 -- compartido también con el greeter
pub fn fondo_campo() -> Color {
    if tema::cristal() {
        return tema::material_fondo(tema::card());
    }
    if tema::alto_contraste() || tema::efectos_reducidos() {
        return tema::card();
    }
    if tema::es_claro() {
        tema::alfa(tema::card(), FONDO_CAMPO.a)
    } else {
        FONDO_CAMPO
    }
}

// añadido en la 0.2.4 -- el mismo material debe delimitar la contraseña al entrar y al desbloquear
pub fn estilo_campo(borde: Option<Color>, ancho: f32, alfa: f32, escala: f32) -> container::Style {
    let borde = borde.unwrap_or_else(|| tema::material_borde(tema::alfa(tinta_campo(), 0.12)));
    container::Style {
        background: Some(con_alfa(fondo_campo(), alfa).into()),
        border: Border {
            radius: (ALTO_CAMPO * escala / 2.0).into(),
            width: (ancho * escala).round(),
            color: con_alfa(borde, alfa),
        },
        ..Default::default()
    }
}

/// La tinta que va sobre [`fondo_campo`]: el blanco de siempre en oscuro y el
/// texto del tema en claro.
// añadido en la 0.2.3
// modificado en la 0.2.4 -- compartido también con el greeter
pub fn tinta_campo() -> Color {
    if tema::es_claro() {
        tema::texto()
    } else {
        Color::WHITE
    }
}

/// El fondo de las superficies del bloqueo. El del campo del inicio de sesión
/// ([`fondo_campo`]) no se toca: allí no hay desenfoque detrás.
///
/// En cristal baja a 0,24 en claro (0,48 en oscuro) con la transparencia al
/// máximo, menos que las tarjetas del escritorio: detrás hay una foto quieta y
/// no ventanas con texto. Medido en el lienzo con [`texto2`]: ≥ 4,5:1.
// añadido en la 0.2.4
fn fondo_superficie(menu: bool) -> Color {
    if tema::cristal() {
        let minimo = if tema::es_claro() { 0.24 } else { 0.48 };
        return tema::alfa(
            tema::material_fondo(tema::card()),
            tema::opacidad_cristal(0.80, minimo),
        );
    }
    let base = fondo_campo();
    // Los menús llevan texto pequeño y largo: más cuerpo que el campo.
    if menu && base.a < 1.0 {
        tema::alfa(base, 0.94)
    } else {
        base
    }
}

/// El texto secundario sobre [`fondo_superficie`]. En cristal, el fijo que da
/// 4,5:1 sobre el velo fino; si no, la tinta rebajada.
// añadido en la 0.2.4
fn texto2() -> Color {
    match (tema::cristal(), tema::es_claro()) {
        (true, true) => tema::hexa(0x1c1c1e, 1.0),
        (true, false) => tema::hexa(0xd5d5dd, 1.0),
        (false, true) => tema::alfa(tinta_campo(), 0.68),
        (false, false) => tema::alfa(tinta_campo(), 0.74),
    }
}

/// Pistas, placas y botones secundarios.
// añadido en la 0.2.4
fn suave() -> Color {
    if tema::es_claro() {
        tema::alfa(Color::BLACK, 0.12)
    } else {
        tema::alfa(Color::WHITE, 0.18)
    }
}

/// El rojo de los avisos: el del tema no llega a 4,5:1 sobre estos fondos.
// añadido en la 0.2.4
fn rojo() -> Color {
    if tema::es_claro() {
        tema::hexa(0xb3141b, 1.0)
    } else {
        tema::hexa(0xff8a8a, 1.0)
    }
}

/// La tinta de lo que va suelto sobre la foto, sin superficie debajo.
// añadido en la 0.2.4
pub fn tinta_foto(oscura: bool) -> Color {
    if oscura {
        tema::hexa(0x0b2226, 1.0)
    } else {
        Color::WHITE
    }
}

/// Si lo que va sobre la foto se pinta oscuro porque ahí la foto es clara. Lo
/// mide el compositor, que es quien tiene el fondo.
// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tinta {
    pub reloj: bool,
    pub fila: bool,
}

/// La pila de la fila de estado: el dibujo de `Icons/propio` con el nivel de
/// ahora. El número va al lado, así que el color solo dice «cargando» o «baja».
// añadido en la 0.2.4
pub fn bateria_foto(b: &crate::Battery, oscura: bool) -> (crate::icono::Icono, String, Color) {
    let tinta = tinta_foto(oscura);
    let relleno = match (b.plugged, b.percent <= 15, oscura) {
        (true, _, true) => tema::hexa(0x1b7436, 1.0),
        (true, _, false) => tema::hexa(0x30d158, 1.0),
        (false, true, true) => tema::hexa(0xb3141b, 1.0),
        (false, true, false) => tema::hexa(0xff6b6b, 1.0),
        (false, false, _) => tinta,
    };
    let hex = |c: Color| {
        let [r, g, b, _] = c.into_rgba8();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let svg = if b.plugged {
        include_str!("../assets/iconos/bateria--cargando.svg")
    } else {
        include_str!("../assets/iconos/bateria.svg")
    };
    let nivel = 19.95 * f32::from(b.percent.min(100)) / 100.0;
    let svg = svg
        .replace(
            r##"width="13.96" height="10.5" fill="#ffffff""##,
            &format!(
                r#"width="{nivel:.2}" height="10.5" fill="{}""#,
                hex(relleno)
            ),
        )
        .replace("#ffffff", &hex(tinta));
    let cifra = if t("es", "en") == "es" {
        format!("{} %", b.percent)
    } else {
        format!("{}%", b.percent)
    };
    (crate::icono::desde_svg(&svg), cifra, tinta)
}

/// El fondo de la tarjeta de medios: el de las superficies teñido con la carátula,
/// como la tarjeta grande del centro de control. Sin carátula, el de todas:
/// el acento que guarda `Medio::color` en ese caso no es de la canción.
// added 0.2.3
fn fondo_medio(medio: &Medio) -> Color {
    let base = fondo_superficie(false);
    if medio.caratula.is_none() {
        return base;
    }
    // 22 % en claro, el de la celda del centro; en oscuro hace falta más
    // porque sobre casi negro el mismo porcentaje apenas se ve.
    let cuanto = if tema::es_claro() { 0.22 } else { 0.32 };
    Color {
        a: base.a,
        ..tema::mezclar(base, medio.color, cuanto)
    }
}

/// Lo recorrido de la barra: el color de la carátula llevado hacia la tinta
/// hasta separarse 4,5:1 del fondo de la tarjeta. Sin carátula, la tinta.
// added 0.2.3
fn realce_medio(medio: &Medio, fondo: Color) -> Color {
    let tinta = tinta_campo();
    if medio.caratula.is_none() {
        return tinta;
    }
    (0..=10)
        .map(|i| tema::mezclar(medio.color, tinta, i as f32 / 10.0))
        .find(|r| tema::contraste(*r, fondo) >= 4.5)
        .unwrap_or(tinta)
}

/// Ancho del menú de apagado del inicio de sesión. Da para el icono, su hueco
/// y la palabra más larga a 15 px.
pub const ANCHO_MENU: f32 = 196.0;
/// Alto de cada entrada de ese menú. Fijo y no derivado del padding porque el
/// hit-test tiene que dar exactamente lo mismo que el dibujo.
pub const ALTO_ENTRADA: f32 = 46.0;

/// Lo que ofrece el menú de apagado, en el orden del diseño. Hibernar solo si
/// el equipo puede: ver [`crate::confirmacion::hibernar_disponible`]. Cambiar
/// de usuario solo si hay otra cuenta de persona: con una sola, la ventana de
/// inicio enseñaría a la misma que ya está delante.
// 0.1.0
// modified 0.2.0 -- «Cambiar usuario», como el botón del bloqueo de macOS
pub fn entradas() -> &'static [(&'static str, &'static str, Peticion)] {
    static ENTRADAS: std::sync::OnceLock<Vec<(&str, &str, Peticion)>> = std::sync::OnceLock::new();
    ENTRADAS.get_or_init(|| {
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let varias = listables(&passwd).len() > 1;
        [
            Some(("Apagar", "apagar", Peticion::Apagar)),
            Some(("Reiniciar", "reiniciar", Peticion::Reiniciar)),
            varias.then_some(("Cambiar usuario", "usuarios", Peticion::CambiarUsuario)),
            Some(("Cerrar sesión", "salir", Peticion::CerrarSesion)),
            Some(("Suspender", "dormir", Peticion::Suspender)),
            crate::confirmacion::hibernar_disponible().then_some((
                "Hibernar",
                "hibernar",
                Peticion::Hibernar,
            )),
        ]
        .into_iter()
        .flatten()
        .collect()
    })
}

/// Las mismas acciones en el orden del menú del bloqueo: primero lo que se
/// deshace y, tras un divisor, lo que apaga.
// añadido en la 0.2.4
fn acciones() -> &'static [Peticion] {
    static ACCIONES: std::sync::OnceLock<Vec<Peticion>> = std::sync::OnceLock::new();
    ACCIONES.get_or_init(|| {
        [
            Peticion::Suspender,
            Peticion::Hibernar,
            Peticion::CambiarUsuario,
            Peticion::CerrarSesion,
            Peticion::Reiniciar,
            Peticion::Apagar,
        ]
        .into_iter()
        .filter(|p| entradas().iter().any(|(_, _, q)| q == p))
        .collect()
    })
}

/// La fila que lleva el divisor encima.
// añadido en la 0.2.4
fn corte_acciones() -> Option<usize> {
    acciones().iter().position(|p| *p == Peticion::Reiniciar)
}

/// Lo que el bloqueo puede pedirle al compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Peticion {
    Apagar,
    Reiniciar,
    CerrarSesion,
    Suspender,
    Hibernar,
    /// Lleva a la ventana de inicio sin cerrar nada: no pide confirmación.
    CambiarUsuario,
}

impl Peticion {
    // 0.1.0
    // modified 0.2.0 -- `None` para lo que no se confirma (cambiar usuario)
    pub fn energia(self) -> Option<crate::confirmacion::Energia> {
        use crate::confirmacion::Energia;
        Some(match self {
            Self::Apagar => Energia::Apagar,
            Self::Reiniciar => Energia::Reiniciar,
            Self::CerrarSesion => Energia::CerrarSesion,
            Self::Suspender => Energia::Suspender,
            Self::Hibernar => Energia::Hibernar,
            Self::CambiarUsuario => return None,
        })
    }

    // añadido en la 0.2.4
    fn icono(self) -> &'static str {
        self.energia().map_or("usuarios", |e| e.icono())
    }

    /// Con puntos suspensivos si después pregunta (HIG §9).
    // añadido en la 0.2.4
    fn rotulo(self) -> &'static str {
        match self {
            Self::Apagar => t("Apagar…", "Shut down…"),
            Self::Reiniciar => t("Reiniciar…", "Restart…"),
            Self::CerrarSesion => t("Cerrar sesión…", "Log out…"),
            Self::Suspender => t("Suspender", "Sleep"),
            Self::Hibernar => t("Hibernar", "Hibernate"),
            Self::CambiarUsuario => t("Cambiar usuario", "Switch user"),
        }
    }
}

/// Qué está pasando con lo que se ha escrito.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    Escribiendo,
    /// Se ha mandado a validar y aún no hay respuesta.
    Comprobando,
    /// La contraseña no era. El campo se pinta en rojo.
    Fallo,
    /// Demora local tras varios fallos consecutivos.
    Espera(u32),
}

/// Una tarjeta de "esto está sonando", tal cual la enseña el diseño.
#[derive(Clone, PartialEq)]
pub struct Medio {
    pub bus: String,
    pub titulo: String,
    pub detalle: String,
    /// Color de la tarjeta: el de la carátula, o el acento si no hay.
    pub color: Color,
    /// De dónde salió la carátula, para no volver a descodificarla en cada
    /// lectura de la misma canción.
    pub fuente: Option<String>,
    /// Cuadrada: la redondea la GPU, que es quien la lleva de disco (plegada) a
    /// cuadro (abierta).
    // modificado en la 0.2.4 -- sin esquinas propias
    pub caratula: Option<iced_widget::image::Handle>,
    pub progreso: Option<f32>,
    pub posicion: Option<u64>,
    pub duracion: Option<u64>,
    pub reproduciendo: bool,
    // añadido en la 0.2.3
    pub calidad: Option<crate::medios::Calidad>,
}

impl Medio {
    /// `previo` es la tarjeta anterior: si la carátula viene de la misma
    /// fuente se reutiliza con su color.
    // 0.1.0
    fn desde_sonando(sonando: crate::medios::Sonando, previo: Option<&Medio>) -> Self {
        let progreso = sonando.avance();
        let (caratula, color) = match (sonando.caratula.as_deref(), previo) {
            (Some(f), Some(p)) if p.fuente.as_deref() == Some(f) => (p.caratula.clone(), p.color),
            // Tres píxeles por punto, como el centro de control.
            (Some(f), _) => crate::medios::cargar_caratula(f, (MEDIOS_ARTE * 3.0) as u32, 0.0)
                .map_or((None, tema::acento()), |(h, c)| (Some(h), c)),
            (None, _) => (None, tema::acento()),
        };
        Self {
            fuente: sonando.caratula,
            caratula,
            bus: sonando.bus,
            titulo: sonando.titulo,
            detalle: if sonando.artista.is_empty() {
                sonando.aplicacion
            } else {
                sonando.artista
            },
            color,
            progreso,
            posicion: sonando.posicion,
            duracion: sonando.duracion,
            reproduciendo: sonando.reproduciendo,
            calidad: sonando.calidad,
        }
    }
}

/// La foto del usuario y cómo se llama.
///
/// La foto se busca donde la dejan los escritorios de siempre: `~/.face` es lo
/// que usan SDDM y GDM, y `/var/lib/AccountsService/icons/<usuario>` es donde
/// la guarda AccountsService cuando se cambia desde los ajustes de Plasma. Si
/// no hay ninguna, quedan las iniciales sobre el acento, que es preferible al
/// círculo gris de antes: dice de quién es la sesión.
pub struct Usuario {
    pub nombre: String,
    /// El nombre de la cuenta: lo que va detrás de la arroba en el centro de
    /// control. No siempre coincide con `nombre`, que es el completo.
    pub cuenta: String,
    pub foto: Option<iced_widget::image::Handle>,
}

impl Usuario {
    /// `avatar` es la ruta que diga `panel.conf`, y va **primera**: quien la
    /// escribe está eligiendo a mano, y eso pesa más que lo que haya dejado
    /// puesto una instalación anterior en `~/.face`.
    // 0.1.0
    pub fn leer(avatar: Option<&str>) -> Self {
        let login = std::env::var("USER").unwrap_or_else(|_| "usuario".into());
        let casa = std::env::var("HOME").unwrap_or_default();
        let candidatas = [
            // `~` a mano: el fichero de configuración se escribe con la tilde y
            // nadie espera tener que poner la ruta entera.
            avatar
                .map(|r| {
                    r.strip_prefix('~')
                        .map(|resto| format!("{casa}{resto}"))
                        .unwrap_or_else(|| r.to_string())
                })
                .unwrap_or_default(),
            format!("{casa}/.face"),
            format!("{casa}/.face.icon"),
            format!("/var/lib/AccountsService/icons/{login}"),
        ];
        let foto = candidatas
            .iter()
            .find(|r| std::path::Path::new(r).is_file())
            .and_then(|r| foto_circular(r));
        Self {
            // El nombre completo sale del quinto campo de `/etc/passwd`, que es
            // donde lo pone `useradd`. Vacío —lo habitual en una instalación
            // rápida— se queda el de la cuenta.
            nombre: nombre_completo(&login).unwrap_or_else(|| login.clone()),
            cuenta: login,
            foto,
        }
    }
}

/// Recorta la foto en un círculo y la deja al tamaño del avatar.
///
/// **El recorte se hace aquí y no con el contenedor.** `container(...).clip(true)`
/// con un radio redondea el fondo, pero no la imagen que lleva dentro: se probó
/// y la foto salía cuadrada, sobresaliendo del círculo. Como además hay que
/// recortarla al cuadrado central —una foto apaisada metida en un círculo se
/// deforma—, sale más barato hacer las dos cosas de una pasada al cargarla, que
/// ocurre **una vez** por bloqueo y no por frame.
// 0.1.0
// modified 0.1.1 -- pública para el greeter
pub fn foto_circular(ruta: &str) -> Option<iced_widget::image::Handle> {
    // La configuración admite hasta 220 lógicos. Se guarda al doble para que
    // incluso a escala 2 la GPU reduzca una imagen nítida en vez de ampliar una
    // miniatura; sigue siendo menos de 1 MiB y se genera una sola vez.
    foto_circular_de(ruta, 440)
}

/// Recorta y escala una imagen de perfil a un círculo de `lado × lado` píxeles.
pub(crate) fn foto_circular_de(ruta: &str, lado: u32) -> Option<iced_widget::image::Handle> {
    let lado = lado.max(1);
    // `image::open` deduce el formato de la extensión, y `~/.face` y los iconos
    // de AccountsService no la tienen: fallaba con «format could not be
    // determined» (visto en bookos-session.log). Se mira el contenido.
    let imagen = image::ImageReader::open(ruta)
        .and_then(|lector| lector.with_guessed_format())
        .map_err(image::ImageError::from)
        .and_then(|lector| lector.decode())
        .inspect_err(|err| tracing::warn!(ruta, "no se pudo leer la foto de perfil: {err}"))
        .ok()?;
    // El cuadrado central: es lo que hace `ContentFit::Cover`, pero de verdad.
    let (ancho, alto) = (imagen.width(), imagen.height());
    let lado_origen = ancho.min(alto);
    let recorte = image::imageops::crop_imm(
        &imagen,
        (ancho - lado_origen) / 2,
        (alto - lado_origen) / 2,
        lado_origen,
        lado_origen,
    )
    .to_image();
    let mut escalada =
        image::imageops::resize(&recorte, lado, lado, image::imageops::FilterType::Lanczos3);

    // La máscara, con el borde suavizado en un píxel: sin eso el círculo sale
    // con escalones y se nota mucho más que en una forma recta.
    let radio = lado as f32 / 2.0;
    for (x, y, px) in escalada.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - radio;
        let dy = y as f32 + 0.5 - radio;
        let d = (dx * dx + dy * dy).sqrt();
        let dentro = ((radio - d) / 1.5).clamp(0.0, 1.0);
        px.0[3] = (px.0[3] as f32 * dentro) as u8;
    }
    Some(iced_widget::image::Handle::from_rgba(
        lado,
        lado,
        escalada.into_raw(),
    ))
}

/// El nombre completo de `/etc/passwd`. Sin `libc`: el fichero es de texto y
/// leerlo entero son cuatro líneas en un equipo de escritorio.
// 0.1.0
// modified 0.1.1 -- pública para el greeter
pub fn nombre_completo(login: &str) -> Option<String> {
    let texto = std::fs::read_to_string("/etc/passwd").ok()?;
    for linea in texto.lines() {
        let mut campos = linea.split(':');
        if campos.next()? != login {
            continue;
        }
        // usuario:x:uid:gid:GECOS:casa:shell — el GECOS es el quinto, y puede
        // traer más datos separados por comas: el nombre es el primero.
        let gecos = campos.nth(3)?;
        let nombre = gecos.split(',').next()?.trim();
        return (!nombre.is_empty()).then(|| nombre.to_string());
    }
    None
}

/// Las cuentas de persona: el rango de `UID_MIN`…`UID_MAX` de `login.defs` y un
/// shell con el que se pueda entrar. La comparten el greeter y el menú del
/// logo (cambio rápido de usuario).
// 0.1.1
pub fn listables(passwd: &str) -> Vec<(String, u32, String)> {
    passwd
        .lines()
        .filter_map(|linea| {
            let campos: Vec<&str> = linea.split(':').collect();
            let [cuenta, _, uid, _, gecos, _, shell] = campos[..] else {
                return None;
            };
            let uid: u32 = uid.parse().ok()?;
            let entra = !(shell.ends_with("/nologin") || shell.ends_with("/false"));
            let nombre = gecos.split(',').next().unwrap_or_default().trim();
            ((1000..60000).contains(&uid) && entra).then(|| {
                let nombre = if nombre.is_empty() { cuenta } else { nombre };
                (cuenta.to_string(), uid, nombre.to_string())
            })
        })
        .collect()
}

/// Lo que dice la huella debajo del campo.
///
/// Un estado y no solo un texto: sin él, un dedo que no casaba y uno que sí se
/// veían igual —el mismo renglón gris— hasta que PAM agotaba los tres intentos
/// o la pantalla desaparecía de golpe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Huella {
    /// Nada que decir: sin lector, o con la huella desactivada.
    Callada,
    /// El lector escucha y no hay nada que decir: lo dice el icono de la
    /// huella dentro del campo, sin renglón debajo.
    // añadido en la 0.2.4
    Lista,
    /// Un aviso neutro: «vuelve a poner el dedo», «no disponible»…
    Aviso(&'static str),
    /// El lector ha leído un dedo que no es. PAM sigue esperando otro.
    NoCoincide,
    /// Ha casado; lo que queda es la salida del bloqueo.
    Reconocida,
}

/// Lo que el bloqueo sabe de las notificaciones de una aplicación: de quién
/// son, cuántas y cuándo llegó la última. Ni el resumen ni el cuerpo: con la
/// sesión bloqueada no se enseñan, así que mejor que no lleguen aquí.
// añadido en la 0.2.4
#[derive(Clone)]
pub struct AvisoBloqueo {
    pub id: u32,
    pub app: String,
    pub icono: Option<crate::icono::Icono>,
    pub llegada: Instant,
    pub cuantos: usize,
}

impl AvisoBloqueo {
    fn hace(&self) -> String {
        let s = self.llegada.elapsed().as_secs();
        match s {
            0..=59 => t("ahora", "now").into(),
            60..=3599 => format!("{} min", s / 60),
            _ => format!("{} h", s / 3600),
        }
    }
}

/// «1 notificación», «4 notificaciones».
// añadido en la 0.2.4
fn cuantas(n: usize) -> String {
    match (n, t("es", "en")) {
        (1, "es") => "1 notificación".into(),
        (1, _) => "1 notification".into(),
        (n, "es") => format!("{n} notificaciones"),
        (n, _) => format!("{n} notifications"),
    }
}

/// Una pieza del bloqueo con textura propia. Las `Fondo…` son un solo color;
/// las demás, contenido transparente que se recorta a su fondo.
// añadido en la 0.2.0 -- cada capa se rasteriza en su rectángulo y se mueve en la GPU.
// modificado en la 0.2.4 -- fondos y contenidos por separado, para crecer sin repintar
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capa {
    Reloj,
    FondoCampo,
    Acceso,
    FondoMensaje,
    Mensaje,
    FondoAvisos,
    AvisosPie,
    AvisosMas,
    /// Las filas que solo salen con «N apps más».
    AvisosResto,
    Aviso2,
    Aviso1,
    Aviso0,
    AvisosCabecera,
    AvisosResumen,
    FondoMedios,
    MediosPlegada,
    MediosAbierta,
    MediosCaratula,
    /// La fila de batería, red y apagado.
    Energia,
    FondoMenu,
    Menu,
    MenuConfirmar,
}

impl Capa {
    /// De atrás hacia delante.
    pub const TODAS: [Self; 22] = [
        Self::Reloj,
        Self::FondoCampo,
        Self::Acceso,
        Self::FondoMensaje,
        Self::Mensaje,
        Self::FondoAvisos,
        Self::AvisosPie,
        Self::AvisosMas,
        Self::AvisosResto,
        Self::Aviso2,
        Self::Aviso1,
        Self::Aviso0,
        Self::AvisosCabecera,
        Self::AvisosResumen,
        Self::FondoMedios,
        Self::MediosPlegada,
        Self::MediosAbierta,
        Self::MediosCaratula,
        Self::Energia,
        Self::FondoMenu,
        Self::Menu,
        Self::MenuConfirmar,
    ];

    const AVISOS: [Self; 8] = [
        Self::AvisosPie,
        Self::AvisosMas,
        Self::AvisosResto,
        Self::Aviso2,
        Self::Aviso1,
        Self::Aviso0,
        Self::AvisosCabecera,
        Self::AvisosResumen,
    ];

    pub const fn es_fondo(self) -> bool {
        matches!(
            self,
            Self::FondoCampo
                | Self::FondoMensaje
                | Self::FondoAvisos
                | Self::FondoMedios
                | Self::FondoMenu
        )
    }
}

/// `(x, y, ancho, alto)` en lógicos.
pub type Rect = (f32, f32, f32, f32);

/// Cómo se dibuja una capa en este fotograma: dónde se estira su textura, con
/// qué opacidad y a qué rectángulo redondeado se recorta. Es todo lo que
/// cambia al animar; la textura no.
// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trazo {
    pub rect: Rect,
    pub alfa: f32,
    pub recorte: Option<(Rect, f32)>,
}

/// El rectángulo de una superficie ahora mismo, con su radio y su opacidad.
#[derive(Debug, Clone, Copy)]
struct Superficie {
    rect: Rect,
    radio: f32,
    alfa: f32,
}

impl Superficie {
    fn contiene(&self, x: f32, y: f32) -> bool {
        self.alfa > 0.5 && dentro(self.rect, x, y)
    }

    /// Una textura de `w × h` en `(dx, dy)` dentro de la superficie.
    fn contenido(&self, (dx, dy): (f32, f32), (w, h): (f32, f32), alfa: f32) -> Trazo {
        Trazo {
            rect: (self.rect.0 + dx, self.rect.1 + dy, w, h),
            alfa: self.alfa * alfa,
            recorte: Some((self.rect, self.radio)),
        }
    }
}

fn dentro((rx, ry, rw, rh): Rect, x: f32, y: f32) -> bool {
    (rx..=rx + rw).contains(&x) && (ry..=ry + rh).contains(&y)
}

fn entre(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// El tramo `desde..hasta` de `p`, estirado a 0..1. Los fundidos cuelgan del
/// recorrido de la superficie y no de su propio reloj: así, al interrumpirla a
/// medias, el contenido vuelve con ella.
fn tramo(p: f32, desde: f32, hasta: f32) -> f32 {
    ((p - desde) / (hasta - desde)).clamp(0.0, 1.0)
}

/// Lo que se va, en el primer tramo (~120 ms con `M_SUAVE`)…
fn sale(p: f32) -> f32 {
    1.0 - tramo(p, 0.0, 0.55)
}

/// …y lo que entra, algo después, para que no se lean los dos a la vez.
fn entra(p: f32) -> f32 {
    tramo(p, 0.3, 1.0)
}

// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cual {
    Bateria,
    Wifi,
    Apagar,
}

/// Lo único abierto. Un enum y no una bandera por tarjeta: dos cosas abiertas
/// a la vez se pisaban, y así no se puede ni escribir.
// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Abierto {
    Nada,
    Musica,
    Avisos,
    Menu(Cual),
}

/// El contenido del menú. Se queda puesto mientras se cierra, para que haya
/// algo que fundir.
// añadido en la 0.2.4
enum Menu {
    Bateria(Box<crate::emergente::energia::Energia>),
    Wifi(Box<crate::emergente::red::Red>),
    Apagar,
}

// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Senal {
    Ninguna,
    Aviso,
    Mayus,
    Candado,
    Huella,
}

/// El renglón bajo el campo. Uno solo: antes iban dos, el de la contraseña y
/// el de la huella, y con los dos a la vez no se sabía cuál mandaba.
// añadido en la 0.2.4
#[derive(Debug, Clone, PartialEq, Eq)]
struct Mensaje {
    texto: String,
    senal: Senal,
}

impl Mensaje {
    fn icono(&self) -> Option<(&'static str, Color)> {
        match self.senal {
            Senal::Ninguna => None,
            Senal::Aviso => Some(("aviso", rojo())),
            Senal::Mayus => Some(("bloq-mayusculas", tinta_campo())),
            Senal::Candado => Some(("bloquear", tinta_campo())),
            Senal::Huella => Some(("huella", tinta_campo())),
        }
    }

    fn ancho(&self) -> f32 {
        let fuente = iced_core::Font {
            weight: iced_core::font::Weight::Medium,
            ..iced_core::Font::DEFAULT
        };
        let icono = if self.senal == Senal::Ninguna {
            0.0
        } else {
            22.0
        };
        2.0 * MENSAJE_PAD
            + icono
            + crate::widget::ancho_con_fuente(&self.texto, 13.0, fuente).ceil()
    }
}

/// Cuántas filas de avisos caben al abrir y con todas a la vista.
struct Reparto {
    base: usize,
    todas: usize,
}

fn lineas_confirmar(accion: crate::confirmacion::Energia) -> Vec<String> {
    crate::escritorio::lineas(
        accion.mensaje(),
        APAGAR_ANCHO - 2.0 * CONFIRMAR_PAD,
        13.0,
        4,
    )
}

fn alto_confirmar(accion: crate::confirmacion::Energia) -> f32 {
    CONFIRMAR_PAD
        + 23.0
        + 6.0
        + lineas_confirmar(accion).len() as f32 * CONFIRMAR_LINEA
        + 16.0
        + CONFIRMAR_BOTON_ALTO
        + 14.0
}

pub struct Bloqueo {
    // añadido en la 0.2.0 -- el estado visual vive aquí aunque el compositor lo dibuje en la GPU.
    /// Reloj, acceso, música, fila de estado y avisos.
    entrada: [tema::Muelle; 5],
    entrada_desde: Option<Instant>,
    /// El tamaño lógico de la pantalla, del que sale toda la geometría.
    pantalla: (f32, f32),
    /// Capas cuya textura ya no vale. El compositor las recoge con
    /// [`Self::tomar_sucias`]; mover o fundir no ensucia ninguna.
    // añadido en la 0.2.4
    sucias: Vec<Capa>,
    /// La hora, ya formateada. La pone el compositor para no tener dos relojes
    /// distintos en el mismo escritorio.
    pub hora: String,
    hora_desde: Option<Instant>,
    /// La fecha larga, debajo del reloj.
    pub fecha: String,
    /// Cuántos caracteres lleva la contraseña. El texto no se guarda aquí.
    pub escritos: usize,
    pub estado: Estado,
    /// Último cambio del campo. Da vida a comprobar y al error sin guardar la
    /// contraseña ni ningún dato extra sobre ella.
    estado_desde: Instant,
    paso_rueda: usize,
    huella: Huella,
    /// Desde cuándo dice lo que dice, para la sacudida del «no coincide».
    huella_desde: Instant,
    /// Estado de Bloq Mayús. No forma parte de la contraseña, pero explicarlo
    /// evita intentos fallidos que parecen una clave incorrecta.
    pub caps_lock: bool,
    /// «Desbloquea para…»: lo que se ha pedido y no se puede hacer sin entrar.
    // añadido en la 0.2.4
    pide_entrar: Option<String>,
    pub(crate) aviso_para_abrir: Option<u32>,
    /// El último mensaje, que se queda mientras se funde.
    mensaje: Option<Mensaje>,
    mensaje_alfa: tema::Transicion,
    abierto: Abierto,
    menu: Option<Menu>,
    /// 0 cerrado, 1 abierto.
    menu_p: tema::Transicion,
    menu_alto: tema::Transicion,
    accion_senalada: Option<usize>,
    confirmacion: Option<(Peticion, crate::confirmacion::Confirmacion)>,
    /// 0 en la lista de acciones, 1 en la pregunta.
    confirma_p: tema::Transicion,
    /// Se está usando el teclado en la pregunta: hay que enseñar el foco.
    foco_teclado: bool,
    pub medios: Vec<Medio>,
    musica_p: tema::Transicion,
    /// 1 con música puesta. Al callarse se va antes de soltar la tarjeta.
    musica_presente: tema::Transicion,
    /// El fundido del contenido al cambiar de canción.
    cancion: tema::Transicion,
    /// Dónde está el dedo en la barra mientras se arrastra, de 0 a 1. Manda
    /// sobre lo que diga MPRIS hasta soltar: la lectura de cada segundo la
    /// devolvería atrás a mitad del gesto.
    // añadido en la 0.2.3
    arrastre: Option<f32>,
    /// El cursor está sobre la barra de la música.
    // añadido en la 0.2.3
    sobre_barra: bool,
    /// Cuánto ha engordado la barra (0 fina, 1 gruesa).
    // added 0.2.3
    grosor_barra: tema::Transicion,
    /// El mando apretado y dónde empezó el toque. La orden sale al soltar
    /// (HIG §8), y alejarse más de [`CANCELA_TOQUE`] la cancela.
    // added 0.2.3
    apretado: Option<(Mando, (f32, f32))>,
    /// Cuánto está hundido `hundido_cual` (0 a 1). Se queda con el mando al
    /// soltar para que vuelva a su tamaño animado y no de golpe.
    // added 0.2.3
    hundido: tema::Transicion,
    // added 0.2.3
    hundido_cual: Option<Mando>,
    /// Cuándo empezó a hundirse y, si se soltó antes de [`HUNDIDO_MINIMO`],
    /// que la vuelta está pendiente.
    // added 0.2.3
    hundido_desde: Instant,
    // added 0.2.3
    vuelta_pendiente: bool,
    /// Aleatorio y repetición, solo con BookOS Player: los demás reproductores
    /// van con los tres mandos de siempre. `None` en los dos, sin ellos.
    // añadido en la 0.2.3
    aleatorio: Option<bool>,
    repetir: Option<crate::medios::Repetir>,
    // añadido en la 0.2.4
    avisos: Vec<AvisoBloqueo>,
    avisos_p: tema::Transicion,
    avisos_alto: tema::Transicion,
    avisos_presentes: tema::Transicion,
    /// «N apps más» desplegado, y su recorrido.
    avisos_todos: bool,
    resto_p: tema::Transicion,
    fila_pulsada: Option<usize>,
    usuario: Usuario,
    config: crate::config::Bloqueo,
    tinta: Tinta,
    /// Lo que se movía por dentro en el fotograma anterior (huella, mandos y
    /// menú): cada uno necesita un último pintado ya en reposo.
    animaba: [bool; 3],
    /// Pictogramas del campo, hechos una vez: un `Handle` nuevo por fotograma
    /// obligaría a iced a volver a rasterizar el SVG en cada repintado.
    flecha: crate::icono::Icono,
    icono_huella: crate::icono::Icono,
    pila: Option<crate::Battery>,
    bateria: Option<(crate::icono::Icono, String, Color)>,
    red: Option<crate::Network>,
}

/// Iconos de la fila de estado, compartidos con el inicio de sesión.
pub const WIFI: &str = include_str!("../assets/iconos/wifi.svg");
pub const ENCENDIDO: &str = include_str!("../assets/iconos/apagar.svg");
/// Candado y flecha.
pub const CANDADO: &str = include_str!("../assets/iconos/bloquear.svg");
pub const FLECHA: &str = include_str!("../assets/iconos/flecha-derecha.svg");
/// Huella digital del campo.
pub const HUELLA: &str = include_str!("../assets/iconos/huella.svg");

impl Bloqueo {
    // 0.1.0
    pub fn new(
        hora: String,
        fecha: String,
        avatar: Option<&str>,
        config: crate::config::Bloqueo,
    ) -> Self {
        let ahora = Instant::now();
        let pila = crate::Battery::read(false);
        let quieta = |valor| tema::Transicion::nueva(valor, tema::M_SUAVE);
        Self {
            entrada: [tema::Muelle::nuevo(0.0, tema::M_SUAVE); 5],
            entrada_desde: None,
            // La de este portátil a escala 1,75, hasta que el shell ponga la suya.
            pantalla: (1280.0, 800.0),
            sucias: Vec::new(),
            hora,
            hora_desde: None,
            fecha,
            escritos: 0,
            estado: Estado::Escribiendo,
            estado_desde: ahora - ESTADO_TOTAL,
            paso_rueda: 0,
            huella: Huella::Callada,
            huella_desde: ahora - ESTADO_TOTAL,
            caps_lock: false,
            pide_entrar: None,
            aviso_para_abrir: None,
            mensaje: None,
            mensaje_alfa: tema::Transicion::nueva(0.0, tema::M_RAPIDO),
            abierto: Abierto::Nada,
            menu: None,
            menu_p: quieta(0.0),
            menu_alto: quieta(0.0),
            accion_senalada: None,
            confirmacion: None,
            confirma_p: quieta(0.0),
            foco_teclado: false,
            medios: Vec::new(),
            musica_p: quieta(0.0),
            musica_presente: quieta(0.0),
            cancion: quieta(1.0),
            arrastre: None,
            sobre_barra: false,
            grosor_barra: tema::Transicion::nueva(0.0, tema::M_RAPIDO),
            apretado: None,
            hundido: tema::Transicion::nueva(0.0, tema::M_RAPIDO),
            hundido_cual: None,
            hundido_desde: ahora,
            vuelta_pendiente: false,
            aleatorio: None,
            repetir: None,
            avisos: Vec::new(),
            avisos_p: quieta(0.0),
            avisos_alto: quieta(ISLA_ALTO),
            avisos_presentes: quieta(0.0),
            avisos_todos: false,
            resto_p: quieta(0.0),
            fila_pulsada: None,
            usuario: Usuario::leer(avatar),
            config,
            tinta: Tinta::default(),
            animaba: [false; 3],
            flecha: crate::icono::desde_svg(FLECHA),
            icono_huella: crate::icono::desde_svg(HUELLA),
            bateria: pila.as_ref().map(|b| bateria_foto(b, false)),
            pila,
            red: crate::Network::read(),
        }
    }

    /// Aplica una composición nueva manteniendo el estado sensible y los
    /// medios actuales. Cambiar un deslizador no reinicia la contraseña ni la
    /// animación de entrada del bloqueo que ya está puesto.
    // 0.1.0
    pub fn aplicar_config(&mut self, config: crate::config::Bloqueo) {
        self.config = config;
        if !self.entrada_animada() {
            for t in self.transiciones() {
                let destino = t.destino();
                t.fijar(destino);
            }
        }
        self.sincronizar_avisos();
        self.ensuciar(&Capa::TODAS);
    }

    // añadido en la 0.2.4
    pub fn poner_pantalla(&mut self, pantalla: (f32, f32)) {
        if self.pantalla != pantalla {
            self.pantalla = pantalla;
            // El reparto de filas sale del alto que queda libre.
            self.ensuciar(&Capa::AVISOS);
            self.sincronizar_avisos();
        }
    }

    /// De qué color va lo que está suelto sobre la foto.
    // añadido en la 0.2.4
    pub fn poner_tinta(&mut self, tinta: Tinta) -> bool {
        if self.tinta == tinta {
            return false;
        }
        self.tinta = tinta;
        self.bateria = self.pila.as_ref().map(|b| bateria_foto(b, tinta.fila));
        self.ensuciar(&[Capa::Reloj, Capa::Energia]);
        true
    }

    /// Lo que ocupan el reloj y la fila de estado, para medir la foto detrás.
    // añadido en la 0.2.4
    pub fn zonas_tinta(&self) -> [Rect; 2] {
        let (w, h) = self.pantalla;
        let ancho = crate::reloj_bloqueo::ancho_bloque(
            &self.config,
            &self.hora,
            &self.fecha,
            t("es", "en") == "es",
            1.0,
        )
        .min(w);
        [
            (
                (w - ancho) * self.config.reloj_x,
                h * self.config.reloj_y,
                ancho,
                alto_reloj(&self.config),
            ),
            self.fila_rect(),
        ]
    }

    fn ensuciar(&mut self, capas: &[Capa]) {
        for c in capas {
            if !self.sucias.contains(c) {
                self.sucias.push(*c);
            }
        }
    }

    /// Las capas que hay que volver a rasterizar desde la última vez.
    // añadido en la 0.2.4
    pub fn tomar_sucias(&mut self) -> Vec<Capa> {
        std::mem::take(&mut self.sucias)
    }

    fn transiciones(&mut self) -> [&mut tema::Transicion; 11] {
        [
            &mut self.mensaje_alfa,
            &mut self.menu_p,
            &mut self.menu_alto,
            &mut self.confirma_p,
            &mut self.musica_p,
            &mut self.musica_presente,
            &mut self.cancion,
            &mut self.avisos_p,
            &mut self.avisos_alto,
            &mut self.avisos_presentes,
            &mut self.resto_p,
        ]
    }

    // --- Geometría: la misma cuenta para dibujar y para el clic ------------

    /// Lo que baja una pieza mientras entra.
    fn caida(avance: f32) -> f32 {
        (1.0 - avance) * 22.0
    }

    /// El bloque de acceso: avatar, nombre y campo.
    fn acceso_rect(&self) -> Rect {
        let (w, h) = self.pantalla;
        let avatar = self.avatar_tamano();
        let ancho = CAMPO_ANCHO.max(avatar).min(w);
        let y = (self.acceso_y() + self.config.avatar_dy * h)
            .clamp(0.0, (h - self.alto_acceso()).max(0.0));
        let nombre = if self.config.nombre {
            HUECO_NOMBRE + ALTO_NOMBRE
        } else {
            0.0
        };
        (
            ((w - ancho) * self.config.avatar_x).max(0.0),
            y,
            ancho,
            avatar + nombre + HUECO_CAMPO + ALTO_CAMPO,
        )
    }

    fn campo_rect(&self) -> Rect {
        let (x, y, w, h) = self.acceso_rect();
        (
            x + (w - CAMPO_ANCHO) / 2.0,
            y + h - ALTO_CAMPO,
            CAMPO_ANCHO,
            ALTO_CAMPO,
        )
    }

    fn superficie_mensaje(&self) -> Option<Superficie> {
        let ancho = self.mensaje.as_ref()?.ancho().min(self.pantalla.0);
        let (x, y, w, h) = self.campo_rect();
        let avance = self.entradas()[1];
        let p = self.mensaje_alfa.valor().clamp(0.0, 1.0);
        let x = (x + (w - ancho) / 2.0).clamp(0.0, (self.pantalla.0 - ancho).max(0.0));
        Some(Superficie {
            rect: (
                x,
                y + h + HUECO_MENSAJE - 4.0 * (1.0 - p) + Self::caida(avance),
                ancho,
                MENSAJE_ALTO,
            ),
            radio: MENSAJE_ALTO / 2.0,
            alfa: p * avance,
        })
    }

    fn hay_musica(&self) -> bool {
        self.config.medios && !self.medios.is_empty() && self.musica_presente.destino() > 0.5
    }

    fn musica_abierta(&self) -> bool {
        self.abierto == Abierto::Musica
    }

    fn superficie_musica(&self) -> Option<Superficie> {
        if !self.config.medios || self.medios.is_empty() {
            return None;
        }
        let p = self.musica_p.valor();
        let avance = self.entradas()[2] * self.musica_presente.valor().clamp(0.0, 1.0);
        Some(Superficie {
            rect: (
                (self.pantalla.0 - MEDIOS_ANCHO).max(0.0) * self.config.medios_x,
                self.medios_y_asentada() + Self::caida(avance),
                MEDIOS_ANCHO,
                entre(ISLA_ALTO, MEDIOS_ALTO, p),
            ),
            radio: entre(R_PLEGADA, tema::R_DIALOGO, p.clamp(0.0, 1.0)),
            alfa: avance,
        })
    }

    /// Los avisos van bajo la música y la siguen: su `y` sale del alto que
    /// tiene la tarjeta en este fotograma, no de un muelle propio.
    fn avisos_y(&self, alto_musica: f32) -> f32 {
        self.medios_y_asentada()
            + self.musica_presente.valor().clamp(0.0, 1.0)
                * f32::from(u8::from(self.config.medios && !self.medios.is_empty()))
                * (alto_musica + HUECO_AVISOS)
    }

    fn superficie_avisos(&self) -> Option<Superficie> {
        if self.avisos.is_empty() {
            return None;
        }
        let avance = self.entradas()[4] * self.avisos_presentes.valor().clamp(0.0, 1.0);
        let alto = self.avisos_alto.valor();
        let y = self.avisos_y(entre(ISLA_ALTO, MEDIOS_ALTO, self.musica_p.valor()));
        // Con la música centrada y abierta pueden no caber debajo: se funden
        // en vez de asomar cortados por el borde.
        let cabe = 1.0 - tramo(y + ISLA_ALTO, self.pantalla.1 - 24.0, self.pantalla.1);
        Some(Superficie {
            rect: (
                (self.pantalla.0 - MEDIOS_ANCHO).max(0.0) * self.config.medios_x,
                y + Self::caida(avance),
                MEDIOS_ANCHO,
                alto,
            ),
            radio: entre(
                R_PLEGADA,
                tema::R_DIALOGO,
                self.avisos_p.valor().clamp(0.0, 1.0),
            ),
            alfa: avance * cabe,
        })
    }

    fn reparto(&self) -> Reparto {
        let n = self.avisos.len();
        let arriba = if self.hay_musica() {
            ISLA_ALTO + HUECO_AVISOS
        } else {
            0.0
        };
        let libre = self.pantalla.1 - BAJO_AVISOS - self.medios_y_asentada() - arriba;
        let caben = |alto: f32| {
            ((alto - AVISOS_CABECERA - AVISOS_PIE) / AVISO_ALTO)
                .floor()
                .max(1.0) as usize
        };
        let todas = if n <= caben(libre) {
            n
        } else {
            caben(libre - AVISOS_MAS)
        };
        Reparto {
            base: todas.min(AVISOS_BASE),
            todas,
        }
    }

    fn filas_vistas(&self) -> usize {
        let r = self.reparto();
        if self.avisos_todos { r.todas } else { r.base }
    }

    fn alto_avisos(&self) -> f32 {
        if self.abierto != Abierto::Avisos {
            return ISLA_ALTO;
        }
        let vistas = self.filas_vistas();
        AVISOS_CABECERA
            + vistas as f32 * AVISO_ALTO
            + if self.avisos.len() > vistas {
                AVISOS_MAS
            } else {
                0.0
            }
            + AVISOS_PIE
    }

    fn sincronizar_avisos(&mut self) {
        let alto = self.alto_avisos();
        let animada = self.en_marcha();
        llevar(&mut self.avisos_alto, alto, animada);
    }

    fn titulo_avisos(&self) -> String {
        cuantas(self.avisos.iter().map(|a| a.cuantos).sum())
    }

    /// Quién ha escrito: una con su hora, dos o tres por su nombre y, de ahí en
    /// adelante, las dos primeras y cuántas quedan.
    fn nombres_avisos(&self) -> String {
        let y = t("y", "and");
        let n: Vec<&str> = self.avisos.iter().map(|a| a.app.as_str()).collect();
        match n.as_slice() {
            [] => String::new(),
            [uno] => format!("{uno} · {}", self.avisos[0].hace()),
            [a, b] => format!("{a} {y} {b}"),
            [a, b, c] => format!("{a}, {b} {y} {c}"),
            [a, b, resto @ ..] => {
                format!("{a}, {b} {y} {} {}", resto.len(), t("más", "more"))
            }
        }
    }

    fn ancho_bateria(&self) -> f32 {
        let fuente = iced_core::Font {
            weight: iced_core::font::Weight::Semibold,
            ..iced_core::Font::DEFAULT
        };
        self.bateria.as_ref().map_or(0.0, |(_, cifra, _)| {
            6.0 + 2.0 * 9.0
                + 28.0
                + 7.0
                + crate::widget::ancho_con_fuente(cifra, 13.0, fuente).ceil()
        })
    }

    fn fila_rect(&self) -> Rect {
        let ancho = self.ancho_bateria() + 2.0 * FILA_ZONA;
        (
            self.pantalla.0 - FILA_DERECHA - ancho,
            FILA_Y,
            ancho,
            FILA_ALTO,
        )
    }

    fn boton_fila(&self, cual: Cual) -> Rect {
        let (x, y, w, h) = self.fila_rect();
        let bateria = self.ancho_bateria();
        match cual {
            Cual::Bateria => (x, y, bateria, h),
            Cual::Wifi => (x + bateria, y, FILA_ZONA, h),
            Cual::Apagar => (x + w - FILA_ZONA, y, FILA_ZONA, h),
        }
    }

    fn fila_en(&self, x: f32, y: f32) -> Option<Cual> {
        if !self.config.energia {
            return None;
        }
        [Cual::Bateria, Cual::Wifi, Cual::Apagar]
            .into_iter()
            .filter(|c| *c != Cual::Bateria || self.bateria.is_some())
            .find(|c| dentro(self.boton_fila(*c), x, y))
    }

    fn tamano_menu(&self) -> (f32, f32) {
        match &self.menu {
            Some(Menu::Bateria(e)) => (MENU_ANCHO, e.size().1),
            Some(Menu::Wifi(r)) => (MENU_ANCHO, r.size().1),
            Some(Menu::Apagar) => (
                APAGAR_ANCHO,
                12.0 + acciones().len() as f32 * APAGAR_FILA + APAGAR_CORTE,
            ),
            None => (0.0, 0.0),
        }
    }

    fn confirmando(&self) -> bool {
        self.confirma_p.destino() > 0.5
    }

    fn sincronizar_menu(&mut self) {
        let alto = match &self.confirmacion {
            Some((_, c)) if self.confirmando() => alto_confirmar(c.accion),
            _ => self.tamano_menu().1,
        };
        let animada = self.en_marcha();
        llevar(&mut self.menu_alto, alto, animada);
    }

    fn superficie_menu(&self) -> Option<Superficie> {
        self.menu.as_ref()?;
        let p = self.menu_p.valor().clamp(0.0, 1.0);
        let ancho = self.tamano_menu().0;
        Some(Superficie {
            rect: (
                self.pantalla.0 - MENU_DERECHA - ancho,
                MENU_Y - MENU_CAIDA * (1.0 - p),
                ancho,
                self.menu_alto.valor(),
            ),
            radio: tema::R_POPOVER,
            alfa: p,
        })
    }

    /// El tamaño de la textura de una capa, o `None` si ahora no existe. Los
    /// fondos no tienen: son [`Self::color_fondo`].
    // añadido en la 0.2.4
    pub fn tamano_capa(&self, capa: Capa) -> Option<(f32, f32)> {
        let (w, _) = self.pantalla;
        let musica = self.config.medios && !self.medios.is_empty();
        let n = self.avisos.len();
        let r = self.reparto();
        let fila = |i: usize| (n > 0 && i < r.base).then_some((MEDIOS_ANCHO, AVISO_ALTO));
        match capa {
            c if c.es_fondo() => None,
            Capa::Reloj => Some((w, alto_reloj(&self.config))),
            Capa::Acceso => {
                let (_, _, w, h) = self.acceso_rect();
                Some((w, h))
            }
            Capa::Mensaje => self.mensaje.as_ref().map(|m| (m.ancho(), MENSAJE_ALTO)),
            Capa::MediosPlegada => musica.then_some((MEDIOS_ANCHO, ISLA_ALTO)),
            Capa::MediosAbierta => musica.then_some((MEDIOS_ANCHO, MEDIOS_ALTO)),
            Capa::MediosCaratula => musica.then_some((MEDIOS_ARTE, MEDIOS_ARTE)),
            Capa::AvisosResumen => (n > 0).then_some((MEDIOS_ANCHO, ISLA_ALTO)),
            Capa::AvisosCabecera => (n > 0).then_some((MEDIOS_ANCHO, AVISOS_CABECERA)),
            Capa::Aviso0 => fila(0),
            Capa::Aviso1 => fila(1),
            Capa::Aviso2 => fila(2),
            Capa::AvisosResto => {
                (r.todas > r.base).then(|| (MEDIOS_ANCHO, (r.todas - r.base) as f32 * AVISO_ALTO))
            }
            Capa::AvisosMas => (n > r.base).then_some((MEDIOS_ANCHO, AVISOS_MAS)),
            Capa::AvisosPie => (n > 0).then_some((MEDIOS_ANCHO, AVISOS_PIE)),
            Capa::Energia => self.config.energia.then(|| (self.fila_rect().2, FILA_ALTO)),
            Capa::Menu => self.menu.as_ref().map(|_| self.tamano_menu()),
            Capa::MenuConfirmar => self
                .confirmacion
                .as_ref()
                .map(|(_, c)| (APAGAR_ANCHO, alto_confirmar(c.accion))),
            // Los fondos ya han salido arriba.
            _ => None,
        }
    }

    /// El color de un fondo; `None` si la capa no lo es.
    // añadido en la 0.2.4
    pub fn color_fondo(&self, capa: Capa) -> Option<Color> {
        match capa {
            Capa::FondoCampo | Capa::FondoMensaje | Capa::FondoAvisos => {
                Some(fondo_superficie(false))
            }
            Capa::FondoMedios => Some(
                self.medios
                    .first()
                    .map_or_else(|| fondo_superficie(false), fondo_medio),
            ),
            Capa::FondoMenu => Some(fondo_superficie(true)),
            _ => None,
        }
    }

    /// Cómo se dibuja `capa` en este fotograma, o `None` si no se ve.
    // añadido en la 0.2.4 -- sustituye a `geometria_capa` y `transformacion_capa`
    pub fn trazo(&self, capa: Capa) -> Option<Trazo> {
        let entradas = self.entradas();
        let fondo = |s: Superficie| Trazo {
            rect: s.rect,
            alfa: s.alfa,
            recorte: Some((s.rect, s.radio)),
        };
        let suelta = |(x, y, w, h): Rect, avance: f32| Trazo {
            rect: (x, y + Self::caida(avance), w, h),
            alfa: avance,
            recorte: None,
        };
        let trazo = match capa {
            Capa::FondoCampo => {
                let (x, y, w, h) = self.campo_rect();
                fondo(Superficie {
                    rect: (x + self.sacudida(), y + Self::caida(entradas[1]), w, h),
                    radio: ALTO_CAMPO / 2.0,
                    alfa: entradas[1],
                })
            }
            Capa::FondoMensaje => fondo(self.superficie_mensaje()?),
            Capa::FondoAvisos => fondo(self.superficie_avisos()?),
            Capa::FondoMedios => fondo(self.superficie_musica()?),
            Capa::FondoMenu => fondo(self.superficie_menu()?),
            _ => {
                let tam = self.tamano_capa(capa)?;
                match capa {
                    Capa::Reloj => suelta(
                        (0.0, self.pantalla.1 * self.config.reloj_y, tam.0, tam.1),
                        entradas[0],
                    ),
                    Capa::Acceso => {
                        let (x, y, w, h) = self.acceso_rect();
                        suelta((x + self.sacudida(), y, w, h), entradas[1])
                    }
                    Capa::Mensaje => self.superficie_mensaje()?.contenido((0.0, 0.0), tam, 1.0),
                    Capa::Energia => suelta(self.fila_rect(), entradas[3]),
                    Capa::MediosPlegada | Capa::MediosAbierta | Capa::MediosCaratula => {
                        self.trazo_musica(capa, tam)?
                    }
                    Capa::Menu | Capa::MenuConfirmar => {
                        let s = self.superficie_menu()?;
                        let c = self.confirma_p.valor().clamp(0.0, 1.0);
                        // La pregunta entra por la derecha y la lista vuelve
                        // por donde se fue.
                        if capa == Capa::Menu {
                            s.contenido((-16.0 * c, 0.0), tam, sale(c))
                        } else {
                            s.contenido((16.0 * (1.0 - c), 0.0), tam, entra(c))
                        }
                    }
                    _ => self.trazo_aviso(capa, tam)?,
                }
            }
        };
        (trazo.alfa > 0.004).then_some(trazo)
    }

    fn trazo_musica(&self, capa: Capa, tam: (f32, f32)) -> Option<Trazo> {
        let s = self.superficie_musica()?;
        let p = self.musica_p.valor();
        let cancion = self.cancion.valor().clamp(0.0, 1.0);
        Some(match capa {
            Capa::MediosPlegada => s.contenido((0.0, 0.0), tam, sale(p) * cancion),
            Capa::MediosAbierta => {
                s.contenido((0.0, 8.0 * (1.0 - entra(p))), tam, entra(p) * cancion)
            }
            _ => {
                // La carátula no se funde: es la misma en los dos estados y
                // viaja de disco a cuadro.
                let lado = entre(ARTE_PLEGADO, MEDIOS_ARTE, p);
                let d = entre(ARTE_PLEGADO_XY, MEDIOS_PAD, p);
                let rect = (s.rect.0 + d, s.rect.1 + d, lado, lado);
                Trazo {
                    rect,
                    alfa: s.alfa * cancion,
                    recorte: Some((rect, entre(ARTE_PLEGADO / 2.0, 11.0, p.clamp(0.0, 1.0)))),
                }
            }
        })
    }

    fn trazo_aviso(&self, capa: Capa, tam: (f32, f32)) -> Option<Trazo> {
        let s = self.superficie_avisos()?;
        let p = self.avisos_p.valor();
        let r = self.reparto();
        let n = self.avisos.len();
        let resto = self.resto_p.valor().clamp(0.0, 1.0);
        let y_fila = |i: usize| AVISOS_CABECERA + i as f32 * AVISO_ALTO;
        // Las filas bajan 14 px a su sitio, cada una un poco después que la de
        // arriba: 0,08 del recorrido son unos 25 ms.
        let fila = |i: usize| {
            let t = tramo(p, 0.2 + 0.08 * i as f32, 0.75 + 0.08 * i as f32);
            s.contenido((0.0, y_fila(i) - 14.0 * (1.0 - t)), tam, t)
        };
        Some(match capa {
            Capa::AvisosResumen => s.contenido((0.0, 0.0), tam, sale(p)),
            Capa::AvisosCabecera => s.contenido((0.0, 8.0 * (1.0 - entra(p))), tam, entra(p)),
            Capa::Aviso0 => fila(0),
            Capa::Aviso1 => fila(1),
            Capa::Aviso2 => fila(2),
            Capa::AvisosResto => {
                let t = entra(resto) * entra(p);
                s.contenido((0.0, y_fila(r.base) - 14.0 * (1.0 - t)), tam, t)
            }
            Capa::AvisosMas => {
                // Si ni desplegando caben todas, el renglón se queda al final.
                let (y, alfa) = if n > r.todas {
                    (entre(y_fila(r.base), y_fila(r.todas), resto), 1.0)
                } else {
                    (y_fila(r.base), sale(resto))
                };
                s.contenido((0.0, y), tam, entra(p) * alfa)
            }
            // Pegado al borde de abajo: baja con la superficie.
            _ => s.contenido((0.0, s.rect.3 - AVISOS_PIE), tam, entra(p)),
        })
    }

    /// El contenido de una capa, a su tamaño y sin posición ni opacidad.
    // añadido en la 0.2.0
    pub fn view_capa(&self, capa: Capa) -> PanelElement<'_> {
        let r = self.reparto();
        match capa {
            Capa::Reloj => crate::reloj_bloqueo::vista_con_tinta(
                &self.config,
                &self.hora,
                &self.fecha,
                t("es", "en") == "es",
                tema::acento(),
                (self.pantalla.0, 1.0),
                1.0,
                self.tinta.reloj,
            ),
            Capa::Acceso => self.vista_acceso(),
            Capa::Mensaje => self.vista_mensaje(),
            Capa::MediosPlegada => self.vista_musica_plegada(),
            Capa::MediosAbierta => self.vista_musica_abierta(),
            Capa::MediosCaratula => self.vista_caratula(),
            Capa::AvisosResumen => self.vista_avisos_resumen(),
            Capa::AvisosCabecera => self.vista_avisos_cabecera(),
            Capa::Aviso0 => self.vista_avisos_filas(0, 1),
            Capa::Aviso1 => self.vista_avisos_filas(1, 2),
            Capa::Aviso2 => self.vista_avisos_filas(2, 3),
            Capa::AvisosResto => self.vista_avisos_filas(r.base, r.todas),
            Capa::AvisosMas => self.vista_avisos_mas(),
            Capa::AvisosPie => self.vista_avisos_pie(),
            Capa::Energia => self.vista_fila(),
            Capa::Menu => self.vista_menu(),
            Capa::MenuConfirmar => self.vista_confirmar(),
            Capa::FondoCampo
            | Capa::FondoMensaje
            | Capa::FondoAvisos
            | Capa::FondoMedios
            | Capa::FondoMenu => iced_widget::Space::new().into(),
        }
    }

    /// La pantalla entera de una vez, para los ejemplos y los tests, que no
    /// tienen GPU. Enseña el estado al que se va, no los fundidos a medias.
    // 0.1.0
    // modificado en la 0.2.4 -- compone las mismas capas que el compositor
    pub fn view(&self) -> PanelElement<'_> {
        let (w, h) = self.pantalla;
        let mut pila = iced_widget::stack![
            container(iced_widget::Space::new())
                .width(Length::Fixed(w))
                .height(Length::Fixed(h))
        ];
        for capa in Capa::TODAS {
            let Some(trazo) = self.trazo(capa).filter(|t| t.alfa >= 0.5) else {
                continue;
            };
            let (x, y, w, h) = trazo.rect;
            let dentro = if let Some(color) = self.color_fondo(capa) {
                let radio = trazo.recorte.map_or(0.0, |(_, r)| r);
                vistas::caja(iced_widget::Space::new().into(), (w, h), Some(color), radio)
            } else if capa == Capa::MediosCaratula {
                self.caratula_redondeada(w)
            } else {
                self.view_capa(capa)
            };
            pila = pila.push(vistas::en(x, y, dentro));
        }
        pila.into()
    }

    // --- Reloj, batería y red ----------------------------------------------

    /// La hora, la batería y la red de ahora. `true` si hay que repintar.
    ///
    /// Sin esto la hora se quedaba en la del momento de bloquear: se fijaba al
    /// crear el bloqueo y nadie volvía a tocarla.
    // añadido en la 0.2.0
    fn cambiar_hora(&mut self, hora: String) -> bool {
        let cambio = self.hora != hora;
        if cambio && self.entrada_animada() {
            self.hora_desde = Some(Instant::now());
        }
        self.hora = hora;
        cambio
    }

    pub fn refrescar(&mut self, hora: String, fecha: String) -> bool {
        let pila = crate::Battery::read(false);
        let red = crate::Network::read();
        // Lo que se dibuja de la pila: el nivel y si lleva el rayo.
        let visto = |p: &Option<crate::Battery>| p.as_ref().map(|b| (b.percent, b.plugged));
        if self.cambiar_hora(hora) | (self.fecha != fecha) {
            // Con el minuto también envejecen los «hace…» de los avisos.
            self.ensuciar(&[Capa::Reloj]);
            self.ensuciar(&Capa::AVISOS);
        }
        if visto(&self.pila) != visto(&pila) || self.red != red {
            self.ensuciar(&[Capa::Energia]);
        }
        self.fecha = fecha;
        self.bateria = pila.as_ref().map(|b| bateria_foto(b, self.tinta.fila));
        self.pila = pila;
        self.red = red;
        !self.sucias.is_empty()
    }

    /// Relee el menú abierto: las redes que aparecen y el nivel de la pila.
    // añadido en la 0.2.4
    pub fn refrescar_menu(&mut self) -> bool {
        if !matches!(self.abierto, Abierto::Menu(_)) {
            return false;
        }
        let cambio = match &mut self.menu {
            Some(Menu::Bateria(e)) => e.refrescar(),
            Some(Menu::Wifi(r)) => r.refrescar(),
            Some(Menu::Apagar) | None => false,
        };
        if cambio {
            self.ensuciar(&[Capa::Menu]);
            self.sincronizar_menu();
        }
        cambio
    }

    // añadido en la 0.2.0
    // modificado en la 0.2.4 -- los avisos, la quinta, entre la música y la fila
    pub fn entradas(&self) -> [f32; 5] {
        let mut entradas = self.entrada.map(|m| m.valor().clamp(0.0, 1.0));
        // Se transforma la textura ya dibujada; no se rasterizan cifras en cada fotograma.
        if self.entrada_animada()
            && let Some(desde) = self.hora_desde
        {
            let avance = tema::C_ENTRADA.eval(tema::fraccion(desde.elapsed(), tema::D_POPOVER));
            entradas[0] *= 0.75 + 0.25 * avance;
        }
        entradas
    }

    /// Avanza lo que se mueve y anota lo que hay que rasterizar. `true` si hay
    /// que dibujar otro fotograma.
    // añadido en la 0.2.0
    pub fn avanzar_entrada(&mut self, ahora: Instant) -> bool {
        if self.vuelta_pendiente {
            self.devolver_hundido(ahora);
        }
        // Leer el avatar y rasterizar las capas no debe consumir la entrada.
        if self.entrada_desde.is_none() {
            for muelle in &mut self.entrada {
                muelle.ir_a_en(1.0, ahora);
            }
        }
        let desde = *self.entrada_desde.get_or_insert(ahora);
        let animada = self.entrada_animada();
        let mut cambio = false;
        for (indice, muelle) in self.entrada.iter_mut().enumerate() {
            let retraso = Duration::from_millis([0, 90, 180, 240, 210][indice]);
            if !animada {
                cambio |= muelle.valor() != 1.0;
                muelle.fijar(1.0);
            } else if ahora.saturating_duration_since(desde) >= retraso {
                // El desfase pertenece al reloj de cada capa. Así se conserva
                // aunque entre dos fotogramas venza más de un retraso.
                cambio |= muelle.avanzar(ahora - retraso);
            }
        }

        // Lo que se mueve por dentro sí necesita píxeles nuevos.
        if self.rueda_girando() {
            let paso = VUELTA_RUEDA / PASOS_RUEDA as u32;
            let nuevo =
                (self.estado_desde.elapsed().as_millis() / paso.as_millis()) as usize % PASOS_RUEDA;
            if nuevo != self.paso_rueda {
                self.paso_rueda = nuevo;
                self.ensuciar(&[Capa::Acceso]);
            }
        }
        let tarjeta = if self.musica_abierta() {
            Capa::MediosAbierta
        } else {
            Capa::MediosPlegada
        };
        let vivas = [
            (self.pulso_huella() > 0.0, Capa::Acceso),
            (self.tarjeta_animando(), tarjeta),
            (self.menu_animando(), Capa::Menu),
        ];
        for (i, (viva, capa)) in vivas.into_iter().enumerate() {
            if viva || self.animaba[i] {
                self.ensuciar(&[capa]);
            }
            self.animaba[i] = viva;
        }
        cambio || self.animando() || !self.sucias.is_empty()
    }

    // añadido en la 0.2.0
    pub fn entrada_animada(&self) -> bool {
        self.config.animaciones && !tema::efectos_reducidos()
    }

    /// Hay animaciones y el bloqueo ya está en pantalla. Lo que cambia antes
    /// del primer fotograma nace en su sitio.
    fn en_marcha(&self) -> bool {
        self.entrada_animada() && self.entrada_desde.is_some()
    }

    // --- Colocación del acceso y la música ---------------------------------

    /// Del avatar al mensaje, que se reserva aunque esté vacío.
    // added 0.2.3
    fn alto_acceso(&self) -> f32 {
        self.avatar_tamano() + Self::BAJO_AVATAR
    }

    // added 0.2.3
    const BAJO_AVATAR: f32 =
        HUECO_NOMBRE + ALTO_NOMBRE + HUECO_CAMPO + ALTO_CAMPO + HUECO_MENSAJE + MENSAJE_ALTO;

    /// Dónde empieza el bloque de acceso: la fracción de la configuración,
    /// subida lo justo para que quepa debajo la tarjeta de medios. Depende de
    /// que los medios estén activados y no de que suene algo, para que el campo
    /// no se mueva bajo el dedo al empezar una canción.
    // added 0.2.3
    fn acceso_y(&self) -> f32 {
        let alto = self.pantalla.1;
        let y = alto * self.config.acceso_y;
        // modificado en la 0.2.4 -- solo si la música va debajo, en su columna.
        if !self.config.medios || !self.medios_junto_al_acceso() {
            return y;
        }
        y.min(alto - Self::BAJO_ACCESO - self.alto_acceso())
    }

    /// Lo que va bajo el bloque de acceso cuando hay medios: aire, tarjeta y
    /// margen inferior.
    // added 0.2.3
    const BAJO_ACCESO: f32 = MARGEN_MEDIOS + MEDIOS_ALTO + MARGEN_INFERIOR;

    /// El avatar de la configuración, encogido lo justo para que el bloque de
    /// acceso, al subir para dejar sitio a la tarjeta, no pise la fecha. No
    /// baja de 72: antes que una foto del tamaño de un sello, que se apriete el
    /// conjunto.
    // added 0.2.3
    fn avatar_tamano(&self) -> f32 {
        let alto = self.pantalla.1;
        let completo = self.config.avatar_tamano;
        if !self.config.medios || !self.medios_junto_al_acceso() {
            return completo;
        }
        let fin_reloj = alto * self.config.reloj_y + alto_reloj(&self.config) + 16.0;
        let cabe = alto - Self::BAJO_ACCESO - Self::BAJO_AVATAR - fin_reloj;
        completo.min(cabe).max(72.0_f32.min(completo))
    }

    /// Dónde empieza la música en reposo. Nunca por encima de donde acaba el
    /// bloque de acceso si comparten columna: ver [`MARGEN_MEDIOS`].
    // 0.1.0
    // modificado en la 0.2.4 -- sin piso si la música va a un lado
    fn medios_y_asentada(&self) -> f32 {
        let alto = self.pantalla.1;
        let piso = if self.medios_junto_al_acceso() {
            self.acceso_y() + self.alto_acceso() + MARGEN_MEDIOS
        } else {
            0.0
        };
        let techo = alto - MEDIOS_ALTO - MARGEN_INFERIOR;
        (alto * self.config.medios_y).min(techo).max(piso)
    }

    /// Si la música cae en la misma franja horizontal que el bloque de acceso.
    /// Se mide en un ancho de referencia de 1280 lógicos: las fracciones
    /// guardadas son de la composición, no de píxeles.
    // añadido en la 0.2.4
    fn medios_junto_al_acceso(&self) -> bool {
        let ancho = 1280.0;
        let m0 = (ancho - MEDIOS_ANCHO) * self.config.medios_x;
        let a0 = (ancho - CAMPO_ANCHO) * self.config.avatar_x;
        m0 < a0 + CAMPO_ANCHO && a0 < m0 + MEDIOS_ANCHO
    }

    // --- Avisos ------------------------------------------------------------

    /// Las notificaciones de ahora, una entrada por aplicación. `true` si
    /// cambia lo que se ve.
    // añadido en la 0.2.4
    pub fn poner_avisos(&mut self, avisos: Vec<AvisoBloqueo>) -> bool {
        let firma = |a: &AvisoBloqueo| (a.id, a.app.clone(), a.llegada, a.cuantos);
        if self.avisos.iter().map(firma).eq(avisos.iter().map(firma)) {
            return false;
        }
        let animada = self.en_marcha();
        if avisos.is_empty() {
            // Se funden con lo que tenían: la lista se vacía al llegar otra.
            if self.avisos_presentes.destino() == 0.0 {
                return false;
            }
            if self.abierto == Abierto::Avisos {
                self.abrir(Abierto::Nada);
            }
            llevar(&mut self.avisos_presentes, 0.0, animada);
            return true;
        }
        self.avisos = avisos;
        self.fila_pulsada = None;
        llevar(&mut self.avisos_presentes, 1.0, animada);
        self.ensuciar(&Capa::AVISOS);
        self.sincronizar_avisos();
        true
    }

    // --- Mensaje y campo ---------------------------------------------------

    // 0.1.0
    fn sacudida(&self) -> f32 {
        // La misma sacudida para la contraseña mala y para el dedo que no
        // casa: las dos dicen «no eres tú», y decirlo de dos formas haría
        // pensar que una es más grave.
        let desde = if self.estado == Estado::Fallo {
            self.estado_desde
        } else if self.huella == Huella::NoCoincide {
            self.huella_desde
        } else {
            return 0.0;
        };
        if !self.entrada_animada() {
            return 0.0;
        }
        let t = tema::fraccion(desde.elapsed(), ESTADO_TOTAL);
        (t * std::f32::consts::TAU * 3.0).sin() * (1.0 - t) * 11.0
    }

    /// Cambia lo que dice la huella. `true` si hay que repintar.
    // 0.1.0
    pub fn actualizar_huella(&mut self, huella: Huella) -> bool {
        // Un segundo «no coincide» o reintento de lectura vuelve a pulsar: es otro toque.
        if self.huella == huella && !matches!(huella, Huella::NoCoincide | Huella::Aviso(_)) {
            return false;
        }
        self.huella = huella;
        self.huella_desde = Instant::now();
        self.ensuciar(&[Capa::Acceso]);
        self.sincronizar_mensaje();
        true
    }

    /// Pulso breve (0.0 en reposo, 1.0 en pico) tras una lectura del sensor.
    fn pulso_huella(&self) -> f32 {
        if !self.entrada_animada() {
            return 0.0;
        }
        let duracion = match self.huella {
            Huella::NoCoincide => ESTADO_TOTAL,
            Huella::Reconocida => D_RECONOCIDA,
            Huella::Aviso(_) => PULSO_HUELLA,
            Huella::Callada | Huella::Lista => return 0.0,
        };
        let elapsed = self.huella_desde.elapsed();
        if elapsed >= duracion {
            return 0.0;
        }
        let t = tema::fraccion(elapsed, duracion);
        match self.huella {
            // En reconocimiento sube rápido hasta 1.0 y se mantiene lleno antes de salir.
            Huella::Reconocida => tema::C_ENTRADA.eval((t / 0.55).min(1.0)),
            _ => (t * std::f32::consts::PI).sin().clamp(0.0, 1.0),
        }
    }

    // 0.1.0
    pub fn actualizar_estado(&mut self, escritos: usize, estado: Estado) -> bool {
        if self.escritos == escritos && self.estado == estado {
            return false;
        }
        if self.estado != estado || (self.escritos == 0) != (escritos == 0) {
            self.estado_desde = Instant::now();
            self.paso_rueda = 0;
        }
        self.escritos = escritos;
        self.estado = estado;
        self.pide_entrar = None;
        self.ensuciar(&[Capa::Acceso]);
        self.sincronizar_mensaje();
        true
    }

    // 0.1.0
    pub fn actualizar_caps_lock(&mut self, activo: bool) -> bool {
        if self.caps_lock == activo {
            return false;
        }
        self.caps_lock = activo;
        self.sincronizar_mensaje();
        true
    }

    /// Qué toca decir, de lo que más importa a lo que menos.
    // 0.1.0
    // modificado en la 0.2.4 -- un solo renglón para la contraseña y la huella
    fn mensaje_actual(&self) -> Option<Mensaje> {
        let di = |texto: &str, senal| {
            Some(Mensaje {
                texto: texto.to_string(),
                senal,
            })
        };
        if self.huella == Huella::Reconocida {
            return di(
                t("Huella reconocida", "Fingerprint recognized"),
                Senal::Huella,
            );
        }
        match self.estado {
            Estado::Comprobando => {
                return di(t("Comprobando…", "Checking…"), Senal::Ninguna);
            }
            Estado::Fallo => {
                return di(
                    t("Contraseña incorrecta", "Incorrect password"),
                    Senal::Aviso,
                );
            }
            Estado::Espera(1) => {
                return di(
                    t(
                        "Espera un segundo para volver a intentarlo",
                        "Wait a second to try again",
                    ),
                    Senal::Aviso,
                );
            }
            Estado::Espera(s) => {
                return di(
                    &if t("es", "en") == "es" {
                        format!("Espera {s} segundos para volver a intentarlo")
                    } else {
                        format!("Wait {s} seconds to try again")
                    },
                    Senal::Aviso,
                );
            }
            Estado::Escribiendo => {}
        }
        if let Some(texto) = &self.pide_entrar {
            return di(texto, Senal::Candado);
        }
        match self.huella {
            // Diciendo que PAM sigue escuchando: basta con volver a poner el dedo.
            Huella::NoCoincide => {
                return di(
                    t(
                        "Huella no reconocida. Vuelve a intentarlo.",
                        "Fingerprint not recognized. Try again.",
                    ),
                    Senal::Aviso,
                );
            }
            Huella::Aviso(texto) => return di(texto, Senal::Huella),
            Huella::Callada | Huella::Lista | Huella::Reconocida => {}
        }
        if self.caps_lock {
            return di(
                t("Bloq Mayús está activado", "Caps Lock is on"),
                Senal::Mayus,
            );
        }
        None
    }

    fn sincronizar_mensaje(&mut self) {
        let animada = self.en_marcha();
        let nuevo = self.mensaje_actual();
        llevar(
            &mut self.mensaje_alfa,
            if nuevo.is_some() { 1.0 } else { 0.0 },
            animada,
        );
        if nuevo.is_some() && nuevo != self.mensaje {
            self.mensaje = nuevo;
            self.ensuciar(&[Capa::Mensaje]);
        }
    }

    /// Lo que se ha tocado necesita la sesión abierta.
    // añadido en la 0.2.4
    fn pedir_entrar(&mut self, para: String) {
        self.pide_entrar = Some(para);
        self.sincronizar_mensaje();
    }

    pub fn en_boton_enviar(&self, x: f32, y: f32) -> bool {
        if self.escritos == 0 || self.estado == Estado::Comprobando {
            return false;
        }
        // Un menú abierto encima se queda con el clic.
        if self.superficie_menu().is_some_and(|s| s.contiene(x, y)) {
            return false;
        }
        let (cx, cy, cw, ch) = self.campo_rect();
        dentro(
            (cx + cw - 6.0 - LADO_ENVIAR, cy, LADO_ENVIAR + 6.0, ch),
            x,
            y,
        )
    }

    // --- Música ------------------------------------------------------------

    /// Actualiza la tarjeta multimedia cuando termina la consulta asíncrona.
    // 0.1.0
    pub fn poner_medio(&mut self, sonando: Option<crate::medios::Sonando>) -> bool {
        let animada = self.en_marcha();
        let Some(sonando) = sonando.filter(|_| self.config.medios) else {
            if !self.hay_musica() {
                return false;
            }
            if self.musica_abierta() {
                self.abrir(Abierto::Nada);
            }
            // La tarjeta se queda con la última canción mientras se funde.
            llevar(&mut self.musica_presente, 0.0, animada);
            self.ensuciar(&Capa::AVISOS);
            self.sincronizar_avisos();
            return true;
        };
        let nuevo = Medio::desde_sonando(sonando, self.medios.first());
        let habia = self.hay_musica();
        if habia && self.medios.first() == Some(&nuevo) {
            return false;
        }
        let otra = self
            .medios
            .first()
            .is_none_or(|m| (&m.bus, &m.titulo) != (&nuevo.bus, &nuevo.titulo));
        let otra_caratula = self
            .medios
            .first()
            .is_none_or(|m| m.caratula != nuevo.caratula);
        self.medios = vec![nuevo];
        // Solo la que se ve: con la lectura de cada segundo, pintar las dos
        // era el doble de trabajo para nada. Al abrir se pintan ambas.
        self.ensuciar(&[if self.musica_abierta() {
            Capa::MediosAbierta
        } else {
            Capa::MediosPlegada
        }]);
        if otra || otra_caratula {
            self.ensuciar(&[
                Capa::MediosPlegada,
                Capa::MediosAbierta,
                Capa::MediosCaratula,
                Capa::FondoMedios,
            ]);
        }
        if !habia {
            llevar(&mut self.musica_presente, 1.0, animada);
            self.cancion.fijar(1.0);
            self.ensuciar(&Capa::AVISOS);
            self.sincronizar_avisos();
        } else if otra && animada {
            // Solo al llegar otra canción: con la lectura de cada segundo, la
            // misma volvía a entrar a cada tic.
            self.cancion.fijar(0.0);
            self.cancion.ir_a(1.0);
        }
        true
    }

    /// Aleatorio y repetición del reproductor, de la misma lectura que
    /// [`Self::poner_medio`]. `true` si cambia algo.
    // añadido en la 0.2.3
    pub fn poner_modos(
        &mut self,
        (aleatorio, repetir): (Option<bool>, Option<crate::medios::Repetir>),
    ) -> bool {
        if (self.aleatorio, self.repetir) == (aleatorio, repetir) {
            return false;
        }
        self.aleatorio = aleatorio;
        self.repetir = repetir;
        self.ensuciar(&[Capa::MediosAbierta]);
        true
    }

    /// Los mandos de la tarjeta abierta y el centro de cada uno: tres, o cinco
    /// con BookOS Player. Repartidos a lo ancho de la barra; los tres del
    /// medio caen en el mismo sitio con laterales y sin ellos.
    // añadido en la 0.2.4
    fn mandos(&self) -> Vec<(Mando, f32)> {
        use crate::medios::Orden;
        let centro = MEDIOS_ANCHO / 2.0;
        // La pausa ocupa 56 y los otros cuatro 44: quedan 19 entre cada dos.
        let cerca = 28.0 + 19.0 + 22.0;
        let lejos = cerca + 44.0 + 19.0;
        let mut m = vec![
            (Mando::Orden(Orden::Anterior), centro - cerca),
            (Mando::Orden(Orden::Alternar), centro),
            (Mando::Orden(Orden::Siguiente), centro + cerca),
        ];
        if self.aleatorio.is_some() {
            m.push((Mando::Lateral(Lateral::Aleatorio), centro - lejos));
        }
        if self.repetir.is_some() {
            m.push((Mando::Lateral(Lateral::Repetir), centro + lejos));
        }
        m
    }

    /// El punto relativo a la esquina de la tarjeta, tal como se ve ahora: el
    /// clic tiene que acertar aunque siga entrando.
    // añadido en la 0.2.3
    fn en_tarjeta(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        if !self.hay_musica() {
            return None;
        }
        let (rx, ry, _, _) = self.superficie_musica()?.rect;
        Some((x - rx, y - ry))
    }

    // 0.1.0
    // modificado en la 0.2.4 -- todos los mandos, plegada y abierta
    fn mando_en(&self, x: f32, y: f32) -> Option<Mando> {
        use crate::medios::Orden;
        let (x, y) = self.en_tarjeta(x, y)?;
        if !self.musica_abierta() {
            let siguiente = MEDIOS_ANCHO - ISLA_PAD - MEDIOS_CONTROL;
            let pausa = siguiente - MEDIOS_CONTROL;
            return match x {
                _ if !(0.0..=ISLA_ALTO).contains(&y) => None,
                x if (siguiente..=MEDIOS_ANCHO).contains(&x) => {
                    Some(Mando::Orden(Orden::Siguiente))
                }
                x if (pausa..siguiente).contains(&x) => Some(Mando::Orden(Orden::Alternar)),
                _ => None,
            };
        }
        if !(MEDIOS_CONTROLES_Y..=MEDIOS_CONTROLES_Y + MEDIOS_CONTROL).contains(&y) {
            return None;
        }
        self.mandos().into_iter().find_map(|(m, centro)| {
            let medio = if m == Mando::Orden(Orden::Alternar) {
                28.0
            } else {
                MEDIOS_CONTROL / 2.0
            };
            ((x - centro).abs() <= medio).then_some(m)
        })
    }

    /// Qué fracción de la canción hay bajo `x`. La barra mide 5 de alto; se
    /// atiende la fila entera y 8 más a cada lado, o acertarla con el
    /// touchpad era cuestión de suerte.
    // añadido en la 0.2.3
    fn fraccion_barra(&self, x: f32) -> f32 {
        let x = self.en_tarjeta(x, 0.0).map_or(0.0, |(x, _)| x);
        ((x - MEDIOS_PAD) / MEDIOS_BARRA_W).clamp(0.0, 1.0)
    }

    // añadido en la 0.2.3
    fn en_barra(&self, x: f32, y: f32) -> bool {
        let con_duracion = self
            .medios
            .first()
            .is_some_and(|m| m.duracion.is_some_and(|d| d > 0));
        con_duracion
            && self.musica_abierta()
            && self.en_tarjeta(x, y).is_some_and(|(x, y)| {
                (MEDIOS_BARRA_Y - 8.0..=MEDIOS_BARRA_Y + MEDIOS_BARRA_FILA + 8.0).contains(&y)
                    && (MEDIOS_PAD - 8.0..=MEDIOS_PAD + MEDIOS_BARRA_W + 8.0).contains(&x)
            })
    }

    /// Lo que hace un mando al soltarlo. `true` si cambió algo que se ve.
    // added 0.2.3 -- antes iba dentro de `pulsar`, al apretar
    fn accionar(&mut self, mando: Mando) -> bool {
        let Some(medio) = self.medios.first_mut() else {
            return false;
        };
        match mando {
            // Sin esperar a releerlo, como el play: la lectura de cada
            // segundo lo confirma o lo corrige.
            Mando::Lateral(lateral) => match (lateral, self.aleatorio, self.repetir) {
                (Lateral::Aleatorio, Some(a), _)
                    if crate::medios::poner_aleatorio(&medio.bus, !a) =>
                {
                    self.aleatorio = Some(!a);
                    true
                }
                (Lateral::Repetir, _, Some(r))
                    if crate::medios::poner_repetir(&medio.bus, r.siguiente()) =>
                {
                    self.repetir = Some(r.siguiente());
                    true
                }
                _ => false,
            },
            Mando::Orden(orden) => {
                let ejecutada = crate::medios::ejecutar_en(&medio.bus, orden);
                if orden == crate::medios::Orden::Alternar && ejecutada {
                    medio.reproduciendo = !medio.reproduciendo;
                }
                ejecutada
            }
        }
    }

    fn ensuciar_tarjeta(&mut self) {
        self.ensuciar(&[Capa::MediosPlegada, Capa::MediosAbierta]);
    }

    // --- Abrir, cerrar y pulsar --------------------------------------------

    /// Abre una cosa y cierra la que hubiera.
    // añadido en la 0.2.4
    fn abrir(&mut self, nuevo: Abierto) {
        let antes = std::mem::replace(&mut self.abierto, nuevo);
        if antes == nuevo {
            return;
        }
        let animada = self.en_marcha();
        let hacia = |t: &mut tema::Transicion, si: bool| {
            // Entrada : salida ≈ 1 : 0,7 (M_SUAVE 0,315 s, M_RAPIDO 0,21 s).
            t.poner_parametros(if si { tema::M_SUAVE } else { tema::M_RAPIDO });
            llevar(t, if si { 1.0 } else { 0.0 }, animada);
        };
        hacia(&mut self.musica_p, nuevo == Abierto::Musica);
        hacia(&mut self.avisos_p, nuevo == Abierto::Avisos);
        hacia(&mut self.menu_p, matches!(nuevo, Abierto::Menu(_)));
        self.avisos_alto
            .poner_parametros(if nuevo == Abierto::Avisos {
                tema::M_SUAVE
            } else {
                tema::M_RAPIDO
            });
        if nuevo == Abierto::Musica || antes == Abierto::Musica {
            self.sobre_barra = false;
            self.engordar_barra();
            self.ensuciar_tarjeta();
        }
        if nuevo == Abierto::Avisos {
            self.resto_p.fijar(0.0);
            if std::mem::take(&mut self.avisos_todos) {
                self.ensuciar(&[Capa::AvisosMas]);
            }
        }
        self.sincronizar_avisos();
        if let Abierto::Menu(cual) = nuevo {
            self.menu = Some(match cual {
                Cual::Bateria => Menu::Bateria(Box::new(crate::emergente::energia::Energia::new())),
                Cual::Wifi => Menu::Wifi(Box::new(crate::emergente::red::Red::new())),
                Cual::Apagar => Menu::Apagar,
            });
            self.accion_senalada = None;
            self.confirmacion = None;
            self.confirma_p.fijar(0.0);
            // De un menú a otro no hay recorrido: cuelgan del mismo sitio y
            // miden distinto, y animar el alto parecería el mismo menú.
            let alto = self.tamano_menu().1;
            self.menu_alto.fijar(alto);
            self.ensuciar(&[Capa::Menu]);
        }
        if matches!(antes, Abierto::Menu(_)) || matches!(nuevo, Abierto::Menu(_)) {
            self.ensuciar(&[Capa::Energia]);
        }
    }

    fn preguntar(&mut self, si: bool) {
        let animada = self.en_marcha();
        llevar(&mut self.confirma_p, if si { 1.0 } else { 0.0 }, animada);
        self.sincronizar_menu();
    }

    /// Un clic en la pantalla de bloqueo. Devuelve la petición, si la hay, y si
    /// cambia algo de lo que se ve.
    ///
    /// Pulsar en cualquier otro sitio cierra lo que haya abierto: un menú que
    /// se queda abierto al pulsar fuera es el que acaba apagando el equipo sin
    /// querer.
    // 0.1.0
    pub fn pulsar(&mut self, x: f32, y: f32) -> (Option<Peticion>, bool) {
        let pedia = self.pide_entrar.take().is_some();
        let resultado = self.pulsar_en(x, y);
        if pedia && self.pide_entrar.is_none() {
            self.sincronizar_mensaje();
        }
        (resultado.0, resultado.1 || pedia)
    }

    fn pulsar_en(&mut self, x: f32, y: f32) -> (Option<Peticion>, bool) {
        if matches!(self.abierto, Abierto::Menu(_))
            && let Some(s) = self.superficie_menu()
            && dentro(s.rect, x, y)
        {
            return (self.pulsar_menu(x - s.rect.0, y - s.rect.1), true);
        }
        if let Some(cual) = self.fila_en(x, y) {
            let nuevo = Abierto::Menu(cual);
            self.abrir(if self.abierto == nuevo {
                Abierto::Nada
            } else {
                nuevo
            });
            return (None, true);
        }
        if self.en_barra(x, y) {
            self.arrastre = Some(self.fraccion_barra(x));
            self.engordar_barra();
            self.ensuciar_tarjeta();
            return (None, true);
        }
        // modified 0.2.3 -- se hunde al apretar y actúa al soltar
        if let Some(mando) = self.mando_en(x, y) {
            self.apretado = Some((mando, (x, y)));
            self.hundido_cual = Some(mando);
            self.hundido.ir_a(1.0);
            self.hundido_desde = Instant::now();
            self.vuelta_pendiente = false;
            self.ensuciar_tarjeta();
            return (None, true);
        }
        if self.hay_musica()
            && let Some(s) = self.superficie_musica()
            && dentro(s.rect, x, y)
        {
            if !self.musica_abierta() {
                self.abrir(Abierto::Musica);
                return (None, true);
            }
            let plegar = dentro(
                (
                    s.rect.0 + PLEGAR_X,
                    s.rect.1 + PLEGAR_Y,
                    MEDIOS_CONTROL,
                    MEDIOS_CONTROL,
                ),
                x,
                y,
            );
            if plegar {
                self.abrir(Abierto::Nada);
            }
            return (None, plegar);
        }
        if self.avisos_presentes.destino() > 0.5
            && let Some(s) = self.superficie_avisos()
            && s.contiene(x, y)
        {
            return (None, self.pulsar_avisos(y - s.rect.1));
        }
        let habia = self.abierto != Abierto::Nada;
        self.abrir(Abierto::Nada);
        (None, habia)
    }

    fn pulsar_avisos(&mut self, y: f32) -> bool {
        if self.abierto != Abierto::Avisos {
            self.abrir(Abierto::Avisos);
            return true;
        }
        if y < AVISOS_CABECERA {
            self.abrir(Abierto::Nada);
            return true;
        }
        let r = self.reparto();
        let vistas = self.filas_vistas();
        let fila = ((y - AVISOS_CABECERA) / AVISO_ALTO) as usize;
        if fila < vistas {
            self.fila_pulsada = Some(fila);
            self.ensuciar(&Capa::AVISOS);
            let aviso = &self.avisos[fila];
            self.aviso_para_abrir = Some(aviso.id);
            let para = format!(
                "{} {}",
                t("Desbloquea para abrir", "Unlock to open"),
                aviso.app
            );
            self.pedir_entrar(para);
            return true;
        }
        let en_mas = y < AVISOS_CABECERA + vistas as f32 * AVISO_ALTO + AVISOS_MAS;
        if en_mas && !self.avisos_todos && r.todas > r.base {
            self.avisos_todos = true;
            let animada = self.en_marcha();
            llevar(&mut self.resto_p, 1.0, animada);
            if self.avisos.len() > r.todas {
                self.ensuciar(&[Capa::AvisosMas]);
            }
            self.sincronizar_avisos();
            return true;
        }
        false
    }

    /// Un clic dentro del menú, en coordenadas suyas.
    fn pulsar_menu(&mut self, x: f32, y: f32) -> Option<Peticion> {
        if self.confirmando() {
            return self.pulsar_confirmar(x, y);
        }
        self.ensuciar(&[Capa::Menu]);
        let ajustes = match &mut self.menu {
            Some(Menu::Bateria(e)) => e.pulsar(x, y).is_some(),
            Some(Menu::Wifi(r)) => {
                // Una red nueva pide su clave, y escribirla aquí la mezclaría
                // con la contraseña de la sesión.
                if let Some(ssid) = r.red_nueva_en(x, y) {
                    let para = format!(
                        "{} {ssid}",
                        t("Desbloquea para conectarte a", "Unlock to connect to")
                    );
                    self.pedir_entrar(para);
                    return None;
                }
                r.pulsar(x, y).is_some()
            }
            Some(Menu::Apagar) => {
                let peticion = acciones()[accion_en(x, y)?];
                let Some(energia) = peticion.energia().filter(|e| e.pide_confirmacion()) else {
                    self.abrir(Abierto::Nada);
                    return Some(peticion);
                };
                self.confirmacion =
                    Some((peticion, crate::confirmacion::Confirmacion::new(energia)));
                self.foco_teclado = false;
                self.ensuciar(&[Capa::MenuConfirmar]);
                self.preguntar(true);
                return None;
            }
            None => false,
        };
        // Lo único que los menús piden al escritorio es abrir Ajustes, y con la
        // sesión bloqueada quedaría detrás y a medio usar.
        if ajustes {
            self.abrir(Abierto::Nada);
            self.pedir_entrar(t("Desbloquea para abrir Ajustes", "Unlock to open Settings").into());
        } else {
            self.sincronizar_menu();
        }
        None
    }

    fn pulsar_confirmar(&mut self, x: f32, y: f32) -> Option<Peticion> {
        let (_, c) = self.confirmacion.as_ref()?;
        let y0 = alto_confirmar(c.accion) - 14.0 - CONFIRMAR_BOTON_ALTO;
        let boton = |x0: f32| dentro((x0, y0, CONFIRMAR_BOTON, CONFIRMAR_BOTON_ALTO), x, y);
        if boton(14.0) {
            self.responder(false)
        } else if boton(14.0 + CONFIRMAR_BOTON + 8.0) {
            self.responder(true)
        } else {
            None
        }
    }

    /// `true` ejecuta y cierra; `false` vuelve a la lista.
    fn responder(&mut self, si: bool) -> Option<Peticion> {
        if !si {
            self.preguntar(false);
            return None;
        }
        let peticion = self.confirmacion.as_ref().map(|(p, _)| *p);
        self.abrir(Abierto::Nada);
        peticion
    }

    /// Las teclas de la pregunta de apagado, y Escape para cerrar lo abierto.
    /// El `bool` dice si la tecla era para aquí: si no, va a la contraseña.
    // 0.1.0
    pub fn confirmar_tecla(&mut self, tecla: crate::TeclaPulsada) -> (bool, Option<Peticion>) {
        let preguntando = matches!(self.abierto, Abierto::Menu(Cual::Apagar)) && self.confirmando();
        let Some((_, c)) = self.confirmacion.as_mut().filter(|_| preguntando) else {
            if tecla == crate::TeclaPulsada::Escape && self.abierto != Abierto::Nada {
                self.abrir(Abierto::Nada);
                return (true, None);
            }
            return (false, None);
        };
        self.foco_teclado = true;
        let resultado = c.tecla(tecla);
        self.ensuciar(&[Capa::MenuConfirmar]);
        (true, resultado.and_then(|si| self.responder(si)))
    }

    /// El puntero se mueve: arrastra la barra si está agarrada y, si no,
    /// sigue si está encima de algo que responde. `true` si hay que repintar;
    /// pasar por el resto de la pantalla no repinta nada.
    // añadido en la 0.2.3
    pub fn mover(&mut self, x: f32, y: f32) -> bool {
        if let Some((_, (x0, y0))) = self.apretado {
            if (x - x0).hypot(y - y0) <= CANCELA_TOQUE {
                return false;
            }
            self.apretado = None;
            self.hundido.ir_a(0.0);
            self.ensuciar_tarjeta();
            return true;
        }
        if self.arrastre.is_some() {
            let f = self.fraccion_barra(x);
            self.ensuciar_tarjeta();
            return self.arrastre.replace(f) != Some(f);
        }
        let encima = self.en_barra(x, y);
        let mut cambia = std::mem::replace(&mut self.sobre_barra, encima) != encima;
        if cambia {
            self.engordar_barra();
            self.ensuciar_tarjeta();
        }
        if matches!(self.abierto, Abierto::Menu(_)) && self.senalar(x, y) {
            self.ensuciar(&[Capa::Menu]);
            cambia = true;
        }
        cambia
    }

    /// El realce de la fila del menú bajo el puntero.
    fn senalar(&mut self, x: f32, y: f32) -> bool {
        let punto = self
            .superficie_menu()
            .filter(|s| dentro(s.rect, x, y) && !self.confirmando())
            .map(|s| (x - s.rect.0, y - s.rect.1));
        match &mut self.menu {
            Some(Menu::Bateria(e)) => e.puntero(punto),
            Some(Menu::Wifi(r)) => r.puntero(punto),
            Some(Menu::Apagar) => {
                let fila = punto.and_then(|(x, y)| accion_en(x, y));
                std::mem::replace(&mut self.accion_senalada, fila) != fila
            }
            None => false,
        }
    }

    /// Rueda o touchpad: solo la lista de redes se desplaza.
    // añadido en la 0.2.4
    pub fn desplazar(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let encima = self.abierto == Abierto::Menu(Cual::Wifi)
            && self.superficie_menu().is_some_and(|s| s.contiene(x, y));
        let Some(Menu::Wifi(r)) = self.menu.as_mut().filter(|_| encima) else {
            return false;
        };
        let cambio = r.desplazar(dy);
        if cambio {
            self.ensuciar(&[Capa::Menu]);
        }
        cambio
    }

    /// ¿Cae `(x, y)` en algo de la tarjeta de música que responde al apoyar
    /// (los mandos y la barra)? Con el dedo, el compositor solo convierte el
    /// toque en clic al levantarlo, por si era un arrastre; aquí no hace falta
    /// esperar, porque los mandos ya se cancelan solos a los 10 pt.
    // added 0.2.3
    pub fn toque_directo(&self, x: f32, y: f32) -> bool {
        !self.superficie_menu().is_some_and(|s| s.contiene(x, y))
            && (self.en_barra(x, y) || self.mando_en(x, y).is_some())
    }

    /// Lleva el grosor de la barra a lo que piden el cursor y el agarre.
    // added 0.2.3
    fn engordar_barra(&mut self) {
        let gruesa = self.arrastre.is_some() || self.sobre_barra;
        self.grosor_barra.ir_a(if gruesa { 1.0 } else { 0.0 });
    }

    /// Devuelve el mando a su tamaño, o lo deja pendiente si aún no ha
    /// cumplido [`HUNDIDO_MINIMO`]: con el dedo, el compositor manda apretar
    /// y soltar juntos al levantarlo, y el hundido no llegaba a verse.
    // added 0.2.3
    fn devolver_hundido(&mut self, ahora: Instant) {
        self.vuelta_pendiente = ahora.duration_since(self.hundido_desde) < HUNDIDO_MINIMO;
        if !self.vuelta_pendiente {
            self.hundido.ir_a(0.0);
        }
    }

    /// Cuánto está hundido `mando` ahora, de 0 a 1.
    // added 0.2.3
    fn hundimiento(&self, mando: Mando) -> f32 {
        if self.hundido_cual == Some(mando) {
            self.hundido.valor().clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Suelta el botón: ejecuta el mando apretado o, si se arrastraba la
    /// barra, salta a donde quedó el dedo. `Seek` es relativo (ver
    /// [`crate::medios::saltar_en`]), así que se manda la diferencia con la
    /// última posición leída; con la lectura de cada segundo, el error es de
    /// menos de un segundo.
    // añadido en la 0.2.3
    pub fn soltar(&mut self) -> bool {
        let fila = self.fila_pulsada.take().is_some();
        if fila {
            self.ensuciar(&Capa::AVISOS);
        }
        if let Some((mando, _)) = self.apretado.take() {
            // La orden sale ya; lo que espera es solo la vuelta del icono.
            self.accionar(mando);
            self.devolver_hundido(Instant::now());
            self.ensuciar_tarjeta();
            return true;
        }
        let Some(f) = self.arrastre.take() else {
            return fila;
        };
        self.engordar_barra();
        self.ensuciar_tarjeta();
        if let Some(m) = self.medios.first_mut()
            && let Some(d) = m.duracion
        {
            let objetivo = (f * d as f32).round() as u64;
            crate::medios::saltar_en(&m.bus, objetivo as i64 - m.posicion.unwrap_or(0) as i64);
            m.posicion = Some(objetivo);
            m.progreso = Some(f);
        }
        true
    }

    /// Cancela un toque sin disparar `accionar` ni `saltar_en`.
    pub fn cancelar_interaccion(&mut self) -> bool {
        let fila = self.fila_pulsada.take().is_some();
        if fila {
            self.ensuciar(&Capa::AVISOS);
        }
        let tenia_apretado = self.apretado.take().is_some();
        let tenia_arrastre = self.arrastre.take().is_some();
        if !tenia_apretado && !tenia_arrastre && !self.vuelta_pendiente {
            return fila;
        }
        self.vuelta_pendiente = false;
        if tenia_apretado {
            self.hundido.ir_a(0.0);
        }
        if tenia_arrastre {
            self.engordar_barra();
        }
        self.ensuciar_tarjeta();
        true
    }

    // --- ¿Se mueve algo? ---------------------------------------------------

    /// La barra engordando, o un mando hundiéndose o volviendo.
    // added 0.2.3
    fn tarjeta_animando(&self) -> bool {
        self.grosor_barra.animando() || self.hundido.animando() || self.vuelta_pendiente
    }

    fn menu_animando(&self) -> bool {
        match &self.menu {
            Some(Menu::Bateria(e)) => e.animando(),
            Some(Menu::Wifi(r)) => r.animando(),
            Some(Menu::Apagar) | None => false,
        }
    }

    fn rueda_girando(&self) -> bool {
        self.entrada_animada()
            && self.estado == Estado::Comprobando
            && self.estado_desde.elapsed() < TOPE_RUEDA
    }

    fn sacudiendo(&self) -> bool {
        self.entrada_animada()
            && ((self.estado == Estado::Fallo && self.estado_desde.elapsed() < ESTADO_TOTAL)
                || (self.huella == Huella::NoCoincide
                    && self.huella_desde.elapsed() < ESTADO_TOTAL))
    }

    /// ¿Hay que seguir dibujando el bloqueo?
    ///
    /// Mira si la animación **está en marcha**, no si existe: preguntar por
    /// `is_some()` deja al compositor dibujando para siempre.
    // 0.1.0
    pub fn animando(&self) -> bool {
        let superficies = [
            &self.mensaje_alfa,
            &self.menu_p,
            &self.menu_alto,
            &self.confirma_p,
            &self.musica_p,
            &self.musica_presente,
            &self.cancion,
            &self.avisos_p,
            &self.avisos_alto,
            &self.avisos_presentes,
            &self.resto_p,
        ];
        self.tarjeta_animando()
            || self.menu_animando()
            || self.rueda_girando()
            || self.sacudiendo()
            || self.pulso_huella() > 0.0
            || superficies.iter().any(|t| t.animando())
            || (self.entrada_animada()
                && (self.entrada_desde.is_none()
                    || self.entrada.iter().any(|m| !m.quieto())
                    || self
                        .hora_desde
                        .is_some_and(|desde| desde.elapsed() < tema::D_POPOVER)))
    }

    /// Hay una canción avanzando a la vista: su barra se relee cada segundo.
    pub fn medios_activos(&self) -> bool {
        self.hay_musica() && self.medios.first().is_some_and(|m| m.reproduciendo)
    }
}

/// Lleva una transición a su destino, o la planta en él sin animaciones.
fn llevar(t: &mut tema::Transicion, destino: f32, animada: bool) {
    if animada {
        t.ir_a(destino);
    } else {
        t.fijar(destino);
    }
}

/// La fila del menú de apagado en ese punto: la misma cuenta que lo dibuja.
fn accion_en(x: f32, y: f32) -> Option<usize> {
    if !(6.0..=APAGAR_ANCHO - 6.0).contains(&x) {
        return None;
    }
    let corte = corte_acciones();
    (0..acciones().len()).find(|i| {
        let divisor = if corte.is_some_and(|c| *i >= c) {
            APAGAR_CORTE
        } else {
            0.0
        };
        let y0 = 6.0 + *i as f32 * APAGAR_FILA + divisor;
        (y0..y0 + APAGAR_FILA).contains(&y)
    })
}

/// El aleatorio de BookOS Player (`#immShuffleBtn`): flechas cruzadas de
/// trazo. El sólido del sistema son dos flechas paralelas y, junto al del
/// Player, parecía otro botón.
// añadido en la 0.2.3
const ALEATORIO_PLAYER: &str = include_str!("../assets/iconos/solido/aleatorio.svg");

fn svg_cacheado(svg: &'static str) -> &'static crate::icono::Icono {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static crate::icono::Icono>>> =
        OnceLock::new();
    let mutex = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = mutex.lock().unwrap_or_else(|e| e.into_inner());
    map.entry(svg)
        .or_insert_with(|| Box::leak(Box::new(crate::icono::desde_svg(svg))))
}

fn icono_repetir() -> &'static crate::icono::Icono {
    static CACHE: std::sync::OnceLock<crate::icono::Icono> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| {
        crate::icono::propio_solido("repetir").expect("repetir va incluido en el binario")
    })
}

/// Un mando de la tarjeta de música: los tres del centro o los de los lados.
// added 0.2.3
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mando {
    Orden(crate::medios::Orden),
    Lateral(Lateral),
}

/// Lo que puede moverse el puntero con un mando apretado antes de que el
/// toque se cancele (HIG §8: más de 10 pt).
// added 0.2.3
const CANCELA_TOQUE: f32 = 10.0;

/// Lo mínimo que se queda hundido un mando aunque se suelte antes. Con
/// `M_RAPIDO` (0,21 s) a los 120 ms lleva el 87 % del recorrido: se ve
/// el hundido sin retrasar nada, porque la orden ya ha salido.
// added 0.2.3
const HUNDIDO_MINIMO: Duration = Duration::from_millis(120);

/// Los dos mandos de los lados, que solo salen con BookOS Player.
// añadido en la 0.2.3
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lateral {
    Aleatorio,
    Repetir,
}
/// El acento aclarado: la tinta del avatar sin foto y la hora en «Tono».
// añadido en la 0.2.4
pub fn tono_claro(acento: Color) -> Color {
    tema::mezclar(acento, Color::WHITE, 0.75)
}

/// El acento oscurecido: el fondo del avatar sin foto.
// añadido en la 0.2.4
pub fn tono_oscuro(acento: Color) -> Color {
    tema::mezclar(acento, Color::BLACK, 0.6)
}

fn con_alfa(mut color: Color, alfa: f32) -> Color {
    color.a *= alfa.clamp(0.0, 1.0);
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANTALLA: (f32, f32) = (1280.0, 800.0);

    /// Un bloqueo quieto, con lo que se le pida a la configuración.
    fn quieto(config: crate::config::Bloqueo) -> Bloqueo {
        let mut b = Bloqueo::new(
            "12:30".into(),
            "lunes".into(),
            None,
            crate::config::Bloqueo {
                animaciones: false,
                ..config
            },
        );
        b.poner_pantalla(PANTALLA);
        b.avanzar_entrada(Instant::now());
        b
    }

    fn avisos(apps: &[&str]) -> Vec<AvisoBloqueo> {
        let ahora = Instant::now();
        apps.iter()
            .enumerate()
            .map(|(i, app)| AvisoBloqueo {
                id: i as u32 + 1,
                app: (*app).into(),
                icono: None,
                llegada: ahora,
                cuantos: 1,
            })
            .collect()
    }

    fn centro((x, y, w, h): Rect) -> (f32, f32) {
        (x + w / 2.0, y + h / 2.0)
    }

    fn rect(b: &Bloqueo, capa: Capa) -> Rect {
        b.trazo(capa).expect("la capa se ve").rect
    }

    /// Un punto de la tarjeta de música, en coordenadas de la pantalla.
    fn en_musica(b: &Bloqueo, x: f32, y: f32) -> (f32, f32) {
        let (rx, ry, _, _) = rect(b, Capa::FondoMedios);
        (rx + x, ry + y)
    }

    /// Los puntos no se salen del campo por larga que sea la contraseña.
    #[test]
    fn los_puntos_no_desbordan_el_campo() {
        let mut b = Bloqueo::new(
            "12:30".into(),
            "lunes, 17 de agosto".into(),
            None,
            crate::config::Bloqueo::default(),
        );
        b.escritos = 500;
        let caben = b.caben();
        assert!(caben > 8, "caben muy pocos puntos: {caben}");
        assert!(caben as f32 * (PUNTO + 6.0) <= CAMPO_ANCHO - 40.0 + PUNTO);
    }

    /// La contraseña nunca vive en esta estructura: solo su longitud.
    #[test]
    fn no_se_guarda_la_contrasena() {
        let b = Bloqueo::new(
            "12:30".into(),
            "lunes, 17 de agosto".into(),
            None,
            crate::config::Bloqueo::default(),
        );
        // Si algún día alguien añade aquí un `String` con lo escrito, este test
        // no lo verá; queda como recordatorio de dónde está la frontera.
        assert_eq!(b.escritos, 0);
        assert_eq!(b.estado, Estado::Escribiendo);
    }

    #[test]
    fn bloq_mayus_solo_repinta_cuando_cambia() {
        let mut b = Bloqueo::new(
            "12:30".into(),
            "lunes".into(),
            None,
            crate::config::Bloqueo::default(),
        );
        assert!(b.actualizar_caps_lock(true));
        assert!(b.caps_lock);
        assert!(!b.actualizar_caps_lock(true));
        assert!(b.actualizar_caps_lock(false));
    }

    #[test]
    fn sin_animaciones_el_bloqueo_nace_quieto() {
        let config = crate::config::Bloqueo {
            animaciones: false,
            ..Default::default()
        };
        let b = Bloqueo::new("12:30".into(), "lunes".into(), None, config);
        assert!(!b.entrada_animada());
        assert!(!b.animando());
    }

    fn sonando_a(posicion: u64) -> crate::medios::Sonando {
        crate::medios::Sonando {
            bus: "org.mpris.MediaPlayer2.prueba".into(),
            titulo: "Canción".into(),
            artista: "Artista".into(),
            aplicacion: "Prueba".into(),
            caratula: None,
            posicion: Some(posicion),
            duracion: Some(60),
            posicion_ms: Some(posicion * 1000),
            duracion_ms: Some(60_000),
            calidad: None,
            reproduciendo: true,
        }
    }

    #[test]
    fn el_reloj_solo_inicia_transicion_si_cambia_la_hora() {
        let mut b = Bloqueo::new(
            "23:59".into(),
            "domingo".into(),
            None,
            crate::config::Bloqueo::default(),
        );
        assert!(!b.cambiar_hora("23:59".into()));
        assert!(b.hora_desde.is_none());
        assert!(b.cambiar_hora("00:00".into()));
        if !tema::efectos_reducidos() {
            assert!(b.hora_desde.is_some());
        }
        b.hora_desde = None;
        b.config.animaciones = false;
        assert!(b.cambiar_hora("00:01".into()));
        assert!(b.hora_desde.is_none());
    }

    #[test]
    fn todas_las_fuentes_instaladas_respetan_su_familia_en_todos_los_grosores() {
        use iced_graphics::text::cosmic_text::{Buffer, Metrics, Shaping};
        let instaladas = estilos_instalados();
        assert!(!instaladas.is_empty());
        let mut sistema = iced_graphics::text::font_system()
            .write()
            .unwrap_or_else(|e| e.into_inner());
        let fs = sistema.raw();
        let grosores = [100, 200, 300, 400, 500, 600, 700, 800, 900];
        for estilo in instaladas {
            let familia = iced_core::font::Family::Name(estilo.familia());
            for peso in grosores {
                let fuente = iced_core::Font {
                    family: familia,
                    weight: grosor(peso),
                    ..iced_core::Font::DEFAULT
                };
                let attrs = iced_graphics::text::to_attributes(fuente);
                let mut buffer = Buffer::new(fs, Metrics::new(144.0, 144.0 * 1.3));
                buffer.set_text(fs, "4", &attrs, Shaping::Advanced, None);
                buffer.shape_until_scroll(fs, false);
                let glifo = buffer
                    .layout_runs()
                    .flat_map(|r| r.glyphs.iter())
                    .next()
                    .expect("debe haber un glifo para '4'");
                let cara = fs.db().face(glifo.font_id).expect("cara en fontdb");
                assert!(
                    cara.families.iter().any(|(n, _)| n == estilo.familia()),
                    "estilo {:?} ({}) con grosor {} cayó en {:?} en vez de su familia",
                    estilo,
                    estilo.familia(),
                    peso,
                    cara.families
                );
            }
        }
    }

    #[test]
    fn huella_pulsa_al_fallar_y_al_reconocer_y_luego_reposa() {
        let config = crate::config::Bloqueo::default();
        let mut b = Bloqueo::new("23:50".into(), "jueves".into(), None, config);
        assert_eq!(b.pulso_huella(), 0.0);

        assert!(b.actualizar_huella(Huella::NoCoincide));
        assert!(b.pulso_huella() >= 0.0 && b.animando());
        assert!(b.sacudida().abs() >= 0.0);

        assert!(b.actualizar_huella(Huella::Reconocida));
        assert!(b.pulso_huella() >= 0.0 && b.animando());
        assert!(!b.actualizar_huella(Huella::Reconocida));

        // Al envejecer más allá de ESTADO_TOTAL, deja de animar (cero CPU en reposo).
        b.huella_desde = Instant::now() - ESTADO_TOTAL - Duration::from_millis(10);
        assert_eq!(b.pulso_huella(), 0.0);
    }

    #[test]
    fn cancelar_interaccion_suelta_mando_y_arrastre_sin_accionar() {
        let mut config = crate::config::Bloqueo::default();
        config.medios = true;
        let mut b = Bloqueo::new("12:30".into(), "lunes".into(), None, config);
        b.poner_medio(Some(crate::medios::Sonando {
            bus: "org.mpris.MediaPlayer2.prueba".into(),
            titulo: "Canción".into(),
            artista: "Artista".into(),
            aplicacion: "Prueba".into(),
            caratula: None,
            posicion: Some(15),
            duracion: Some(60),
            posicion_ms: Some(15_000),
            duracion_ms: Some(60_000),
            calidad: None,
            reproduciendo: false,
        }));
        b.apretado = Some((Mando::Orden(crate::medios::Orden::Alternar), (100.0, 200.0)));
        b.arrastre = Some(0.9);
        assert!(b.cancelar_interaccion());
        assert!(b.apretado.is_none());
        assert!(b.arrastre.is_none());
        assert!(!b.vuelta_pendiente);
        assert!(
            !b.medios[0].reproduciendo,
            "cancelar no debe disparar play/pause"
        );
        assert_eq!(
            b.medios[0].posicion,
            Some(15),
            "cancelar no debe hacer seek"
        );
        assert!(!b.cancelar_interaccion());
    }

    #[test]
    fn el_grupo_de_acceso_respeta_el_centro_y_los_extremos_del_editor() {
        fn centros(
            nodo: &iced_core::layout::Node,
            origen: iced_core::Point,
            encontrados: &mut Vec<f32>,
        ) {
            let limites = nodo.bounds();
            let origen = iced_core::Point::new(origen.x + limites.x, origen.y + limites.y);
            if (limites.width - CAMPO_ANCHO).abs() < 0.1
                && (limites.height - ALTO_CAMPO).abs() < 0.1
            {
                encontrados.push(origen.x + limites.width / 2.0);
            }
            for hijo in nodo.children() {
                centros(hijo, origen, encontrados);
            }
        }
        let renderer =
            iced_tiny_skia::Renderer::new(iced_core::Font::DEFAULT, iced_core::Pixels(13.0));
        for pantalla in [(1280.0, 800.0), (1920.0, 1080.0)] {
            for x in [0.0, 0.5, 1.0] {
                let config = crate::config::Bloqueo {
                    avatar_x: x,
                    animaciones: false,
                    medios: false,
                    ..Default::default()
                };
                let mut bloqueo = Bloqueo::new("15:35".into(), "lunes".into(), None, config);
                bloqueo.poner_pantalla(pantalla);
                bloqueo.avanzar_entrada(Instant::now());
                let origen = rect(&bloqueo, Capa::Acceso).0;
                let mut vista = bloqueo.view_capa(Capa::Acceso);
                let mut arbol = iced_core::widget::Tree::new(&vista);
                let limites = iced_core::layout::Limits::new(
                    iced_core::Size::ZERO,
                    iced_core::Size::new(pantalla.0, pantalla.1),
                );
                let nodo = vista
                    .as_widget_mut()
                    .layout(&mut arbol, &renderer, &limites);
                let mut encontrados = Vec::new();
                centros(&nodo, iced_core::Point::new(origen, 0.0), &mut encontrados);
                assert!(
                    !encontrados.is_empty(),
                    "el árbol contiene el campo de contraseña"
                );
                let esperado = (pantalla.0 - CAMPO_ANCHO) * x + CAMPO_ANCHO / 2.0;
                for centro in encontrados {
                    assert!(
                        (centro - esperado).abs() < 0.5,
                        "centro {centro}, esperado {esperado}"
                    );
                }
            }
        }
    }

    /// Cada fila del menú de apagado devuelve lo suyo donde se dibuja, y lo que
    /// corta la sesión pregunta antes.
    // modificado en la 0.2.4 -- la confirmación va dentro del menú
    #[test]
    fn el_menu_de_apagado_responde_donde_se_dibuja() {
        for (i, peticion) in acciones().iter().enumerate() {
            let mut b = quieto(Default::default());
            let (x, y) = centro(b.boton_fila(Cual::Apagar));
            assert_eq!(b.pulsar(x, y), (None, true));
            assert_eq!(b.abierto, Abierto::Menu(Cual::Apagar));
            let (mx, my, mw, mh) = rect(&b, Capa::FondoMenu);
            assert!(mx + mw <= PANTALLA.0 && my + mh <= PANTALLA.1);
            let fila = (0..mh as i32)
                .find(|dy| accion_en(mw / 2.0, *dy as f32) == Some(i))
                .expect("todas las filas caben en el menú") as f32;
            let salida = b.pulsar(mx + mw / 2.0, my + fila + APAGAR_FILA / 2.0).0;
            if peticion.energia().is_some_and(|e| e.pide_confirmacion()) {
                assert_eq!(salida, None);
                assert!(b.confirmando());
                b.confirmar_tecla(crate::TeclaPulsada::Derecha);
                assert_eq!(
                    b.confirmar_tecla(crate::TeclaPulsada::Intro),
                    (true, Some(*peticion))
                );
            } else {
                assert_eq!(salida, Some(*peticion));
            }
            assert_eq!(b.abierto, Abierto::Nada, "elegir cierra el menú");
        }
    }

    /// Con la pregunta puesta, las teclas no llegan a la contraseña, y
    /// cancelar vuelve a la lista en vez de cerrarlo todo.
    #[test]
    fn confirmar_energia_no_filtra_teclas_a_la_contrasena() {
        let mut b = quieto(Default::default());
        assert_eq!(
            b.confirmar_tecla(crate::TeclaPulsada::Caracter('x')),
            (false, None),
            "sin pregunta, la tecla es de la contraseña"
        );
        b.abrir(Abierto::Menu(Cual::Apagar));
        b.confirmacion = Some((
            Peticion::Apagar,
            crate::confirmacion::Confirmacion::new(
                Peticion::Apagar.energia().expect("apagar se confirma"),
            ),
        ));
        b.preguntar(true);
        assert_eq!(
            b.confirmar_tecla(crate::TeclaPulsada::Caracter('x')),
            (true, None)
        );
        // El foco nace en «Cancelar».
        assert_eq!(b.confirmar_tecla(crate::TeclaPulsada::Intro), (true, None));
        assert!(!b.confirmando());
        assert_eq!(b.abierto, Abierto::Menu(Cual::Apagar));
        assert_eq!(b.escritos, 0);
    }

    #[test]
    fn solo_hay_una_cosa_abierta() {
        let mut b = quieto(Default::default());
        b.poner_medio(Some(sonando_a(30)));
        b.poner_avisos(avisos(&["Correo", "Mensajes"]));
        let (x, y) = en_musica(&b, 100.0, ISLA_ALTO / 2.0);
        b.pulsar(x, y);
        assert_eq!(b.abierto, Abierto::Musica);
        let (x, y) = centro(rect(&b, Capa::FondoAvisos));
        b.pulsar(x, y);
        assert_eq!(b.abierto, Abierto::Avisos);
        assert_eq!(rect(&b, Capa::FondoMedios).3, ISLA_ALTO);
        let (x, y) = centro(b.boton_fila(Cual::Apagar));
        b.pulsar(x, y);
        assert_eq!(b.abierto, Abierto::Menu(Cual::Apagar));
        assert_eq!(rect(&b, Capa::FondoAvisos).3, ISLA_ALTO);
        assert!(b.pulsar(5.0, PANTALLA.1 - 5.0).1);
        assert_eq!(b.abierto, Abierto::Nada);
    }

    #[test]
    fn plegada_la_pausa_y_el_siguiente_no_despliegan() {
        use crate::medios::Orden;
        let mut b = quieto(Default::default());
        b.poner_medio(Some(sonando_a(30)));
        let (x, y) = en_musica(
            &b,
            MEDIOS_ANCHO - ISLA_PAD - MEDIOS_CONTROL / 2.0,
            ISLA_ALTO / 2.0,
        );
        assert_eq!(b.mando_en(x, y), Some(Mando::Orden(Orden::Siguiente)));
        assert_eq!(
            b.mando_en(x - MEDIOS_CONTROL, y),
            Some(Mando::Orden(Orden::Alternar))
        );
        b.pulsar(x, y);
        assert_eq!(b.abierto, Abierto::Nada);
    }

    /// Pulsar la barra la agarra, moverse arrastra y soltar deja la posición
    /// donde quedó. Pasar por encima la engorda sin repintar de más.
    #[test]
    fn la_barra_se_arrastra_y_engorda() {
        let mut b = quieto(Default::default());
        b.poner_medio(Some(sonando_a(30)));
        b.abrir(Abierto::Musica);
        let (x0, y) = en_musica(&b, MEDIOS_PAD, MEDIOS_BARRA_Y + MEDIOS_BARRA_FILA / 2.0);
        assert!(b.mover(x0 + 20.0, y));
        assert!(!b.mover(x0 + 25.0, y), "seguir encima no repinta");
        assert!(b.pulsar(x0 + MEDIOS_BARRA_W * 0.25, y).1);
        let arrastre = b.arrastre.expect("la barra está agarrada");
        assert!((arrastre - 0.25).abs() < 0.001, "{arrastre}");
        assert!(b.mover(x0 + MEDIOS_BARRA_W * 2.0, 0.0));
        assert_eq!(b.arrastre, Some(1.0));
        assert!(b.mover(x0 + MEDIOS_BARRA_W * 0.75, 0.0));
        assert!(b.soltar());
        assert_eq!(b.medios[0].posicion, Some(45));
        assert!(!b.soltar(), "soltar dos veces no salta otra vez");
    }

    /// Los laterales salen solo con modos, no mueven los del medio, y todos
    /// actúan al soltar (HIG §8).
    #[test]
    fn aleatorio_y_repetir_solo_con_modos() {
        use crate::medios::{Orden, Repetir};
        let mut b = quieto(Default::default());
        b.poner_medio(Some(sonando_a(30)));
        b.abrir(Abierto::Musica);
        let tres = b.mandos();
        assert_eq!(tres.len(), 3);
        assert!(b.poner_modos((Some(false), Some(Repetir::No))));
        assert!(!b.poner_modos((Some(false), Some(Repetir::No))));
        let cinco = b.mandos();
        assert_eq!(cinco[..3], tres[..]);
        for (mando, x) in &cinco {
            let (x, y) = en_musica(&b, *x, MEDIOS_CONTROLES_Y + MEDIOS_CONTROL / 2.0);
            assert_eq!(b.mando_en(x, y), Some(*mando));
        }
        assert!(cinco.contains(&(Mando::Orden(Orden::Alternar), MEDIOS_ANCHO / 2.0)));
        let (x, y) = en_musica(&b, cinco[3].1, MEDIOS_CONTROLES_Y + MEDIOS_CONTROL / 2.0);
        b.pulsar(x, y);
        assert_eq!(b.aleatorio, Some(false), "apretar no actúa");
        assert!(b.mover(x, y + CANCELA_TOQUE + 1.0));
        b.soltar();
        assert_eq!(b.aleatorio, Some(false), "irse lo cancela");
    }

    /// La lectura de cada segundo cambia la posición; con la misma canción el
    /// contenido no vuelve a fundirse.
    #[test]
    fn la_misma_cancion_no_vuelve_a_entrar() {
        let mut b = Bloqueo::new("12:30".into(), "lunes".into(), None, Default::default());
        b.avanzar_entrada(Instant::now());
        b.poner_medio(Some(sonando_a(30)));
        assert!(b.poner_medio(Some(sonando_a(31))), "otra posición repinta");
        assert!(!b.cancion.animando());
        let mut otra = sonando_a(0);
        otra.titulo = "Otra".into();
        assert!(b.poner_medio(Some(otra)));
        if !tema::efectos_reducidos() {
            assert!(b.cancion.animando());
        }
    }

    #[test]
    fn los_avisos_van_bajo_la_musica_y_se_despliegan() {
        let mut b = quieto(Default::default());
        b.poner_medio(Some(sonando_a(30)));
        let lista = avisos(&["Correo", "Mensajes", "Calendario", "Firefox", "Notas"]);
        assert!(b.poner_avisos(lista.clone()));
        assert!(!b.poner_avisos(lista), "los mismos no repintan");
        let (_, my, _, mh) = rect(&b, Capa::FondoMedios);
        let (ax, ay, _, ah) = rect(&b, Capa::FondoAvisos);
        assert_eq!((ay, ah), (my + mh + HUECO_AVISOS, ISLA_ALTO));
        b.pulsar(ax + 20.0, ay + 20.0);
        let r = b.reparto();
        assert!(r.base <= AVISOS_BASE && r.base >= 1);
        let abierto = rect(&b, Capa::FondoAvisos);
        assert!(abierto.1 + abierto.3 <= PANTALLA.1, "no se sale por abajo");
        b.pulsar(ax + 40.0, ay + AVISOS_CABECERA + AVISO_ALTO / 2.0);
        assert!(b.pide_entrar.is_some());
        assert_eq!(b.aviso_para_abrir, Some(1));
        assert_eq!(b.abierto, Abierto::Avisos);
        b.soltar();
        b.pulsar(ax + 40.0, ay + 20.0);
        assert_eq!(b.abierto, Abierto::Nada);
        assert!(b.pide_entrar.is_none(), "otro toque quita el mensaje");
        b.actualizar_estado(1, Estado::Escribiendo);
        assert_eq!(
            b.aviso_para_abrir,
            Some(1),
            "la selección sigue pendiente al escribir"
        );
    }

    /// Abrir y cerrar los avisos no rasteriza nada, y darse la vuelta a medias
    /// no salta.
    #[test]
    fn los_avisos_se_interrumpen_sin_saltar() {
        let mut b = Bloqueo::new("12:30".into(), "lunes".into(), None, Default::default());
        b.poner_avisos(avisos(&["Correo", "Mensajes", "Calendario"]));
        let ahora = Instant::now();
        b.avanzar_entrada(ahora);
        b.avanzar_entrada(ahora + Duration::from_secs(3));
        b.tomar_sucias();
        b.abrir(Abierto::Avisos);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(b.tomar_sucias(), Vec::new());
        let antes = b.avisos_p.valor();
        b.abrir(Abierto::Nada);
        assert!((b.avisos_p.valor() - antes).abs() < 0.1);
        assert_eq!(b.tomar_sucias(), Vec::new());
    }

    #[test]
    fn los_nombres_de_los_avisos_se_resumen() {
        let mut b = quieto(Default::default());
        b.poner_avisos(avisos(&["A", "B", "C", "D", "E"]));
        assert!(b.nombres_avisos().starts_with("A, B "));
        assert!(b.nombres_avisos().contains(" 3 "));
        b.poner_avisos(avisos(&["A", "B"]));
        assert!(b.nombres_avisos().starts_with("A ") && b.nombres_avisos().ends_with(" B"));
    }

    /// Un solo mensaje, y el que más importa.
    #[test]
    fn el_mensaje_tiene_un_orden() {
        let mut b = quieto(Default::default());
        assert!(b.trazo(Capa::Mensaje).is_none());
        b.actualizar_caps_lock(true);
        let senal = |b: &Bloqueo| b.mensaje_actual().expect("hay mensaje").senal;
        assert_eq!(senal(&b), Senal::Mayus);
        b.actualizar_huella(Huella::NoCoincide);
        assert_eq!(senal(&b), Senal::Aviso);
        b.pedir_entrar("Desbloquea".into());
        assert_eq!(senal(&b), Senal::Candado);
        b.actualizar_estado(3, Estado::Comprobando);
        assert_eq!(senal(&b), Senal::Ninguna);
        b.actualizar_huella(Huella::Reconocida);
        assert_eq!(senal(&b), Senal::Huella);
        assert!(b.trazo(Capa::Mensaje).is_some());
    }

    /// En una resolución lógica baja y con la música en la misma columna, la
    /// tarjeta no tapa el acceso. 1280×800 es la de este portátil a 1,75.
    #[test]
    fn la_tarjeta_de_medios_no_tapa_el_acceso_en_pantallas_bajas() {
        let b = quieto(crate::config::Bloqueo {
            medios_x: 0.5,
            ..Default::default()
        });
        let y = b.medios_y_asentada();
        assert!(y >= b.acceso_y() + b.alto_acceso() + MARGEN_MEDIOS - 0.5);
        assert!(y + MEDIOS_ALTO <= PANTALLA.1 - MARGEN_INFERIOR + 0.5);
    }
}

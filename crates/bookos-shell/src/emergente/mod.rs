//! Las superficies que aparecen y desaparecen: el menú, el calendario y el
//! launchpad.
//!
//! Son la tercera clase de superficie del shell. El panel y el dock están
//! siempre y tienen tamaño fijo; estas nacen al pulsar algo, se colocan
//! respecto a quien las abrió y se van al pulsar fuera o al pulsar Esc.
//!
//! # Por qué un enum y no otro trait
//!
//! Son tres, se conocen todas en tiempo de compilación y cada una tiene una
//! forma distinta de posicionarse y de responder al teclado. Un trait aquí
//! sería una capa de indirección para tres casos cerrados; el `match` dice lo
//! que hay sin esconderlo. El trait está donde sí hace falta —los widgets del
//! panel, que sí se añaden desde fuera— y aquí no.
//!
//! # Anclaje
//!
//! Cada emergente dice **dónde** quiere salir con [`Ancla`], en píxeles
//! lógicos. El compositor la traduce a la pantalla; el shell no sabe dónde
//! empieza la pantalla ni cuánto mide, solo su relación con quien lo abrió.

mod acceso;
mod acerca;
mod apagar;
mod apariencia;
pub(crate) use apariencia::precalentar_fondos;
mod atajos;
mod bluetooth;
mod brillo;
mod buds;
mod buscador;
mod intencion_buscador;
mod memoria_buscador;
mod calendario;
mod centro;
mod color_carpeta;
mod compartir;
pub(crate) mod control;
pub mod dialogo;
mod elegir_app;
mod emojis;
pub(crate) mod energia;
mod escritorios;
pub mod launchpad;
pub(crate) mod lista;
mod menu;
mod menu_dock;
mod no_molestar;
mod notificaciones;
mod polkit;
mod portapapeles;
mod privacidad;
pub use privacidad::UsoPrivacidad;
mod proyeccion;
pub(crate) mod red;
mod respuesta;
mod sonido;
mod usuarios;

use std::sync::LazyLock;

use crate::Accion;
use crate::view::PanelElement;

/// Español si la sesión va en español, inglés en cualquier otro idioma: la
/// misma regla que `apps.rs` con el `Name[es]` de los `.desktop`.
static ES: LazyLock<bool> = LazyLock::new(|| {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .is_some_and(|l| l.starts_with("es"))
});

// 0.1.0
// modificado en la 0.2.0 -- pública: el compositor la usa para sus propios avisos
pub fn t(es: &'static str, en: &'static str) -> &'static str {
    if *ES { es } else { en }
}

/// Dónde se coloca una superficie emergente.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ancla {
    /// Colgando del panel, con su borde izquierdo en esa `x` lógica. Es lo que
    /// quiere el menú: sale justo debajo del logo.
    BajoElPanel { x: f32 },
    /// Colgando del panel, centrada bajo el widget que la abre. Es lo que
    /// quieren los estados de la derecha: el emergente del volumen sale bajo
    /// su icono, no en un sitio fijo. El shell resuelve el nombre con las
    /// zonas del panel, que son las mismas que deciden a quién va el clic.
    BajoWidget(&'static str),
    /// Justo encima del dock, centrada en esa `x` **relativa al dock**. Es el
    /// menú del clic derecho: sale sobre el icono que lo abrió.
    SobreElDock { x: f32 },
    /// En el centro de la pantalla. El launchpad.
    Centrada,
    /// Con la esquina superior izquierda en ese punto lógico, sin salirse de
    /// la pantalla. Es el menú del clic derecho sobre el escritorio: tiene
    /// que salir junto al cursor, no en el centro.
    Punto { x: f32, y: f32 },
    /// Franja de gestión pegada al borde superior de la pantalla.
    Arriba,
}

/// Qué hacer con una tecla que llega a una emergente.
pub enum Tecla {
    /// La emergente se cierra.
    Cerrar,
    /// La ha consumido y hay que repintar.
    Consumida,
    /// No le interesa; que siga su camino.
    Ignorada,
    /// La ha consumido y además pide algo al compositor. Es Intro sobre una
    /// aplicación del launchpad: consumir la tecla y lanzar son lo mismo.
    Hacer(Accion),
}

pub use acceso::{OpcionAcceso, PeticionAcceso};
pub use compartir::{
    FuenteCompartir, Pantalla as PantallaCompartible, Ventana as VentanaCompartible,
};
pub use elegir_app::PeticionElegirApp;
pub use escritorios::RADIO_MINIATURA as RADIO_MINIATURA_ESCRITORIO;
pub use menu_dock::{
    Entrada as EntradaMenu, Fila as FilaMenu, Marca as MarcaMenu, Rapida as RapidaMenu,
};
pub use polkit::{Identidad as IdentidadPolkit, Peticion as PeticionPolkit};
pub use portapapeles::{
    ContenidoPortapapeles, ElementoPortapapeles, MiniaturaPortapapeles, miniatura_de_imagen,
};
pub use proyeccion::Modo as ModoProyeccion;

/// Recorta un texto al ancho que hay, con puntos suspensivos.
///
/// Vive en las listas de conectividad y se saca aquí porque el toast también lo
/// necesita: dos recortes distintos en el mismo escritorio cortan por sitios
/// distintos.
pub use lista::{recortar as recortar_texto, recortar_cola};

/// La tarjeta de notificaciones con el silencio que ya hubiera puesto.
// 0.1.0
pub(crate) fn notificaciones_con(
    silencio: Option<(std::time::Instant, Option<std::time::Duration>)>,
) -> notificaciones::Notificaciones {
    notificaciones::Notificaciones::con_silencio(silencio)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Transicion {
    /// Se ha entrado en una carpeta: el panel crece y la rejilla se aparta.
    AbrirCarpeta,
    /// Se ha salido: al revés y sin muelle, que rebotar al salir se lee como
    /// que la carpeta no quería cerrarse.
    CerrarCarpeta,
    /// Lo de dentro ha cambiado sin cambiar de vista —el color de la carpeta,
    /// una aplicación que se quita, el modo edición—: fundido y nada más.
    Fundido,
    /// Cambio de página en el launchpad (`+1.0` siguiente, `-1.0` anterior).
    /// Lo dispara cualquier origen (touchpad, rueda, puntos, teclado o borde)
    /// para que todos tengan el mismo deslizamiento lateral en GPU.
    Pagina(f32),
    AbrirDetalle(iced_core::Rectangle),
    CerrarDetalle(iced_core::Rectangle),
}

pub use centro::{alternar_mantener_despierto, mantener_despierto};

pub enum Emergente {
    Menu(menu::Menu),
    Apariencia(apariencia::Apariencia),
    Apagar(apagar::Apagar),
    Calendario(calendario::Calendario),
    Sonido(sonido::Sonido),
    Brillo(brillo::Brillo),
    Energia(energia::Energia),
    MenuDock(menu_dock::MenuDock),
    Acerca(acerca::Acerca),
    /// La hoja de atajos de teclado y gestos.
    Atajos(atajos::Atajos),
    Centro(centro::Centro),
    Notificaciones(notificaciones::Notificaciones),
    Red(red::Red),
    Bluetooth(bluetooth::Bluetooth),
    Launchpad(launchpad::Launchpad),
    Buscador(buscador::Buscador),
    Emojis(emojis::Emojis),
    Portapapeles(portapapeles::Portapapeles),
    Respuesta(respuesta::Respuesta),
    Escritorios(escritorios::Escritorios),
    Proyeccion(proyeccion::Proyeccion),
    ColorCarpeta(color_carpeta::ColorCarpeta),
    /// Pegar, renombrar, información y vista rápida del escritorio.
    // añadido en la 0.2.3
    Dialogo(dialogo::Dialogo),
    Compartir(compartir::Compartir),
    Polkit(polkit::Polkit),
    Acceso(acceso::Acceso),
    ElegirApp(elegir_app::ElegirApp),
    Usuarios(usuarios::Usuarios),
    Privacidad(privacidad::Privacidad),
}

/// Un control de la tarjeta para el lector de pantalla, en coordenadas de la
/// tarjeta (las mismas que recibe `pulsar`). Pulsarlo desde Orca es un clic en
/// su centro: el mismo camino que el ratón, sin una segunda forma de activar.
// añadido en la 0.2.2
pub struct FilaAccesible {
    /// Estable entre actualizaciones: Orca sigue el foco por identificador.
    pub id: String,
    pub rol: accesskit::Role,
    pub nombre: String,
    pub valor: String,
    pub rect: (f32, f32, f32, f32),
    /// Interruptores: encendido o apagado.
    pub marcada: Option<bool>,
    /// La fila señalada con el teclado o el puntero.
    pub seleccionada: bool,
}

impl Emergente {
    /// Cómo se llama la tarjeta para un lector de pantalla.
    // añadido en la 0.2.2
    pub fn titulo_accesible(&self) -> &'static str {
        match self {
            Self::Menu(_) => t("Menú de BookUI", "BookUI menu"),
            Self::Apariencia(_) => t("Apariencia", "Appearance"),
            Self::Apagar(_) => t("Apagar", "Shut down"),
            Self::Calendario(_) => t("Calendario", "Calendar"),
            Self::Sonido(_) => t("Sonido", "Sound"),
            Self::Brillo(_) => t("Brillo", "Brightness"),
            Self::Energia(_) => t("Batería", "Battery"),
            Self::MenuDock(_) => t("Menú", "Menu"),
            Self::Acerca(_) => t("Acerca de este equipo", "About this computer"),
            Self::Atajos(_) => t("Atajos de teclado", "Keyboard shortcuts"),
            Self::Centro(_) => t("Centro de control", "Control Center"),
            Self::Notificaciones(_) => t("Notificaciones", "Notifications"),
            Self::Red(_) => "Wi-Fi",
            Self::Bluetooth(_) => "Bluetooth",
            Self::Launchpad(_) => "Launchpad",
            Self::Buscador(_) => t("Buscador", "Search"),
            Self::Emojis(_) => t("Emojis", "Emoji"),
            Self::Portapapeles(_) => t("Portapapeles", "Clipboard"),
            Self::Respuesta(_) => t("Respuesta", "Reply"),
            Self::Escritorios(_) => t("Escritorios", "Desktops"),
            Self::Proyeccion(_) => t("Proyectar", "Project"),
            Self::ColorCarpeta(_) => t("Color de la carpeta", "Folder color"),
            Self::Dialogo(_) => t("Diálogo", "Dialog"),
            Self::Compartir(_) => t("Compartir pantalla", "Share screen"),
            Self::Polkit(_) => t("Autenticación requerida", "Authentication required"),
            Self::Acceso(_) => t("Permiso", "Permission"),
            Self::ElegirApp(_) => t("Abrir con", "Open with"),
            Self::Usuarios(_) => t("Cambiar de usuario", "Switch user"),
            Self::Privacidad(_) => t("Privacidad", "Privacy"),
        }
    }

    /// Los controles de la tarjeta para el lector de pantalla. Vacío en las
    /// que aún no lo describen: entonces Orca solo lee su título.
    // añadido en la 0.2.2
    pub fn accesible(&self) -> Vec<FilaAccesible> {
        match self {
            Self::Red(r) => r.accesible(),
            Self::Apagar(a) => a.accesible(),
            Self::Menu(m) => m.accesible(),
            Self::Dialogo(d) => d.accesible(),
            Self::Buscador(b) => b.accesible(),
            Self::Portapapeles(p) => p.accesible(),
            Self::Polkit(p) => p.accesible(),
            Self::Acceso(a) => a.accesible(),
            Self::ElegirApp(e) => e.accesible(),
            Self::Usuarios(u) => u.accesible(),
            Self::Compartir(c) => c.accesible(),
            Self::Privacidad(p) => p.accesible(),
            _ => Vec::new(),
        }
    }

    // 0.1.0
    pub fn menu_ventana(opciones: Vec<(String, Accion)>) -> Self {
        Self::MenuDock(menu_dock::MenuDock::ventana(opciones))
    }

    /// El mismo menú, pero anclado a un punto de la pantalla en vez de
    /// centrado: lo que quiere el clic derecho sobre el escritorio.
    // 0.1.1
    // modified 0.2.3 -- entradas armadas por quien lo abre
    pub fn menu_escritorio(entradas: Vec<menu_dock::Entrada>, punto: (f32, f32)) -> Self {
        Self::MenuDock(menu_dock::MenuDock::escritorio(entradas, punto))
    }
    // 0.1.0
    pub fn menu() -> Self {
        Self::Menu(menu::Menu::new())
    }

    // 0.1.0
    pub fn apariencia() -> Self {
        Self::Apariencia(apariencia::Apariencia::new(crate::tema::modo_actual()))
    }

    /// El diálogo del botón de encendido.
    // 0.1.0
    pub fn apagar() -> Self {
        Self::Apagar(apagar::Apagar::new())
    }

    // 0.1.0
    pub fn confirmar_energia(accion: crate::confirmacion::Energia) -> Self {
        Self::Apagar(apagar::Apagar::confirmar(accion))
    }

    // añadido en la 0.2.3
    pub fn confirmar_con(confirmacion: crate::confirmacion::Confirmacion) -> Self {
        Self::Apagar(apagar::Apagar::confirmar_con(confirmacion))
    }

    // 0.1.0
    pub fn calendario() -> Self {
        Self::Calendario(calendario::Calendario::new())
    }

    // 0.1.0
    pub fn sonido() -> Self {
        Self::Sonido(sonido::Sonido::new())
    }

    // 0.1.0
    pub fn brillo() -> Self {
        Self::Brillo(brillo::Brillo::new())
    }

    // 0.1.0
    pub fn energia() -> Self {
        Self::Energia(energia::Energia::new())
    }

    // 0.1.0
    pub fn acerca() -> Self {
        Self::Acerca(acerca::Acerca::new())
    }

    // añadido en la 0.2.0
    pub fn atajos() -> Self {
        Self::Atajos(atajos::Atajos::new())
    }

    // 0.1.0
    pub fn centro() -> Self {
        Self::Centro(centro::Centro::new())
    }

    // 0.1.0
    pub fn notificaciones() -> Self {
        Self::Notificaciones(notificaciones::Notificaciones::new())
    }

    // 0.1.0
    pub fn red() -> Self {
        Self::Red(red::Red::new())
    }

    // 0.1.0
    pub fn bluetooth() -> Self {
        Self::Bluetooth(bluetooth::Bluetooth::new())
    }

    // 0.1.0
    // modified 0.2.3 -- entradas armadas por el dock
    pub fn menu_dock(entradas: Vec<menu_dock::Entrada>, x: f32) -> Self {
        Self::MenuDock(menu_dock::MenuDock::dock(entradas, x))
    }

    /// `pantalla` es el tamaño **lógico** de la pantalla: el launchpad la
    /// ocupa entera.
    // 0.1.0
    pub fn launchpad(pantalla: (f32, f32)) -> Self {
        Self::Launchpad(launchpad::Launchpad::new(pantalla))
    }

    /// El buscador de Meta+Espacio con un tamaño de referencia para clientes
    /// del shell que no conocen la pantalla. Se conserva para tests y para
    /// integraciones externas.
    // 0.1.0
    // modified 0.1.1 -- pasa la lista de abiertas
    pub fn buscador() -> Self {
        Self::buscador_en((1920.0, 1080.0), Vec::new())
    }

    // 0.1.1
    pub fn emojis(x: f32, y: f32, recientes: &[String]) -> Self {
        Self::Emojis(emojis::Emojis::new(x, y, recientes))
    }

    pub fn portapapeles(x: f32, y: f32, elementos: Vec<ElementoPortapapeles>) -> Self {
        Self::Portapapeles(portapapeles::Portapapeles::new(x, y, elementos))
    }

    /// El buscador de Meta+Espacio. `pantalla` está en píxeles lógicos para
    /// que el ancho sea cómodo tanto en un portátil como en un monitor 4K/8K.
    /// `abiertas` son los `(exec, app_id)` con ventana: elegir una de esas
    /// aplicaciones la trae en vez de abrir otra.
    // 0.1.0
    // modified 0.1.1 -- pasa la lista de abiertas
    pub fn buscador_en(pantalla: (f32, f32), abiertas: Vec<(String, String)>) -> Self {
        Self::Buscador(buscador::Buscador::new(pantalla, abiertas))
    }

    /// La caja para responder a la notificación `id` sin abrir su aplicación.
    // 0.1.0
    pub fn respuesta(id: u32, app: &str, resumen: &str) -> Self {
        Self::Respuesta(respuesta::Respuesta::new(id, app, resumen))
    }

    // 0.1.0
    pub fn escritorios(pantalla: (f32, f32), activo: usize, nombres: Vec<String>) -> Self {
        Self::Escritorios(escritorios::Escritorios::new(pantalla, activo, nombres))
    }

    // 0.1.0
    pub fn color_carpeta(carpetas: &[(&str, Option<&str>)]) -> Self {
        Self::ColorCarpeta(color_carpeta::ColorCarpeta::new(carpetas))
    }
    // 0.1.0
    pub fn proyeccion(conectadas: usize) -> Self {
        Self::Proyeccion(proyeccion::Proyeccion::new(conectadas))
    }

    /// El permiso de compartir pantalla que pide el portal de escritorio.
    // 0.1.0
    pub fn compartir(
        sesion: u32,
        app: String,
        pantallas: Vec<compartir::Pantalla>,
        ventanas: Vec<compartir::Ventana>,
        permitir_pantallas: bool,
        permitir_ventanas: bool,
    ) -> Self {
        Self::Compartir(compartir::Compartir::new(
            sesion,
            app,
            pantallas,
            ventanas,
            permitir_pantallas,
            permitir_ventanas,
        ))
    }

    /// El diálogo de autenticación de Polkit.
    pub fn polkit(peticion: polkit::Peticion) -> Self {
        Self::Polkit(polkit::Polkit::new(peticion))
    }

    /// El diálogo de permisos de `xdg-desktop-portal` (`Access`).
    pub fn acceso(peticion: acceso::PeticionAcceso) -> Self {
        Self::Acceso(acceso::Acceso::new(peticion))
    }

    /// El diálogo «Abrir con…» de `xdg-desktop-portal` (`AppChooser`).
    pub fn elegir_app(peticion: elegir_app::PeticionElegirApp) -> Self {
        Self::ElegirApp(elegir_app::ElegirApp::new(peticion))
    }

    /// Tarjeta de cambio rápido de usuario del panel.
    pub fn usuarios() -> Self {
        Self::Usuarios(usuarios::Usuarios::new())
    }

    /// Tarjeta de privacidad del panel.
    pub fn privacidad() -> Self {
        Self::Privacidad(privacidad::Privacidad::new())
    }

    /// Nombre para las trazas.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn nombre(&self) -> &'static str {
        match self {
            Self::Menu(_) => "menu",
            Self::Apariencia(_) => "apariencia",
            Self::Apagar(_) => "apagar",
            Self::Calendario(_) => "calendario",
            Self::Sonido(_) => "sonido",
            Self::Brillo(_) => "brillo",
            Self::Energia(_) => "energia",
            Self::MenuDock(m) => {
                if m.es_ventana() {
                    "menu-ventana"
                } else {
                    "menu-dock"
                }
            }
            Self::Acerca(_) => "acerca",
            Self::Atajos(_) => "atajos",
            Self::Centro(_) => "centro",
            Self::Notificaciones(_) => "notificaciones",
            Self::Red(_) => "red",
            Self::Bluetooth(_) => "bluetooth",
            Self::Launchpad(_) => "launchpad",
            Self::Buscador(_) => "buscador",
            Self::Emojis(_) => "emojis",
            Self::Portapapeles(_) => "portapapeles",
            Self::Respuesta(_) => "respuesta",
            Self::Escritorios(_) => "escritorios",
            Self::Proyeccion(_) => "proyeccion",
            Self::ColorCarpeta(_) => "color_carpeta",
            Self::Dialogo(_) => "dialogo",
            Self::Compartir(_) => "compartir",
            Self::Polkit(_) => "polkit",
            Self::Acceso(_) => "acceso",
            Self::ElegirApp(_) => "elegir-app",
            Self::Usuarios(_) => "usuarios",
            Self::Privacidad(_) => "privacidad",
        }
    }

    /// Tamaño lógico.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn size(&self) -> (f32, f32) {
        match self {
            Self::Menu(m) => m.size(),
            Self::Apariencia(a) => a.size(),
            Self::Apagar(a) => a.size(),
            Self::Calendario(c) => c.size(),
            Self::Sonido(s) => s.size(),
            Self::Brillo(b) => b.size(),
            Self::Energia(e) => e.size(),
            Self::MenuDock(m) => m.size(),
            Self::Acerca(a) => a.size(),
            Self::Atajos(a) => a.size(),
            Self::Centro(c) => c.size(),
            Self::Notificaciones(n) => n.size(),
            Self::Red(r) => r.size(),
            Self::Bluetooth(b) => b.size(),
            Self::Launchpad(l) => l.size(),
            Self::Buscador(b) => b.size(),
            Self::Emojis(e) => e.size(),
            Self::Portapapeles(p) => p.size(),
            Self::Respuesta(r) => r.size(),
            Self::Escritorios(e) => e.size(),
            Self::Proyeccion(p) => p.size(),
            Self::ColorCarpeta(c) => c.size(),
            Self::Dialogo(d) => d.size(),
            Self::Compartir(c) => c.size(),
            Self::Polkit(p) => p.size(),
            Self::Acceso(a) => a.size(),
            Self::ElegirApp(e) => e.size(),
            Self::Usuarios(u) => u.size(),
            Self::Privacidad(p) => p.size(),
        }
    }

    pub fn contiene(&self, x: f32, y: f32) -> bool {
        match self {
            Self::MenuDock(m) => m.contiene(x, y),
            _ => {
                let (w, h) = self.size();
                x >= 0.0 && y >= 0.0 && x < w && y < h
            }
        }
    }

    /// El alto con el que hay que **colocarla**, cuando no es el que mide
    /// ahora mismo.
    ///
    /// Solo el buscador lo tiene: su alto cambia con cada tecla —cada resultado
    /// que entra o sale es media fila— y centrarlo por el alto de ahora lo hace
    /// saltar mientras escribes. Se coloca por el alto estable de su campo: el
    /// campo queda centrado y la lista crece hacia abajo. Las demás devuelven
    /// `None` y se colocan por lo que miden, que es lo que siempre han hecho.
    // 0.1.0
    pub fn alto_estable(&self) -> Option<f32> {
        match self {
            Self::Buscador(_) => Some(buscador::Buscador::alto_colocacion()),
            _ => None,
        }
    }

    /// Lo que ocupa de verdad dentro de su buffer, si es menos. Solo el
    /// buscador: crece dentro de un buffer del alto máximo.
    // añadido en la 0.2.0
    pub fn alto_visible(&self) -> Option<f32> {
        match self {
            Self::Buscador(b) => Some(b.alto_visible()),
            Self::Centro(c) => c.alto_visible(),
            _ => None,
        }
    }

    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn ancla(&self) -> Ancla {
        match self {
            Self::Menu(m) => m.ancla(),
            Self::Apariencia(a) => a.ancla(),
            Self::Apagar(a) => a.ancla(),
            Self::Calendario(c) => c.ancla(),
            Self::Sonido(s) => s.ancla(),
            Self::Brillo(b) => b.ancla(),
            Self::Energia(e) => e.ancla(),
            Self::MenuDock(m) => m.ancla(),
            Self::Acerca(a) => a.ancla(),
            Self::Atajos(a) => a.ancla(),
            Self::Centro(c) => c.ancla(),
            Self::Notificaciones(n) => n.ancla(),
            Self::Red(r) => r.ancla(),
            Self::Bluetooth(b) => b.ancla(),
            Self::Launchpad(l) => l.ancla(),
            Self::Buscador(b) => b.ancla(),
            Self::Emojis(e) => e.ancla(),
            Self::Portapapeles(p) => p.ancla(),
            Self::Respuesta(r) => r.ancla(),
            Self::Escritorios(e) => e.ancla(),
            Self::Proyeccion(p) => p.ancla(),
            Self::ColorCarpeta(c) => c.ancla(),
            Self::Dialogo(d) => d.ancla(),
            Self::Compartir(c) => c.ancla(),
            Self::Polkit(p) => p.ancla(),
            Self::Acceso(a) => a.ancla(),
            Self::ElegirApp(e) => e.ancla(),
            Self::Usuarios(u) => u.ancla(),
            Self::Privacidad(p) => p.ancla(),
        }
    }

    /// Relee lo suyo. `true` si lo que enseña ha cambiado.
    ///
    /// Solo las tarjetas que dependen de algo de fuera —las redes a la vista,
    /// los dispositivos emparejados— y solo mientras están abiertas: cerrada,
    /// una emergente no existe, así que esto no es un sondeo en reposo.
    // 0.1.0
    pub fn refrescar(&mut self) -> bool {
        match self {
            Self::Red(r) => r.refrescar(),
            Self::Bluetooth(b) => b.refrescar(),
            Self::Sonido(s) => s.refrescar(),
            Self::Centro(c) => c.refrescar(),
            Self::Brillo(b) => b.refrescar(),
            Self::Energia(e) => e.refrescar(),
            Self::Acerca(a) => a.refrescar(),
            _ => false,
        }
    }

    /// Vuelve a resolver los iconos cacheados de la tarjeta abierta tras cambiar de tema.
    pub fn recargar_iconos(&mut self, notificaciones: &[crate::notificaciones::Notificacion]) {
        match self {
            Self::Launchpad(l) => l.recargar_iconos(),
            Self::Buscador(b) => b.recargar_iconos(),
            Self::Centro(c) => c.recargar_iconos(),
            Self::Notificaciones(n) => n.actualizar(notificaciones.to_vec()),
            Self::Polkit(p) => p.recargar_iconos(),
            Self::Acceso(a) => a.recargar_iconos(),
            Self::ElegirApp(e) => e.recargar_iconos(),
            Self::Compartir(c) => c.recargar_iconos(),
            Self::Privacidad(p) => p.recargar_iconos(),
            _ => {}
        }
    }

    /// ¿Tiene una animación propia en marcha dentro de su buffer?
    ///
    /// No es la de entrada y salida, que la lleva el compositor moviendo la
    /// superficie: es el contenido cambiando —la rejilla del launchpad
    /// pasando de página— y obliga a repintar el buffer en cada fotograma.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn animando(&self) -> bool {
        match self {
            Self::Launchpad(l) => l.animando(),
            Self::Buscador(b) => b.animando(),
            Self::Emojis(e) => e.animando(),
            Self::Portapapeles(p) => p.animando(),
            Self::Respuesta(r) => r.animando(),
            Self::Apariencia(a) => a.animando(),
            Self::Apagar(a) => a.animando(),
            Self::Menu(m) => m.animando(),
            Self::MenuDock(m) => m.animando(),
            Self::Calendario(c) => c.animando(),
            Self::Sonido(s) => s.animando(),
            Self::Energia(e) => e.animando(),
            Self::Centro(c) => c.animando(),
            Self::Notificaciones(n) => n.animando(),
            Self::Red(r) => r.animando(),
            Self::Bluetooth(b) => b.animando(),
            Self::Acerca(a) => a.animando(),
            Self::Atajos(_) => false,
            Self::Escritorios(e) => e.animando(),
            Self::Proyeccion(p) => p.animando(),
            Self::ColorCarpeta(c) => c.animando(),
            Self::Dialogo(d) => d.animando(),
            Self::Compartir(c) => c.animando(),
            Self::Polkit(p) => p.animando(),
            Self::Acceso(a) => a.animando(),
            Self::ElegirApp(e) => e.animando(),
            Self::Usuarios(u) => u.animando(),
            Self::Privacidad(p) => p.animando(),
            Self::Brillo(b) => b.animando(),
        }
    }

    /// Próximo instante en que esta tarjeta cambia sola sin animar fotogramas.
    pub fn proxima_alarma(&self) -> Option<std::time::Duration> {
        match self {
            Self::Buscador(b) => b.proxima_alarma(),
            Self::Centro(c) => c.proxima_alarma(),
            Self::Acerca(a) => a.proxima_alarma(),
            _ => None,
        }
    }

    /// El compositor anima el cambio conservando la superficie de antes.
    // 0.1.0
    pub fn tomar_transicion(&mut self) -> Option<Transicion> {
        match self {
            Self::Centro(c) => c.tomar_transicion(),
            Self::Launchpad(l) => l.tomar_transicion(),
            _ => None,
        }
    }

    /// El launchpad y la vista general. El panel no se dibuja por encima: son
    /// modos temporales que gobiernan toda la pantalla aunque su chrome ocupe
    /// solo la zona con contenido.
    // 0.1.0
    pub fn tapa_la_pantalla(&self) -> bool {
        matches!(self, Self::Launchpad(_) | Self::Escritorios(_))
    }

    /// El color con que se limpia el buffer antes de dibujar la vista, y el
    /// radio opcional con el que redondear sus cuatro esquinas después del
    /// pintado para evitar `fill_path` translúcidos en tiny-skia.
    // 0.1.0
    pub fn fondo(&self) -> Option<iced_core::Color> {
        self.fondo_y_radio().0
    }

    pub(crate) fn fondo_y_radio(&self) -> (Option<iced_core::Color>, Option<f32>) {
        match self {
            Self::Escritorios(e) => (Some(e.fondo()), None),
            _ if crate::tema::cristal() => match self {
                Self::Centro(c) if c.es_musica_grande() => {
                    (Some(c.fondo_cristal_musica()), Some(crate::tema::R_POPOVER))
                }
                Self::Centro(_)
                | Self::Menu(_)
                | Self::Apariencia(_)
                | Self::Calendario(_)
                | Self::Sonido(_)
                | Self::Brillo(_)
                | Self::Energia(_)
                | Self::Notificaciones(_)
                | Self::Red(_)
                | Self::Bluetooth(_)
                | Self::Emojis(_)
                | Self::Portapapeles(_)
                | Self::Usuarios(_)
                | Self::Privacidad(_) => (
                    Some(crate::tema::material_fondo(crate::tema::card())),
                    Some(crate::tema::R_POPOVER),
                ),
                _ => (None, None),
            },
            _ => (None, None),
        }
    }

    pub(crate) fn necesita_repintar(&self) -> bool {
        match self {
            Self::Centro(c) => c.necesita_repintar(),
            _ => self.animando(),
        }
    }

    pub(crate) fn marcar_pintada(&mut self) {
        if let Self::Centro(c) = self {
            c.marcar_pintada();
        }
    }

    /// El velo a pantalla completa que va detrás, si la emergente lo quiere.
    /// Lo pinta el compositor con un color sólido, que en la GPU es gratis.
    // 0.1.0
    pub fn velo(&self) -> Option<iced_core::Color> {
        match self {
            Self::Launchpad(l) => Some(l.velo()),
            // La vista de escritorios **no** lo lleva: es una franja que se
            // asoma sobre el escritorio, no algo que haya que atender, y apagar
            // lo de debajo la convertiría en un diálogo.
            Self::Buscador(b) => Some(b.velo()),
            Self::Respuesta(r) => Some(r.velo()),
            // La ficha es informativa y no necesita oscurecer el escritorio.
            Self::Acerca(_) => None,
            Self::Atajos(a) => Some(a.velo()),
            // Es un diálogo: hay que contestarle antes de seguir, y el velo es
            // lo que lo dice sin escribirlo.
            Self::Apagar(a) => Some(a.velo()),
            // También es un diálogo, y de los que hay que mirar dos veces:
            // alguien está pidiendo ver la pantalla entera.
            Self::Compartir(c) => Some(c.velo()),
            Self::Polkit(p) => Some(p.velo()),
            Self::Acceso(a) => Some(a.velo()),
            Self::ElegirApp(e) => Some(e.velo()),
            Self::Dialogo(d) => Some(d.velo()),
            _ => None,
        }
    }

    pub fn usa_cristal(&self) -> bool {
        crate::tema::cristal() && self.formas_cristal()[0].is_some()
    }

    /// El compositor necesita el contorno de la tarjeta, sin la sombra ni
    /// el espacio entre un menú y su submenú.
    pub(crate) fn formas_cristal(&self) -> [Option<crate::tema::FormaCristal>; 2] {
        use crate::tema::{FormaCristal, R_DIALOGO, R_POPOVER, R_TARJETA};
        let (margen, radio) = match self {
            Self::Launchpad(_) | Self::Escritorios(_) => return [None; 2],
            Self::MenuDock(m) => return m.formas_cristal(),
            Self::Apagar(_) => (0.0, apagar::R_DIALOGO_CIRCULAR),
            Self::Atajos(_) => (0.0, R_TARJETA),
            Self::Compartir(_) => (compartir::MARGEN_SOMBRA, R_TARJETA),
            Self::Proyeccion(_) => (proyeccion::MARGEN_SOMBRA, R_TARJETA),
            Self::ColorCarpeta(_)
            | Self::Dialogo(_)
            | Self::Polkit(_)
            | Self::Acceso(_)
            | Self::ElegirApp(_) => (color_carpeta::SOMBRA, R_DIALOGO),
            Self::Acerca(_) | Self::Respuesta(_) | Self::Buscador(_) => (0.0, R_DIALOGO),
            Self::Menu(_)
            | Self::Apariencia(_)
            | Self::Calendario(_)
            | Self::Sonido(_)
            | Self::Brillo(_)
            | Self::Energia(_)
            | Self::Centro(_)
            | Self::Notificaciones(_)
            | Self::Red(_)
            | Self::Bluetooth(_)
            | Self::Emojis(_)
            | Self::Portapapeles(_)
            | Self::Usuarios(_)
            | Self::Privacidad(_) => (0.0, R_POPOVER),
        };
        let (ancho, alto) = self.size();
        let alto = self.alto_visible().unwrap_or(alto);
        [Some(FormaCristal::con_margen((ancho, alto), margen, radio)), None]
    }

    /// El realce de lo señalado: rectángulo **relativo a la emergente** y si
    /// lleva marco de acento. Va en su propia superficie para que mover el
    /// ratón no cueste un repintado.
    // 0.1.0
    pub fn realce(&self) -> Option<(iced_core::Rectangle, bool)> {
        match self {
            Self::Launchpad(l) => l.realce(),
            _ => None,
        }
    }

    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn view(&self) -> PanelElement<'_> {
        match self {
            Self::Menu(m) => m.view(),
            Self::Apariencia(a) => a.view(),
            Self::Apagar(a) => a.view(),
            Self::Calendario(c) => c.view(),
            Self::Sonido(s) => s.view(),
            Self::Brillo(b) => b.view(),
            Self::Energia(e) => e.view(),
            Self::MenuDock(m) => m.view(),
            Self::Acerca(a) => a.view(),
            Self::Atajos(a) => a.view(),
            Self::Centro(c) => c.view(),
            Self::Notificaciones(n) => n.view(),
            Self::Red(r) => r.view(),
            Self::Bluetooth(b) => b.view(),
            Self::Launchpad(l) => l.view(),
            Self::Buscador(b) => b.view(),
            Self::Emojis(e) => e.view(),
            Self::Portapapeles(p) => p.view(),
            Self::Respuesta(r) => r.view(),
            Self::Escritorios(e) => e.view(),
            Self::Proyeccion(p) => p.view(),
            Self::ColorCarpeta(c) => c.view(),
            Self::Dialogo(d) => d.view(),
            Self::Compartir(c) => c.view(),
            Self::Polkit(p) => p.view(),
            Self::Acceso(a) => a.view(),
            Self::ElegirApp(e) => e.view(),
            Self::Usuarios(u) => u.view(),
            Self::Privacidad(p) => p.view(),
        }
    }

    /// ¿Dibuja lo señalado en una superficie aparte?
    ///
    /// Si es que sí, mover el ratón por encima no repinta su buffer.
    // 0.1.0
    pub fn usa_realce(&self) -> bool {
        matches!(self, Self::Launchpad(_))
    }

    /// Mueve el puntero por encima, en coordenadas lógicas relativas a la
    /// esquina superior izquierda de la emergente. `None` = está fuera.
    /// Devuelve `true` si hay que repintar.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn puntero(&mut self, punto: Option<(f32, f32)>) -> bool {
        match self {
            Self::Menu(m) => m.puntero(punto),
            Self::Apariencia(a) => a.puntero(punto),
            Self::Apagar(a) => a.puntero(punto),
            Self::Calendario(c) => c.puntero(punto),
            Self::Sonido(s) => s.puntero(punto),
            Self::Brillo(b) => b.puntero(punto),
            Self::Energia(e) => e.puntero(punto),
            Self::MenuDock(m) => m.puntero(punto),
            Self::Acerca(a) => a.puntero(punto),
            Self::Atajos(_) => false,
            Self::Centro(c) => c.puntero(punto),
            Self::Notificaciones(n) => n.puntero(punto),
            Self::Red(r) => r.puntero(punto),
            Self::Bluetooth(b) => b.puntero(punto),
            Self::Launchpad(l) => l.puntero(punto),
            Self::Buscador(b) => b.puntero(punto),
            Self::Emojis(e) => e.puntero(punto),
            Self::Portapapeles(p) => p.puntero(punto),
            // Un campo de texto: no hay nada que señalar con el ratón.
            Self::Respuesta(_) => false,
            Self::Escritorios(e) => e.puntero(punto),
            Self::Proyeccion(p) => p.puntero(punto),
            Self::ColorCarpeta(c) => c.puntero(punto),
            Self::Dialogo(d) => d.puntero(punto),
            Self::Compartir(c) => c.puntero(punto),
            Self::Polkit(p) => p.puntero(punto),
            Self::Acceso(a) => a.puntero(punto),
            Self::ElegirApp(e) => e.puntero(punto),
            Self::Usuarios(u) => u.puntero(punto),
            Self::Privacidad(p) => p.puntero(punto),
        }
    }

    /// Pulsación, en las mismas coordenadas. `None` si ahí no hay nada que
    /// hacer.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn pulsar(&mut self, x: f32, y: f32) -> Option<Accion> {
        match self {
            Self::Menu(m) => m.pulsar(x, y),
            Self::Apariencia(a) => a.pulsar(x, y),
            Self::Apagar(a) => a.pulsar(x, y),
            Self::Calendario(c) => c.pulsar(x, y),
            Self::Sonido(s) => s.pulsar(x, y),
            Self::Brillo(b) => b.pulsar(x, y),
            Self::Energia(e) => e.pulsar(x, y),
            Self::MenuDock(m) => m.pulsar(x, y),
            Self::Acerca(a) => a.pulsar(x, y),
            Self::Atajos(_) => None,
            Self::Centro(c) => c.pulsar(x, y),
            Self::Notificaciones(n) => n.pulsar(x, y),
            Self::Red(r) => r.pulsar(x, y),
            Self::Bluetooth(b) => b.pulsar(x, y),
            Self::Launchpad(l) => l.pulsar(x, y),
            Self::Buscador(b) => b.pulsar(x, y),
            Self::Emojis(e) => e.pulsar(x, y),
            Self::Portapapeles(p) => p.pulsar(x, y),
            Self::Respuesta(_) => None,
            Self::Escritorios(e) => e.pulsar(x, y),
            Self::Proyeccion(p) => p.pulsar(x, y),
            Self::ColorCarpeta(c) => c.pulsar(x, y),
            Self::Dialogo(d) => d.pulsar(x, y),
            Self::Compartir(c) => c.pulsar(x, y),
            Self::Polkit(p) => p.pulsar(x, y),
            Self::Acceso(a) => a.pulsar(x, y),
            Self::ElegirApp(e) => e.pulsar(x, y),
            Self::Usuarios(u) => u.pulsar(x, y),
            Self::Privacidad(p) => p.pulsar(x, y),
        }
    }

    /// Desplazamiento de rueda o touchpad, en píxeles lógicos. `true` si ha
    /// cambiado algo y hay que repintar.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn desplazar(&mut self, dx: f32, dy: f32) -> bool {
        self.desplazar_con_origen(dx, dy, false)
    }

    pub(crate) fn desplazar_con_origen(&mut self, dx: f32, dy: f32, dedos: bool) -> bool {
        match self {
            Self::Launchpad(l) => l.desplazar_con_origen(dx, dy, dedos),
            _ if dx == 0.0 && dy == 0.0 => false,
            Self::Emojis(e) => e.desplazar(dy),
            Self::Portapapeles(p) => p.desplazar_con_origen(dy, dedos),
            Self::Sonido(s) => s.desplazar_con_origen(dx, dy, dedos),
            Self::Brillo(b) => b.desplazar_con_origen(dx, dy, dedos),
            Self::Red(r) => r.desplazar(dy),
            Self::Bluetooth(b) => b.desplazar(dy),
            Self::Centro(c) => c.desplazar(dy),
            Self::Notificaciones(n) => n.desplazar(dy),
            Self::ElegirApp(e) => e.desplazar(dy),
            Self::Usuarios(u) => u.desplazar(dy),
            Self::Privacidad(p) => p.desplazar(dy),
            Self::Compartir(c) => c.desplazar(dy),
            // El menú y el calendario caben enteros; no hay nada que desplazar.
            _ => false,
        }
    }

    /// El botón se ha soltado. `true` si hay que repintar.
    ///
    /// Solo le importa a lo que se arrastra: hasta el deslizador del volumen,
    /// ninguna emergente necesitaba saber cuándo acababa una pulsación.
    /// Devuelve si hay que repintar y, si soltar completa una interacción, qué
    /// hacer: en el launchpad, soltar un icono sin haberlo arrastrado **es** la
    /// pulsación, y por eso la acción no puede salir de `pulsar`.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn soltar(&mut self) -> (bool, Option<Accion>) {
        match self {
            Self::Sonido(s) => (s.soltar(), None),
            Self::Brillo(b) => (b.soltar(), None),
            Self::Buscador(b) => (b.soltar(), None),
            Self::Centro(c) => c.soltar(),
            Self::Emojis(e) => (e.soltar(), None),
            Self::Portapapeles(p) => (p.soltar(), None),
            Self::Launchpad(l) => l.soltar(),
            Self::ColorCarpeta(c) => (c.soltar(), None),
            _ => (false, None),
        }
    }

    /// ¿Tiene algo agarrado? Mientras lo tenga, el puntero le sigue llegando
    /// aunque se salga de la tarjeta: al llevar el volumen al máximo de un
    /// tirón, la mano se sale y el deslizador tiene que seguir.
    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn agarrado(&self) -> bool {
        match self {
            Self::Sonido(s) => s.agarrado(),
            Self::Brillo(b) => b.agarrado(),
            Self::Buscador(b) => b.agarrado(),
            Self::Centro(c) => c.agarrado(),
            Self::Emojis(e) => e.agarrado(),
            Self::Portapapeles(p) => p.agarrado(),
            Self::Launchpad(l) => l.agarrado(),
            Self::ColorCarpeta(c) => c.agarrado(),
            _ => false,
        }
    }

    // añadido en la 0.2.0 -- el reconocimiento táctil consulta la geometría sin ejecutar la acción.
    pub fn arrastre_en(&self, x: f32, y: f32) -> bool {
        match self {
            Self::Sonido(s) => s.arrastre_en(x, y),
            Self::Brillo(b) => b.arrastre_en(x, y),
            Self::Buscador(b) => b.arrastre_en(x, y),
            Self::Centro(c) => c.arrastre_en(x, y),
            Self::Emojis(e) => e.arrastre_en(x, y),
            Self::Portapapeles(p) => p.arrastre_en(x, y),
            Self::Launchpad(l) => l.arrastre_en(x, y),
            Self::ColorCarpeta(c) => c.arrastre_en(x, y),
            _ => false,
        }
    }

    // 0.1.0
    // modified 0.1.1 -- selector de emojis
    pub fn tecla(&mut self, tecla: crate::TeclaPulsada) -> Tecla {
        match self {
            Self::Menu(m) => m.tecla(tecla),
            Self::Apariencia(a) => a.tecla(tecla),
            Self::Apagar(a) => a.tecla(tecla),
            Self::Calendario(c) => c.tecla(tecla),
            Self::Sonido(s) => s.tecla(tecla),
            Self::Brillo(b) => b.tecla(tecla),
            Self::Energia(e) => e.tecla(tecla),
            Self::MenuDock(m) => m.tecla(tecla),
            Self::Acerca(a) => a.tecla(tecla),
            Self::Atajos(a) => a.tecla(tecla),
            Self::Centro(c) => c.tecla(tecla),
            Self::Notificaciones(n) => n.tecla(tecla),
            Self::Red(r) => r.tecla(tecla),
            Self::Bluetooth(b) => b.tecla(tecla),
            Self::Launchpad(l) => l.tecla(tecla),
            Self::Buscador(b) => b.tecla(tecla),
            Self::Emojis(e) => e.tecla(tecla),
            Self::Portapapeles(p) => p.tecla(tecla),
            Self::Respuesta(r) => r.tecla(tecla),
            Self::Escritorios(e) => e.tecla(tecla),
            Self::Proyeccion(p) => p.tecla(tecla),
            Self::ColorCarpeta(c) => c.tecla(tecla),
            Self::Dialogo(d) => d.tecla(tecla),
            Self::Compartir(c) => c.tecla(tecla),
            Self::Polkit(p) => p.tecla(tecla),
            Self::Acceso(a) => a.tecla(tecla),
            Self::ElegirApp(e) => e.tecla(tecla),
            Self::Usuarios(u) => u.tecla(tecla),
            Self::Privacidad(p) => p.tecla(tecla),
        }
    }

    /// La respuesta que hay que mandar si esto se cierra sin contestarlo.
    ///
    /// Solo el permiso de compartir pantalla la tiene: hay alguien bloqueado al
    /// otro lado del portal, y un clic fuera de la tarjeta tiene que llegarle
    /// como una negativa y no como silencio.
    // 0.1.0
    pub fn respuesta_pendiente(&self) -> Option<Accion> {
        match self {
            Self::Compartir(c) => Some(c.denegar()),
            Self::Polkit(p) => Some(p.cancelar()),
            Self::Acceso(a) => Some(a.denegar()),
            Self::ElegirApp(e) => Some(e.cancelar()),
            _ => None,
        }
    }

    // 0.1.0
    pub fn miniaturas_escritorios(&self) -> Vec<iced_core::Rectangle> {
        match self {
            Self::Escritorios(e) => e.miniaturas(),
            _ => Vec::new(),
        }
    }

    // 0.1.0
    pub fn actualizar_escritorios(&mut self, activo: usize, nombres: Vec<String>) -> bool {
        match self {
            Self::Escritorios(e) => e.actualizar(activo, nombres),
            _ => false,
        }
    }

    pub fn actualizar_portapapeles(&mut self, elementos: Vec<ElementoPortapapeles>) -> bool {
        match self {
            Self::Portapapeles(p) => {
                p.actualizar(elementos);
                true
            }
            _ => false,
        }
    }
}

pub(super) fn pasos_rueda(acum: &mut f32, dy: f32, dedos: bool) -> i32 {
    if !dy.is_finite() || dy == 0.0 {
        return 0;
    }
    if !dedos {
        *acum = 0.0;
        return if dy < 0.0 { 1 } else { -1 };
    }
    if (*acum > 0.0 && dy < 0.0) || (*acum < 0.0 && dy > 0.0) {
        *acum = 0.0;
    }
    *acum += dy;
    const UMBRAL: f32 = 24.0;
    let ticks = (*acum / UMBRAL).trunc() as i32;
    if ticks != 0 {
        *acum -= ticks as f32 * UMBRAL;
    }
    -ticks
}

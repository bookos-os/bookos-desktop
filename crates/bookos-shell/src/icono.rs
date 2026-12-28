//! Encontrar y cargar los iconos de las aplicaciones.
//!
//! Lo comparten el dock y el launchpad. La búsqueda es la de freedesktop hecha
//! a mano —producto de directorios por temas por tamaños por categorías— y por
//! eso **no es gratis**: unos cientos de `stat` por icono que no existe. El
//! dock resuelve cinco al arrancar y no se nota; el launchpad tiene que
//! resolver los de la página que se está viendo y no los de las trescientas
//! aplicaciones que hay instaladas.

use std::path::{Path, PathBuf};

use iced_widget::{image as iced_image, svg};

/// Un icono ya cargado, listo para dibujar. Clonarlo es barato —los `Handle` de iced son punteros
/// contados— y además **conserva el identificador**, que es lo que permite a
/// iced reutilizar el rasterizado. Ver [`CACHE`].
#[derive(Clone)]
pub enum Icono {
    Svg(svg::Handle),
    Raster(iced_image::Handle),
}

/// Construye un icono raster desde píxeles RGBA contiguos (`image-data` de
/// notificaciones, por ejemplo). Devuelve `None` si el tamaño es cero o los
/// bytes no cuadran con `ancho × alto × 4`.
// añadido en la 0.2.4
pub fn desde_rgba(ancho: u32, alto: u32, rgba: Vec<u8>) -> Option<Icono> {
    if ancho == 0 || alto == 0 {
        return None;
    }
    let esperado = (ancho as usize)
        .checked_mul(alto as usize)?
        .checked_mul(4)?;
    if rgba.len() != esperado {
        return None;
    }
    Some(Icono::Raster(iced_image::Handle::from_rgba(
        ancho, alto, rgba,
    )))
}

/// Devuelve `(ancho, alto, bytes_rgba)` si el icono es un mapa de bits en memoria.
pub fn rgba_de(icono: &Icono) -> Option<(u32, u32, &[u8])> {
    match icono {
        Icono::Raster(iced_image::Handle::Rgba {
            width,
            height,
            pixels,
            ..
        }) if *width > 0 && *height > 0 => Some((*width, *height, pixels.as_ref())),
        _ => None,
    }
}

/// El icono como elemento, al tamaño y con el color que se le pidan.
///
/// Son SVG, que resvg rasteriza al tamaño que se le pida: por eso da igual que
/// el fichero esté en la carpeta de 16 o en la de 32.
///
/// Los iconos de estado son monocromos y su color va dentro del fichero, así
/// que dependen de qué variante del tema esté instalada. Tiñéndolos aquí el
/// panel manda sobre el tema de iconos y no al revés — que es lo que hace falta
/// para que un icono siga al color del texto cuando la batería se pone en rojo.
/// Los de aplicación **no** se tiñen: convertir el zorro de Firefox en una
/// silueta blanca no es lo que nadie quiere.
// 0.1.0
pub fn ver_teñido(
    icono: &Icono,
    px: f32,
    color: Option<iced_core::Color>,
) -> crate::view::PanelElement<'_> {
    use iced_core::Length;
    use iced_widget::{image as iced_image, svg};
    match icono {
        Icono::Svg(handle) => svg(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .style(move |_theme, _status| svg::Style { color })
            .into(),
        Icono::Raster(handle) => iced_image(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .into(),
    }
}

/// Como [`ver_teñido`], pero sin atar el resultado al icono.
///
/// Hace falta donde el icono es temporal —los menús lo piden a [`propio`] al
/// dibujar cada fila— y `ver_teñido` no vale porque su firma lo ata al préstamo
/// aunque por dentro solo clone el `Handle`, que es lo único que el elemento
/// necesita de verdad.
// 0.1.0
pub fn ver_teñido_propio(
    icono: &Icono,
    px: f32,
    color: iced_core::Color,
) -> crate::view::PanelElement<'static> {
    use iced_core::Length;
    match icono {
        Icono::Svg(handle) => svg(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .style(move |_theme, _status| svg::Style { color: Some(color) })
            .into(),
        Icono::Raster(handle) => iced_image(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .into(),
    }
}

/// Como [`ver_teñido`], con opacidad: lo que necesita un icono a medio cruzar.
// 0.1.0
pub fn ver_escalado(
    icono: &Icono,
    px: f32,
    opacidad: f32,
    color: iced_core::Color,
) -> crate::view::PanelElement<'static> {
    use iced_core::Length;
    match icono {
        Icono::Svg(handle) => svg(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .opacity(opacidad)
            .style(move |_theme, _status| svg::Style { color: Some(color) })
            .into(),
        Icono::Raster(handle) => iced_image(handle.clone())
            .width(Length::Fixed(px))
            .height(Length::Fixed(px))
            .opacity(opacidad)
            .into(),
    }
}

/// Un icono a partir de un SVG construido en memoria.
///
/// Lo usan los widgets que se dibujan solos —la batería— en vez de tirar del
/// tema: el pictograma cambia de relleno y de color con el estado, y un tema de
/// iconos solo tiene escalones fijos.
// 0.1.0
pub fn desde_svg(svg: &str) -> Icono {
    Icono::Svg(svg::Handle::from_memory(svg.as_bytes().to_vec()))
}

/// El icono a un tamaño que no tiene por qué ser cuadrado, y sin teñir: lo que
/// necesita un pictograma que ya trae sus colores dentro.
// 0.1.0
pub fn ver(icono: &Icono, ancho: f32, alto: f32) -> crate::view::PanelElement<'_> {
    ver_propio(icono.clone(), ancho, alto)
}

pub fn ver_propio<'a>(icono: Icono, ancho: f32, alto: f32) -> crate::view::PanelElement<'a> {
    use iced_core::Length;
    match icono {
        Icono::Svg(handle) => svg(handle)
            .width(Length::Fixed(ancho))
            .height(Length::Fixed(alto))
            .into(),
        Icono::Raster(handle) => iced_image(handle)
            .width(Length::Fixed(ancho))
            .height(Length::Fixed(alto))
            .into(),
    }
}

/// ¿Es la campana genérica? Si la app no manda icono, la cola deja la de
/// `propio("notificaciones")`, que es de trazo blanco y solo se ve sobre fondo
/// oscuro: quien la pinte tiene que teñirla con la tinta del tema.
// modificado en la 0.2.4 -- sale de la tarjeta de notificaciones: los avisos
// flotantes y el bloqueo la pintaban blanca en claro.
pub(crate) fn es_campana(icono: &Icono) -> bool {
    match (icono, propio("notificaciones")) {
        (Icono::Svg(a), Some(Icono::Svg(b))) => a.id() == b.id(),
        _ => false,
    }
}

/// Los iconos propios de BookOS, incrustados en el binario.
///
/// Salen de `Icons/propio` (reglas en su `ESPECIFICACION.md`). Van dentro del binario por lo mismo que el logo:
/// el panel no puede quedarse sin sus propios iconos porque falte un paquete.
///
/// El color va a `#ffffff` dentro del fichero y lo tiñe [`ver_teñido`]. Con
/// `currentColor` el icono saldría sin pintar: usvg no lo resuelve sin un
/// contexto de estilo que aquí no hay.
const PROPIOS: &[(&str, &[u8])] = &[
    // Las teclas especiales del teclado en pantalla. SVG y no ⇧ ⌫ ⏎ en texto:
    // esos glifos no están en todas las fuentes y caían a otra de otro peso.
    ("mayus", include_bytes!("../assets/iconos/mayus.svg")),
    (
        "bloq-mayusculas",
        include_bytes!("../assets/iconos/bloq-mayusculas.svg"),
    ),
    (
        "chevron-arriba",
        include_bytes!("../assets/iconos/chevron-arriba.svg"),
    ),
    (
        "wifi-apagado",
        include_bytes!("../assets/iconos/wifi-apagado.svg"),
    ),
    (
        "mayus-fija",
        include_bytes!("../assets/iconos/mayus-fija.svg"),
    ),
    ("borrar", include_bytes!("../assets/iconos/borrar.svg")),
    ("intro", include_bytes!("../assets/iconos/intro.svg")),
    // Los modificadores de los atajos del menú, dibujados como en macOS. Por
    // lo mismo que las teclas de arriba: ⌘ ⌃ ⌥ ⌦ no están en la fuente del
    // shell y salían de otra, de otro tamaño.
    // añadido en la 0.2.0
    (
        "tecla-cmd",
        include_bytes!("../assets/iconos/tecla-cmd.svg"),
    ),
    (
        "tecla-ctrl",
        include_bytes!("../assets/iconos/tecla-ctrl.svg"),
    ),
    (
        "tecla-alt",
        include_bytes!("../assets/iconos/tecla-alt.svg"),
    ),
    (
        "tecla-supr",
        include_bytes!("../assets/iconos/tecla-supr.svg"),
    ),
    (
        "chevron-abajo",
        include_bytes!("../assets/iconos/chevron-abajo.svg"),
    ),
    (
        "volumen-silencio",
        include_bytes!("../assets/iconos/volumen-silencio.svg"),
    ),
    (
        "volumen-bajo",
        include_bytes!("../assets/iconos/volumen-bajo.svg"),
    ),
    (
        "volumen-medio",
        include_bytes!("../assets/iconos/volumen-medio.svg"),
    ),
    (
        "volumen-alto",
        include_bytes!("../assets/iconos/volumen-alto.svg"),
    ),
    ("micro", include_bytes!("../assets/iconos/micro.svg")),
    // --- Del juego propio (`Icons/propio`) -------------------------------
    // Sustituyen a los de trazo de heroicons: el escritorio
    // y sus aplicaciones enseñan así el mismo icono para la misma cosa.
    (
        "bateria-0",
        include_bytes!("../assets/iconos/bateria-0.svg"),
    ),
    (
        "bateria-50",
        include_bytes!("../assets/iconos/bateria-50.svg"),
    ),
    (
        "bateria-100",
        include_bytes!("../assets/iconos/bateria-100.svg"),
    ),
    (
        "bateria-carga",
        include_bytes!("../assets/iconos/bateria-carga.svg"),
    ),
    (
        "bateria-propia-0",
        include_bytes!("../assets/iconos/bateria-propia-0.svg"),
    ),
    (
        "bateria-propia-50",
        include_bytes!("../assets/iconos/bateria-propia-50.svg"),
    ),
    (
        "bateria-propia-100",
        include_bytes!("../assets/iconos/bateria-propia-100.svg"),
    ),
    (
        "bateria-propia-carga",
        include_bytes!("../assets/iconos/bateria-propia-carga.svg"),
    ),
    (
        "flecha-derecha",
        include_bytes!("../assets/iconos/flecha-derecha.svg"),
    ),
    ("huella", include_bytes!("../assets/iconos/huella.svg")),
    ("rayo", include_bytes!("../assets/iconos/rayo.svg")),
    ("wifi", include_bytes!("../assets/iconos/wifi.svg")),
    ("cable", include_bytes!("../assets/iconos/cable.svg")),
    ("sin-red", include_bytes!("../assets/iconos/sin-red.svg")),
    (
        "notificaciones",
        include_bytes!("../assets/iconos/notificaciones.svg"),
    ),
    (
        "notificaciones-aviso",
        include_bytes!("../assets/iconos/notificaciones-aviso.svg"),
    ),
    ("control", include_bytes!("../assets/iconos/control.svg")),
    ("brillo", include_bytes!("../assets/iconos/brillo.svg")),
    (
        "brillo-auto",
        include_bytes!("../assets/iconos/brillo-auto.svg"),
    ),
    // El sol del panel con el automático puesto: la «A» en lugar del núcleo.
    (
        "brillo-automatico",
        include_bytes!("../assets/iconos/brillo-automatico.svg"),
    ),
    // Los dos del buscador: la lupa del campo y la terminal de un comando.
    ("buscar", include_bytes!("../assets/iconos/buscar.svg")),
    ("terminal", include_bytes!("../assets/iconos/terminal.svg")),
    ("teclado", include_bytes!("../assets/iconos/teclado.svg")),
    ("touchpad", include_bytes!("../assets/iconos/touchpad.svg")),
    ("camara", include_bytes!("../assets/iconos/camara.svg")),
    // La barra de capturas. Antes eran caracteres sin fuente en la ISO.
    (
        "seleccion",
        include_bytes!("../assets/iconos/seleccion.svg"),
    ),
    ("copiar", include_bytes!("../assets/iconos/copiar.svg")),
    ("guardar", include_bytes!("../assets/iconos/guardar.svg")),
    ("cursor", include_bytes!("../assets/iconos/cursor.svg")),
    ("reloj", include_bytes!("../assets/iconos/reloj.svg")),
    (
        "emoji-clock",
        include_bytes!("../assets/iconos/emoji-clock.svg"),
    ),
    (
        "vista-anadir",
        include_bytes!("../assets/iconos/vista-anadir.svg"),
    ),
    // La raya que se pone encima de un icono para decir «apagado». Va aparte y
    // no dibujada dentro de cada uno porque el OSD la tiñe de rojo mientras el
    // icono va del color del texto, y un SVG solo admite un tinte.
    ("tachado", include_bytes!("../assets/iconos/tachado.svg")),
    // El logo del sistema, que es lo que abre: el cajón de todo. Va sin teñir
    // —tiene su propia paleta— y por eso el dock lo trata como un icono de
    // aplicación y no como uno de estado.
    (
        "launchpad",
        include_bytes!("../assets/iconos/launchpad.svg"),
    ),
    // El cohete, que es el que lleva el dock de serie. El logo de arriba sigue
    // disponible con `dock = launchpad:Aplicaciones:launchpad, ...`
    (
        "launchpad-cohete",
        include_bytes!("../assets/iconos/launchpad-cohete.svg"),
    ),
    (
        "bluetooth",
        include_bytes!("../assets/iconos/bluetooth.svg"),
    ),
    (
        "bluetooth-apagado",
        include_bytes!("../assets/iconos/bluetooth-apagado.svg"),
    ),
    (
        "bluetooth-conectado",
        include_bytes!("../assets/iconos/bluetooth-conectado.svg"),
    ),
    (
        "micro-silencio",
        include_bytes!("../assets/iconos/micro-silencio.svg"),
    ),
    // --- Los de los menús ------------------------------------------------
    // Los cinco del clic derecho del escritorio.
    (
        "carpeta-nueva",
        include_bytes!("../assets/iconos/carpeta-nueva.svg"),
    ),
    ("fondo", include_bytes!("../assets/iconos/fondo.svg")),
    ("pantalla", include_bytes!("../assets/iconos/pantalla.svg")),
    ("monitor", include_bytes!("../assets/iconos/monitor.svg")),
    // añadido en la 0.2.3 -- los del menú contextual nuevo y sus diálogos.
    (
        "informacion",
        include_bytes!("../assets/iconos/informacion.svg"),
    ),
    (
        "comprimir",
        include_bytes!("../assets/iconos/comprimir.svg"),
    ),
    ("enlace", include_bytes!("../assets/iconos/enlace.svg")),
    ("pegar", include_bytes!("../assets/iconos/pegar.svg")),
    ("ordenar", include_bytes!("../assets/iconos/ordenar.svg")),
    ("rejilla", include_bytes!("../assets/iconos/rejilla.svg")),
    ("ventana", include_bytes!("../assets/iconos/ventana.svg")),
    (
        "documento",
        include_bytes!("../assets/iconos/documento.svg"),
    ),
    ("carpeta", include_bytes!("../assets/iconos/carpeta.svg")),
    ("mas", include_bytes!("../assets/iconos/mas.svg")),
    (
        "enlace-flecha",
        include_bytes!("../assets/iconos/enlace-flecha.svg"),
    ),
    // El «!» de la marca de acceso roto: el trazo de exclamation-circle sin
    // el círculo, que ya lo pone la propia marca.
    ("aviso", include_bytes!("../assets/iconos/aviso.svg")),
    (
        "brillo-bajo",
        include_bytes!("../assets/iconos/brillo-bajo.svg"),
    ),
    (
        "brillo-medio",
        include_bytes!("../assets/iconos/brillo-medio.svg"),
    ),
    (
        "wifi-senal-1",
        include_bytes!("../assets/iconos/wifi-senal-1.svg"),
    ),
    (
        "wifi-senal-2",
        include_bytes!("../assets/iconos/wifi-senal-2.svg"),
    ),
    ("papelera", include_bytes!("../assets/iconos/papelera.svg")),
    ("abrir", include_bytes!("../assets/iconos/abrir.svg")),
    ("acerca", include_bytes!("../assets/iconos/acerca.svg")),
    (
        "preferencias",
        include_bytes!("../assets/iconos/preferencias.svg"),
    ),
    (
        "apariencia",
        include_bytes!("../assets/iconos/apariencia.svg"),
    ),
    ("tienda", include_bytes!("../assets/iconos/tienda.svg")),
    ("dormir", include_bytes!("../assets/iconos/dormir.svg")),
    ("hibernar", include_bytes!("../assets/iconos/hibernar.svg")),
    (
        "reiniciar",
        include_bytes!("../assets/iconos/reiniciar.svg"),
    ),
    ("apagar", include_bytes!("../assets/iconos/apagar.svg")),
    ("bloquear", include_bytes!("../assets/iconos/bloquear.svg")),
    ("salir", include_bytes!("../assets/iconos/salir.svg")),
    ("usuarios", include_bytes!("../assets/iconos/usuarios.svg")),
    (
        "usuario-simple",
        include_bytes!("../assets/iconos/usuario-simple.svg"),
    ),
    (
        "usuario-simple-mas",
        include_bytes!("../assets/iconos/usuario-simple-mas.svg"),
    ),
    ("foto", include_bytes!("../assets/iconos/foto.svg")),
    ("video", include_bytes!("../assets/iconos/video.svg")),
    (
        "ventana-nueva",
        include_bytes!("../assets/iconos/ventana-nueva.svg"),
    ),
    ("fijar", include_bytes!("../assets/iconos/fijar.svg")),
    // añadido en la 0.2.0 -- el marcador macizo para lo que ya está en el dock.
    (
        "fijar-anclado",
        include_bytes!("../assets/iconos/fijar-anclado.svg"),
    ),
    ("cerrar", include_bytes!("../assets/iconos/cerrar.svg")),
    ("ojo", include_bytes!("../assets/iconos/ojo.svg")),
    (
        "ojo-tachado",
        include_bytes!("../assets/iconos/ojo-tachado.svg"),
    ),
    // --- Los del centro de control ---------------------------------------
    ("avion", include_bytes!("../assets/iconos/avion.svg")),
    // --- Los perfiles de energía -----------------------------------------
    // El rayo tachado, la balanza y el cohete: en la tarjeta de energía cada
    // perfil se reconoce por su dibujo y no solo por el color, que a un
    // daltónico le deja tres puntos iguales.
    (
        "perfil-ahorro",
        include_bytes!("../assets/iconos/perfil-ahorro.svg"),
    ),
    (
        "perfil-equilibrado",
        include_bytes!("../assets/iconos/perfil-equilibrado.svg"),
    ),
    (
        "perfil-rendimiento",
        include_bytes!("../assets/iconos/perfil-rendimiento.svg"),
    ),
    ("cpu", include_bytes!("../assets/iconos/cpu.svg")),
    ("ahorro", include_bytes!("../assets/iconos/ahorro.svg")),
    ("mantener", include_bytes!("../assets/iconos/mantener.svg")),
    ("noche", include_bytes!("../assets/iconos/noche.svg")),
    (
        "compartir",
        include_bytes!("../assets/iconos/compartir.svg"),
    ),
    ("captura", include_bytes!("../assets/iconos/captura.svg")),
    ("editar", include_bytes!("../assets/iconos/editar.svg")),
    ("musica", include_bytes!("../assets/iconos/musica.svg")),
    ("anterior", include_bytes!("../assets/iconos/anterior.svg")),
    (
        "siguiente",
        include_bytes!("../assets/iconos/siguiente.svg"),
    ),
    (
        "reproducir",
        include_bytes!("../assets/iconos/reproducir.svg"),
    ),
    ("pausa", include_bytes!("../assets/iconos/pausa.svg")),
    // Los dos del emergente de energía: la marca del perfil elegido y la
    // flecha del pie que lleva a los ajustes. Son `16/solid` y no `24/outline`
    // porque a 14 px un trazo de 1,5 se ve gris en vez de nítido.
    (
        "comprobado",
        include_bytes!("../assets/iconos/comprobado.svg"),
    ),
    (
        "chevron-derecha",
        include_bytes!("../assets/iconos/chevron-derecha.svg"),
    ),
    (
        "chevron-izquierda",
        include_bytes!("../assets/iconos/chevron-izquierda.svg"),
    ),
    // 0.2.4 -- capas de los iconos del panel (estilo de la batería); cada widget
    // anima la opacidad de cada capa por separado. Ver `widget::Capas`.
    (
        "panel/altavoz",
        include_bytes!("../assets/iconos/panel/altavoz.svg"),
    ),
    (
        "panel/bluetooth",
        include_bytes!("../assets/iconos/panel/bluetooth.svg"),
    ),
    (
        "panel/bluetooth-enlace",
        include_bytes!("../assets/iconos/panel/bluetooth-enlace.svg"),
    ),
    (
        "panel/cable",
        include_bytes!("../assets/iconos/panel/cable.svg"),
    ),
    (
        "panel/campana",
        include_bytes!("../assets/iconos/panel/campana.svg"),
    ),
    (
        "panel/control",
        include_bytes!("../assets/iconos/panel/control.svg"),
    ),
    (
        "panel/onda-1",
        include_bytes!("../assets/iconos/panel/onda-1.svg"),
    ),
    (
        "panel/onda-2",
        include_bytes!("../assets/iconos/panel/onda-2.svg"),
    ),
    (
        "panel/onda-3",
        include_bytes!("../assets/iconos/panel/onda-3.svg"),
    ),
    (
        "panel/rayos",
        include_bytes!("../assets/iconos/panel/rayos.svg"),
    ),
    (
        "panel/silencio",
        include_bytes!("../assets/iconos/panel/silencio.svg"),
    ),
    (
        "panel/sol",
        include_bytes!("../assets/iconos/panel/sol.svg"),
    ),
    (
        "panel/sol-auto",
        include_bytes!("../assets/iconos/panel/sol-auto.svg"),
    ),
    (
        "panel/tachado",
        include_bytes!("../assets/iconos/panel/tachado.svg"),
    ),
    (
        "panel/usuario",
        include_bytes!("../assets/iconos/panel/usuario.svg"),
    ),
    (
        "panel/wifi-arco-1",
        include_bytes!("../assets/iconos/panel/wifi-arco-1.svg"),
    ),
    (
        "panel/wifi-arco-2",
        include_bytes!("../assets/iconos/panel/wifi-arco-2.svg"),
    ),
    (
        "panel/wifi-arco-3",
        include_bytes!("../assets/iconos/panel/wifi-arco-3.svg"),
    ),
    (
        "panel/chip-patas",
        include_bytes!("../assets/iconos/panel/chip-patas.svg"),
    ),
    (
        "panel/chip",
        include_bytes!("../assets/iconos/panel/chip.svg"),
    ),
    (
        "panel/chip-1",
        include_bytes!("../assets/iconos/panel/chip-1.svg"),
    ),
    (
        "panel/chip-2",
        include_bytes!("../assets/iconos/panel/chip-2.svg"),
    ),
    (
        "panel/chip-3",
        include_bytes!("../assets/iconos/panel/chip-3.svg"),
    ),
    (
        "panel/chip-4",
        include_bytes!("../assets/iconos/panel/chip-4.svg"),
    ),
    (
        "panel/rayo",
        include_bytes!("../assets/iconos/panel/rayo.svg"),
    ),
    (
        "panel/rayo-1",
        include_bytes!("../assets/iconos/panel/rayo-1.svg"),
    ),
    (
        "panel/rayo-2",
        include_bytes!("../assets/iconos/panel/rayo-2.svg"),
    ),
    (
        "panel/rayo-3",
        include_bytes!("../assets/iconos/panel/rayo-3.svg"),
    ),
    (
        "panel/rayo-4",
        include_bytes!("../assets/iconos/panel/rayo-4.svg"),
    ),
    (
        "panel/flecha-baja",
        include_bytes!("../assets/iconos/panel/flecha-baja.svg"),
    ),
    (
        "panel/flecha-sube",
        include_bytes!("../assets/iconos/panel/flecha-sube.svg"),
    ),
    (
        "panel/wifi-punto",
        include_bytes!("../assets/iconos/panel/wifi-punto.svg"),
    ),
];

/// Las variantes macizas que usa el centro de control: Heroicons 2.1.5
/// `24/solid` de BookOS-HIG donde hay equivalente. Los propios se rellenan a
/// partir de ellos —el altavoz de `speaker-wave` sin ondas, el wifi tachado con
/// una máscara, el sol automático con la «A» calada en el disco— y el
/// Bluetooth, que es solo trazo, va más grueso. El avión ya era macizo y no
/// está.
///
/// Van aparte y no en lugar de los de contorno porque los nombres los comparten
/// la barra, el OSD y los menús, que siguen con trazo. La segunda columna es la
/// clave de la caché: estática, para no montar una cadena en cada fotograma.
const SOLIDOS: &[(&str, &str, &[u8])] = &[
    (
        "ahorro",
        "solido/ahorro",
        include_bytes!("../assets/iconos/solido/ahorro.svg"),
    ),
    (
        "anterior",
        "solido/anterior",
        include_bytes!("../assets/iconos/solido/anterior.svg"),
    ),
    (
        "apagar",
        "solido/apagar",
        include_bytes!("../assets/iconos/solido/apagar.svg"),
    ),
    (
        "bloquear",
        "solido/bloquear",
        include_bytes!("../assets/iconos/solido/bloquear.svg"),
    ),
    (
        "bluetooth",
        "solido/bluetooth",
        include_bytes!("../assets/iconos/solido/bluetooth.svg"),
    ),
    (
        "bluetooth-apagado",
        "solido/bluetooth-apagado",
        include_bytes!("../assets/iconos/solido/bluetooth-apagado.svg"),
    ),
    (
        "brillo",
        "solido/brillo",
        include_bytes!("../assets/iconos/solido/brillo.svg"),
    ),
    (
        "brillo-automatico",
        "solido/brillo-automatico",
        include_bytes!("../assets/iconos/solido/brillo-automatico.svg"),
    ),
    (
        "captura",
        "solido/captura",
        include_bytes!("../assets/iconos/solido/captura.svg"),
    ),
    (
        "compartir",
        "solido/compartir",
        include_bytes!("../assets/iconos/solido/compartir.svg"),
    ),
    (
        "mantener",
        "solido/mantener",
        include_bytes!("../assets/iconos/solido/mantener.svg"),
    ),
    (
        "micro",
        "solido/micro",
        include_bytes!("../assets/iconos/solido/micro.svg"),
    ),
    (
        "micro-silencio",
        "solido/micro-silencio",
        include_bytes!("../assets/iconos/solido/micro-silencio.svg"),
    ),
    (
        "musica",
        "solido/musica",
        include_bytes!("../assets/iconos/solido/musica.svg"),
    ),
    (
        "noche",
        "solido/noche",
        include_bytes!("../assets/iconos/solido/noche.svg"),
    ),
    (
        "oscuro",
        "solido/oscuro",
        include_bytes!("../assets/iconos/solido/oscuro.svg"),
    ),
    (
        "aleatorio",
        "solido/aleatorio",
        include_bytes!("../assets/iconos/solido/aleatorio.svg"),
    ),
    (
        "repetir",
        "solido/repetir",
        include_bytes!("../assets/iconos/solido/repetir.svg"),
    ),
    (
        "destello",
        "solido/destello",
        include_bytes!("../assets/iconos/solido/destello.svg"),
    ),
    (
        "auriculares",
        "solido/auriculares",
        include_bytes!("../assets/iconos/solido/auriculares.svg"),
    ),
    // añadido en la 0.2.2 -- salidas de audio en lo que suena en grande
    (
        "buds",
        "solido/buds",
        include_bytes!("../assets/iconos/solido/buds.svg"),
    ),
    (
        "casco",
        "solido/casco",
        include_bytes!("../assets/iconos/solido/casco.svg"),
    ),
    (
        "corazon",
        "solido/corazon",
        include_bytes!("../assets/iconos/solido/corazon.svg"),
    ),
    (
        "corazon-lleno",
        "solido/corazon-lleno",
        include_bytes!("../assets/iconos/solido/corazon-lleno.svg"),
    ),
    (
        "movil",
        "solido/movil",
        include_bytes!("../assets/iconos/solido/movil.svg"),
    ),
    (
        "raton",
        "solido/raton",
        include_bytes!("../assets/iconos/solido/raton.svg"),
    ),
    (
        "wifi-1",
        "solido/wifi-1",
        include_bytes!("../assets/iconos/solido/wifi-1.svg"),
    ),
    (
        "wifi-2",
        "solido/wifi-2",
        include_bytes!("../assets/iconos/solido/wifi-2.svg"),
    ),
    (
        "notificaciones",
        "solido/notificaciones",
        include_bytes!("../assets/iconos/solido/notificaciones.svg"),
    ),
    (
        "pausa",
        "solido/pausa",
        include_bytes!("../assets/iconos/solido/pausa.svg"),
    ),
    (
        "preferencias",
        "solido/preferencias",
        include_bytes!("../assets/iconos/solido/preferencias.svg"),
    ),
    (
        "reproducir",
        "solido/reproducir",
        include_bytes!("../assets/iconos/solido/reproducir.svg"),
    ),
    (
        "siguiente",
        "solido/siguiente",
        include_bytes!("../assets/iconos/solido/siguiente.svg"),
    ),
    (
        "sin-red",
        "solido/sin-red",
        include_bytes!("../assets/iconos/solido/sin-red.svg"),
    ),
    (
        "volumen-alto",
        "solido/volumen-alto",
        include_bytes!("../assets/iconos/solido/volumen-alto.svg"),
    ),
    (
        "volumen-bajo",
        "solido/volumen-bajo",
        include_bytes!("../assets/iconos/solido/volumen-bajo.svg"),
    ),
    (
        "volumen-medio",
        "solido/volumen-medio",
        include_bytes!("../assets/iconos/solido/volumen-medio.svg"),
    ),
    (
        "volumen-silencio",
        "solido/volumen-silencio",
        include_bytes!("../assets/iconos/solido/volumen-silencio.svg"),
    ),
    (
        "wifi",
        "solido/wifi",
        include_bytes!("../assets/iconos/solido/wifi.svg"),
    ),
];

/// Un icono propio por su nombre. `None` si no existe, que solo puede pasar por
/// una errata al escribirlo.
///
/// `escritorio-N` no está en la tabla: se dibuja al vuelo con el número dentro,
/// que es lo único que lo distingue del anterior. Ver [`escritorio`].
/// Conservar el handle evita volver a construirlo y calcular el hash de sus
/// bytes para cada fotograma. Tiny-skia reutiliza el raster por identificador,
/// tamaño físico y tinte.
// 0.1.0
pub fn propio(nombre: &str) -> Option<Icono> {
    con_cache(nombre, || propio_sin_cache(nombre))
}

/// La variante maciza de [`propio`], o el de siempre si no la tiene. Ver
/// [`SOLIDOS`].
// 0.1.1
pub fn propio_solido(nombre: &str) -> Option<Icono> {
    match SOLIDOS.iter().find(|(n, _, _)| *n == nombre) {
        Some((_, clave, bytes)) => {
            con_cache(clave, || Some(Icono::Svg(svg::Handle::from_memory(*bytes))))
        }
        None => propio(nombre),
    }
}

/// El color de Temas en Ajustes. Lo llevan también los modos de tema, aunque
/// su dibujo sea el sol o la luna: el color dice la categoría, no el glifo.
pub const COLOR_TEMAS: &str = "#FF687F";

/// Un glifo propio como [`insignia_con`], con el color de su página en Ajustes
/// (los `assets/*.svg` de BookOS-Settings). Una sola tabla para el buscador,
/// el bloqueo y el greeter: la misma acción tiene que verse igual en los tres.
// añadido en la 0.2.0
pub fn insignia(nombre: &str) -> Option<Icono> {
    let color = match nombre {
        // Conexiones, aplicaciones y actualizaciones.
        "wifi" | "red" | "sin-red" | "bluetooth" | "launchpad" | "reiniciar"
        | "perfil-equilibrado" | "monitor" => "#2F75FF",
        // Batería y accesibilidad.
        "bateria-0"
        | "bateria-50"
        | "bateria-100"
        | "bateria-carga"
        | "bateria-propia-0"
        | "bateria-propia-50"
        | "bateria-propia-100"
        | "bateria-propia-carga"
        | "ojo"
        | "mantener"
        | "perfil-ahorro" => "#86C100",
        "brillo" | "pantalla" => "#AFDD00",
        "notificaciones" | "emoji-clock" | "noche" | "salir" | "perfil-rendimiento" => "#FF9421",
        "apariencia" | "fondo" | "apagar" => COLOR_TEMAS,
        // Sonido, teclado, touchpad y seguridad.
        "volumen-alto" | "teclado" | "touchpad" | "control" | "captura" | "dormir" => "#947CFF",
        "bloquear" => "#3B80EE",
        // Acerca de y General; también lo que no tiene categoría.
        _ => "#665E85",
    };
    insignia_con(nombre, color)
}

/// Un glifo propio como icono de app de BookOS (Sistema A del HIG): cuadrado
/// redondeado del color de su categoría y el glifo en blanco encima. La
/// variante maciza si la hay: a 30 px el trazo de 1,5 de los de contorno se
/// pierde dentro del color.
///
/// Es para ponerlo junto a iconos de aplicación —el buscador—, donde un glifo
/// suelto teñido parecía de otro sistema.
// añadido en la 0.2.0
pub fn insignia_con(nombre: &str, color: &str) -> Option<Icono> {
    let clave = format!("insignia/{nombre}/{color}");
    con_cache(&clave, || {
        svg_insignia(nombre, color).map(|svg| desde_svg(&svg))
    })
}

// modificado en la 0.2.0 -- aparte de `insignia_con` para poder probar que el SVG se lee.
// modified 0.2.4 -- un comentario inicial o un salto de línea desplazaba el glifo de Lucide
fn svg_insignia(nombre: &str, color: &str) -> Option<String> {
    let bytes = SOLIDOS
        .iter()
        .find(|(n, _, _)| *n == nombre)
        .map(|(_, _, b)| *b)
        .or_else(|| PROPIOS.iter().find(|(n, _)| *n == nombre).map(|(_, b)| *b))?;
    let glifo = std::str::from_utf8(bytes)
        .ok()?
        .replace("currentColor", "#ffffff");
    let inicio = glifo.find("<svg")? + "<svg".len();
    let glifo = &glifo[inicio..];
    // El glifo entra como `<svg>` anidado con su propio viewBox: así no hay que
    // reescalar sus trazados. Ocupa el 56 %, la proporción de los iconos de
    // `Apps-Icons`. Su `width`/`height` se quitan antes de poner los nuestros:
    // el logo del launchpad, exportado de Figma, los trae, y un atributo
    // repetido es XML inválido —resvg no pintaba nada y el buscador lo
    // enseñaba sin icono—.
    let fin = glifo.find('>')?;
    let mut raiz = glifo[..fin].to_string();
    for atributo in ["width=\"", "height=\""] {
        if let Some((i, _)) = raiz
            .match_indices(atributo)
            .find(|&(i, _)| i > 0 && raiz.as_bytes()[i - 1].is_ascii_whitespace())
        {
            let valor = i + atributo.len();
            let cierre = valor + raiz[valor..].find('"')? + 1;
            raiz.replace_range(i..cierre, "");
        }
    }
    let glifo = format!(
        r#"<svg x="112" y="112" width="288" height="288"{raiz}{}"#,
        &glifo[fin..]
    )
    // El trazo sube de 1,5 a 2, el peso que pide el HIG.
    .replace(r#"stroke-width="1.5""#, r#"stroke-width="2""#);
    Some(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><rect width="512" height="512" rx="120" fill="{color}"/>{glifo}</svg>"#
    ))
}

/// Resuelve únicamente el catálogo de BookOS sin tocar la caché compartida.
/// `cargar` lo necesita para poder completar después la búsqueda en los temas
/// del sistema antes de decidir si guarda un `None` definitivo.
// 0.1.0
fn propio_sin_cache(nombre: &str) -> Option<Icono> {
    if let Some(n) = nombre.strip_prefix("escritorio-") {
        return n.parse().ok().map(escritorio);
    }
    PROPIOS
        .iter()
        .find(|(n, _)| *n == nombre)
        .map(|(_, bytes)| Icono::Svg(svg::Handle::from_memory(*bytes)))
}

/// Caché aparte para los pictogramas propios incrustados (`PROPIOS`, `SOLIDOS`,
/// `insignia`): no dependen del tema de iconos del sistema. Conservar su handle
/// al recargar el tema evita repetir búsquedas y reconstruir las insignias.
// added 0.2.3
static CACHE_PROPIOS: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, Option<Icono>>>,
> = std::sync::OnceLock::new();

/// Lo que ya hubiera guardado con esa clave, o lo que devuelva `construir`.
// 0.1.0
// modified 0.2.3 -- caché propia inmutable frente a recargar_tema
fn con_cache(clave: &str, construir: impl FnOnce() -> Option<Icono>) -> Option<Icono> {
    let cache = CACHE_PROPIOS.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(icono) = cache.get(clave) {
        return icono.clone();
    }
    let icono = construir();
    cache.insert(clave.to_string(), icono.clone());
    icono
}

/// El monitor de heroicons (`16/solid/computer-desktop`) con el número del
/// escritorio dentro de la pantalla.
///
/// El número va **dentro del hueco** que el propio icono deja: su path usa
/// `fill-rule="evenodd"` y el segundo subpath vacía la pantalla, así que ahí no
/// hay relleno y el dígito se lee sobre el fondo de la cápsula.
///
/// Se construye en memoria en vez de tener cinco ficheros —uno por escritorio—
/// porque lo único que cambia entre ellos es un dígito, y cinco copias del
/// mismo monitor se separan a la primera corrección del dibujo.
// 0.1.0
pub fn escritorio(numero: u32) -> Icono {
    let digito = digito(numero);
    desde_svg(&format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="#ffffff">
  <path fill-rule="evenodd" d="M2 4.25A2.25 2.25 0 0 1 4.25 2h7.5A2.25 2.25 0 0 1 14 4.25v5.5A2.25 2.25 0 0 1 11.75 12h-1.312c.1.128.21.248.328.36a.75.75 0 0 1 .234.545v.345a.75.75 0 0 1-.75.75h-4.5a.75.75 0 0 1-.75-.75v-.345a.75.75 0 0 1 .234-.545c.118-.111.228-.232.328-.36H4.25A2.25 2.25 0 0 1 2 9.75v-5.5Zm2.25-.75a.75.75 0 0 0-.75.75v4.5c0 .414.336.75.75.75h7.5a.75.75 0 0 0 .75-.75v-4.5a.75.75 0 0 0-.75-.75h-7.5Z" clip-rule="evenodd"/>
  <path d="{digito}" fill="none" stroke="#ffffff" stroke-width="0.9"
        stroke-linecap="round" stroke-linejoin="round"/>
</svg>"##
    ))
}

/// El trazo de un dígito, centrado en el hueco de la pantalla del monitor.
///
/// Dibujado y no escrito con `<text>`: resvg necesita una base de fuentes para
/// rasterizar texto y la que usa iced por dentro no la tiene, así que el
/// `<text>` salía **vacío** —comprobado pintando el aviso a escala 8, el
/// monitor aparecía y el número no—. Con trazo, además, el grosor no depende
/// de qué fuente haya instalada.
///
/// El hueco va de (3,5, 3,5) a (12,5, 9,5) en el viewBox de 16; los dígitos
/// ocupan la caja (6,6 – 9,4) × (4,4 – 8,5), o sea centrados y con aire por los
/// cuatro lados. Solo hay hasta el 5 porque `escritorios::MAXIMO` son cinco: un
/// número mayor deja el monitor sin dígito en vez de dibujar cualquier cosa.
// 0.1.0
fn digito(numero: u32) -> &'static str {
    match numero {
        1 => "M7.38 5.36 8.13 4.65 8.13 8.26",
        2 => "M6.9 5.49C6.9 4.3 9.19 4.3 9.19 5.88 9.19 6.94 7.21 7.38 6.86 8.26L9.23 8.26",
        3 => {
            "M6.94 5.14C7.43 4.34 9.14 4.56 9.14 5.62 9.14 6.24 8.53 6.46 8.09 6.46 8.62 6.46 9.28 6.72 9.28 7.38 9.28 8.57 7.3 8.66 6.9 7.82"
        }
        4 => "M8.66 8.26 8.66 4.65 6.77 7.25 9.23 7.25",
        5 => {
            "M9.06 4.74 7.16 4.74 7.03 6.37C7.65 6.02 9.28 6.19 9.28 7.29 9.28 8.52 7.43 8.66 6.94 7.86"
        }
        _ => "",
    }
}

/// Los iconos ya resueltos, por nombre.
///
/// **No es solo por ahorrarse la búsqueda.** Un `Handle` de iced lleva dentro un
/// identificador, y el rasterizado se cachea por ese identificador: devolver un
/// handle nuevo para el mismo icono obliga a iced a rasterizarlo otra vez.
/// Medido en release, abrir el conmutador con cinco iconos de 64 px costaba
/// **46,6 ms cada vez** —no solo la primera—, contra 0,32 ms de repintarlo.
/// Devolviendo el mismo handle, esos 46 ms se pagan una vez por sesión.
///
/// El `None` también se guarda: un icono que no está tampoco lo va a estar
/// dentro de un segundo, y buscarlo son unos cientos de `stat`. Pero sí puede
/// estar tras instalar la app: [`olvidar_ausentes`] los tira al releer los
/// `.desktop`.
static CACHE: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<String, Option<Icono>>>,
> = std::sync::OnceLock::new();

/// Busca el icono por nombre y lo carga. `None` si no aparece o está roto.
///
/// Primero los propios: un icono de BookOS no debe cambiar de dibujo porque el
/// usuario instale otro tema.
// 0.1.0
// modified 0.1.1 -- los iconos temporales no se cachean
pub fn cargar(nombre: &str) -> Option<Icono> {
    if es_dinamico(nombre) {
        return cargar_dinamico(nombre);
    }
    if es_temporal(nombre) {
        return cargar_sin_cache(nombre);
    }
    let cache = CACHE.get_or_init(Default::default);
    {
        // No se conserva el bloqueo mientras se resuelve el icono. La ruta de
        // resolución consulta primero `propio()`, que comparte esta caché; si
        // entrase con el mutex cogido intentaría bloquearlo por segunda vez y
        // congelaría el compositor durante su primer arranque.
        let mapa = match cache.lock() {
            Ok(mapa) => mapa,
            Err(envenenado) => envenenado.into_inner(),
        };
        if let Some(guardado) = mapa.get(nombre) {
            return guardado.clone();
        }
    }

    let icono = cargar_sin_cache(nombre);

    // Otro hilo puede haber resuelto la misma clave mientras no teníamos el
    // mutex. En ese caso se conserva su Handle para que iced siga viendo un
    // único identificador de textura por icono.
    let mut mapa = match cache.lock() {
        Ok(mapa) => mapa,
        Err(envenenado) => envenenado.into_inner(),
    };
    mapa.entry(nombre.to_string())
        .or_insert_with(|| icono.clone())
        .clone()
}

/// Iconos que su aplicación reescribe en disco: el reloj mueve las agujas del
/// SVG del tema cada minuto (`reloj-dinamico` del pack de iconos) y el
/// calendario deja el PNG con el día de hoy en hicolor. Con la caché por nombre
/// se quedaban con el dibujo del arranque de la sesión.
const DINAMICOS: &[&str] = &["bookos-clock", "bookos-calendar"];

// 0.1.0
pub fn es_dinamico(nombre: &str) -> bool {
    DINAMICOS.contains(&nombre)
}

/// Cuándo se reescribió el icono dinámico; `None` si no lo es o no está.
/// El dock lo compara para no releer un fichero que no ha cambiado.
// 0.1.1
pub fn modificado_si_dinamico(nombre: &str) -> Option<std::time::SystemTime> {
    if !es_dinamico(nombre) {
        return None;
    }
    std::fs::metadata(resolve_icon(nombre)?)
        .ok()?
        .modified()
        .ok()
}

/// Rutas donde las aplicaciones dejan imágenes de usar y tirar: los avatares
/// y carátulas que acompañan a un aviso (`image-path`) suelen tener un nombre
/// distinto en cada uno. Por la caché, que no olvida nada en toda la sesión,
/// cada aviso dejaba su mapa de bits —hasta 256 KB a [`LADO_RASTER`]— para
/// siempre. El aviso ya se queda con su `Icono`, así que no hace falta.
// 0.1.1
fn es_temporal(nombre: &str) -> bool {
    ["/tmp/", "/var/tmp/", "/run/"]
        .iter()
        .any(|dir| nombre.starts_with(dir))
}

/// Sin caché, y el SVG desde sus bytes en vez de desde la ruta: el
/// identificador del `Handle` sale de lo que se le da, así que por ruta iced
/// seguiría sirviendo el rasterizado de la hora vieja. Por contenido solo se
/// rasteriza de nuevo cuando el dibujo cambia de verdad.
// 0.1.0
fn cargar_dinamico(nombre: &str) -> Option<Icono> {
    let ruta = resolve_icon(nombre)?;
    if ruta.extension().is_some_and(|e| e == "svg") {
        let bytes = std::fs::read(&ruta).ok()?;
        return Some(Icono::Svg(svg::Handle::from_memory(bytes)));
    }
    load_icon(&ruta)
}

// 0.1.0
// modificado en la 0.2.0 -- el launchpad de serie si el tema de iconos no lo trae
fn cargar_sin_cache(nombre: &str) -> Option<Icono> {
    if let Some(icono) = propio_sin_cache(nombre) {
        return Some(icono);
    }
    resolve_icon(nombre)
        .and_then(|ruta| load_icon(&ruta))
        .or_else(|| {
            (nombre == LAUNCHPAD).then(|| {
                let bytes: &[u8] = if crate::tema::actual() == crate::tema::Tema::Claro {
                    include_bytes!("../assets/iconos/launchpad-claro.svg")
                } else {
                    include_bytes!("../assets/iconos/launchpad-oscuro.svg")
                };
                Icono::Svg(svg::Handle::from_memory(bytes))
            })
        })
}

/// El icono del launchpad en el dock. Va por el tema de iconos como el de
/// cualquier aplicación —claro, oscuro o tintado— y no por [`PROPIOS`], que
/// mandan sobre el tema. Los packs de BookOS lo traen desde la 0.2.0; con otro
/// tema, [`cargar_sin_cache`] pone el de serie.
pub const LAUNCHPAD: &str = "bookos-launchpad";

/// Dónde mirar, en orden. Primero el tema propio de BookOS si existe, luego los
/// del sistema.
// 0.1.0
fn icon_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(&home).join(".local/share/icons"));
    }
    dirs.push(PathBuf::from("/usr/share/icons"));
    dirs.push(PathBuf::from("/usr/share/pixmaps"));
    dirs
}

/// Packs preferidos en modo claro: primero las variantes claras y sus respaldos,
/// y las oscuras solo como último recurso antes de `hicolor`/`Adwaita`.
const TEMAS_CLARO: &[&str] = &[
    "BookOS-Light",
    "BookOS",
    "breeze",
    "breeze-dark",
    "BookOS-Dark",
    "hicolor",
    "Adwaita",
];

/// Packs preferidos en modo oscuro: `BookOS-Dark` y `breeze-dark` primero,
/// dejando las variantes claras detrás.
const TEMAS_OSCURO: &[&str] = &[
    "BookOS-Dark",
    "BookOS",
    "breeze-dark",
    "BookOS-Light",
    "breeze",
    "hicolor",
    "Adwaita",
];

fn temas_para(claro: bool) -> &'static [&'static str] {
    if claro { TEMAS_CLARO } else { TEMAS_OSCURO }
}

/// El pack de iconos por defecto para claro u oscuro (`BookOS-Light`/`BookOS-Dark`
/// si está instalado con `Directories=` no vacío; si no, `breeze`/`breeze-dark`).
///
/// Única fuente de verdad compartida con el portal GTK del compositor.
pub fn tema_por_defecto(claro: bool) -> &'static str {
    let mut bases = vec![PathBuf::from("/usr/share/icons")];
    if let Some(home) = std::env::var_os("HOME") {
        bases.push(PathBuf::from(home).join(".local/share/icons"));
    }
    tema_por_defecto_en(claro, &bases)
}

fn tema_por_defecto_en(claro: bool, bases: &[PathBuf]) -> &'static str {
    let (bookos, breeze) = if claro {
        ("BookOS-Light", "breeze")
    } else {
        ("BookOS-Dark", "breeze-dark")
    };
    // Con `Directories=` no vacío: el tema de cursores (`cursor.rs`) vive en
    // `~/.local/share/icons/BookOS-Dark` con su propio `index.theme`, sin
    // iconos, y sin esta comprobación GTK y el shell lo tomarían por un pack.
    if bases.iter().any(|b| {
        std::fs::read_to_string(b.join(bookos).join("index.theme")).is_ok_and(|t| {
            t.lines().any(|l| {
                l.trim_start()
                    .strip_prefix("Directories=")
                    .is_some_and(|v| !v.trim().is_empty())
            })
        })
    }) {
        bookos
    } else {
        breeze
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ModoIconos {
    /// Respeta el `icon-theme` leído de GSettings (cambio explícito en Ajustes).
    SegunGSettings,
    /// Sigue claro/oscuro sin esperar a que `portal::tema_gtk` termine `gsettings set`,
    /// conservando únicamente `BookOS-Tinted*` si está puesto.
    SegunTema,
}

static MODO_ICONOS: std::sync::Mutex<ModoIconos> = std::sync::Mutex::new(ModoIconos::SegunTema);

fn resolver_elegido(
    modo: ModoIconos,
    claro: bool,
    gsettings: Option<String>,
    por_defecto: impl FnOnce(bool) -> &'static str,
) -> Option<String> {
    match modo {
        ModoIconos::SegunGSettings => gsettings,
        ModoIconos::SegunTema => match gsettings {
            Some(t) if t.starts_with("BookOS-Tinted") => Some(t),
            _ => Some(por_defecto(claro).to_string()),
        },
    }
}
/// El tema de iconos que el usuario eligió en Ajustes → Apariencia → Iconos
/// (Claro, Oscuro o Tintados), que Ajustes deja en `icon-theme` de GSettings.
///
/// `TEMAS` no basta: solo conoce `BookOS-Light` y `BookOS`, así que el pack
/// oscuro y `BookOS-Tinted`/`BookOS-Tinted-B` (Ajustes alterna los dos nombres
/// para que GTK vea cada cambio de paleta) se aplicaban en las apps y no en el
/// dock. Se lee por `gsettings` porque es donde Ajustes lo escribe; el nombre
/// se descarta si no es un directorio simple, ya que acaba en una ruta.
// 0.1.0
fn leer_tema_gsettings() -> Option<String> {
    let salida = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "icon-theme"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let texto = String::from_utf8(salida.stdout).ok()?;
    let nombre = texto.trim().trim_matches('\'');
    (!nombre.is_empty() && !nombre.contains(['/', '.'])).then(|| nombre.to_string())
}

static TEMA_GSETTINGS: std::sync::Mutex<Option<Option<String>>> = std::sync::Mutex::new(None);

pub fn tema_elegido() -> Option<String> {
    let mut cache = TEMA_GSETTINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref guardado) = *cache {
        return guardado.clone();
    }
    let leido = leer_tema_gsettings();
    *cache = Some(leido.clone());
    leido
}

/// Las categorías de freedesktop que usa el escritorio. `status` y
/// `preferences` hacen falta para el panel: los iconos de aplicación viven en
/// `apps`, pero los de batería y red están en `status`.
///
/// `mimetypes` y `places` son las de los iconos del escritorio: un PNG resuelve
/// a `image-x-generic`, que vive en `mimetypes`, y una carpeta a `folder`, que
/// vive en `places`. Sin ellas la rejilla salía con los nombres y sin ningún
/// dibujo — se vio en la previsualización.
const CATEGORIAS: &[&str] = &[
    "status",
    "apps",
    "actions",
    "devices",
    "preferences",
    "categories",
    "mimetypes",
    "places",
];
/// El tamaño que anuncia el nombre de un directorio de tema, para ordenar de
/// mayor a menor: es preferible reducir un icono grande que ampliar uno de 16
/// px y que se vea pastoso. `scalable` y `symbolic` ganan a cualquier píxel.
///
/// Aquí había una lista de tamaños escrita a mano y **se quedaba corta**:
/// faltaban `32x32` y `512x512`, que es donde hicolor guarda los iconos de
/// Firefox y de bookos-settings, así que el dock los dibujaba con la inicial.
/// Enumerar lo que hay en disco no puede quedarse corto.
// 0.1.0
// modified 0.2.4 -- el orden compara los píxeles que ofrece la variante de alta densidad
fn tamano_de(nombre: &str) -> Option<u32> {
    if nombre == "scalable" || nombre == "symbolic" {
        return Some(u32::MAX);
    }
    let (tamano, escala) = match nombre.split_once('@') {
        Some((tamano, escala)) => (tamano, escala.parse().ok()?),
        None => (nombre, 1),
    };
    let lado: u32 = tamano.split('x').next()?.parse().ok()?;
    lado.checked_mul(escala)
}

/// Los directorios donde de verdad hay iconos, en orden de preferencia.
///
/// Se calcula **una vez** por proceso. La búsqueda de freedesktop es un
/// producto de bases por temas por tamaños por categorías, y recorrerlo entero
/// por cada icono salían unas 4.700 llamadas a `stat`; con un icono que no
/// existe se pagaban todas. Como la mayoría de esas combinaciones no existen en
/// disco —aquí sobreviven unas pocas decenas—, filtrarlas una vez convierte
/// cada búsqueda posterior en un puñado de comprobaciones.
///
/// Medido en esta máquina: buscar treinta iconos pasó de 31 ms a menos de 2.
// 0.1.0
fn directorios() -> std::sync::Arc<Vec<PathBuf>> {
    con_directorios(|| {
        let claro = crate::tema::es_claro();
        let modo = *MODO_ICONOS.lock().unwrap_or_else(|e| e.into_inner());
        let elegido = resolver_elegido(modo, claro, tema_elegido(), tema_por_defecto);
        let mut temas: Vec<&str> = Vec::new();
        if let Some(ref nombre) = elegido {
            temas.push(nombre.as_str());
        }
        for &t in temas_para(claro) {
            if !temas.contains(&t) {
                temas.push(t);
            }
        }
        let dirs = construir_directorios(&icon_dirs(), &temas);
        tracing::debug!(n = dirs.len(), ?elegido, "directorios de iconos");
        dirs
    })
}

fn construir_directorios(bases: &[PathBuf], temas: &[&str]) -> Vec<PathBuf> {
    let existentes: Vec<PathBuf> = bases.iter().filter(|b| b.is_dir()).cloned().collect();
    let mut dirs = Vec::new();
    for &tema in temas {
        for base in &existentes {
            if base.file_name().is_some_and(|n| n == "pixmaps") {
                continue;
            }
            let raiz = base.join(tema);
            let Ok(nivel1) = std::fs::read_dir(&raiz) else {
                continue;
            };
            // Los temas mezclan tema/tamaño/categoría y
            // tema/categoría/tamaño, así que se mira quién de los dos es
            // una categoría conocida y el otro da el tamaño.
            let mut del_tema: Vec<(u32, PathBuf)> = Vec::new();
            for a in nivel1.flatten() {
                let Ok(nombre_a) = a.file_name().into_string() else {
                    continue;
                };
                if let Some(tam) = tamano_de(&nombre_a) {
                    // tema/tamaño/categoría: se comprueban las seis
                    // categorías con `stat`. Enumerar el directorio en su
                    // lugar costaba 43 ms de arranque —hicolor y Adwaita
                    // tienen cientos de carpetas con miles de ficheros— y
                    // el panel se pinta en el primer frame.
                    for sub in CATEGORIAS {
                        let d = a.path().join(sub);
                        if d.is_dir() {
                            del_tema.push((tam, d));
                        }
                    }
                } else if CATEGORIAS.contains(&nombre_a.as_str()) {
                    // tema/categoría/tamaño: aquí sí hay que enumerar, pero
                    // solo son seis directorios por tema y contienen
                    // carpetas, no iconos.
                    let Ok(nivel2) = std::fs::read_dir(a.path()) else {
                        continue;
                    };
                    for b in nivel2.flatten() {
                        let Ok(nombre_b) = b.file_name().into_string() else {
                            continue;
                        };
                        if let Some(tam) = tamano_de(&nombre_b)
                            && b.path().is_dir()
                        {
                            del_tema.push((tam, b.path()));
                        }
                    }
                }
            }
            // De mayor a menor dentro del tema; los temas conservan entre
            // sí el orden de preferencia elegido y las bases planas quedan al final.
            del_tema.sort_by_key(|d| std::cmp::Reverse(d.0));
            dirs.extend(del_tema.into_iter().map(|(_, d)| d));
        }
    }
    // Los planos como /usr/share/pixmaps van al final para no tapar los temas.
    dirs.extend(existentes);
    dirs
}

// 0.1.0
fn con_directorios(construir: impl FnOnce() -> Vec<PathBuf>) -> std::sync::Arc<Vec<PathBuf>> {
    let mut guardado = DIRS.lock().unwrap_or_else(|e| e.into_inner());
    guardado
        .get_or_insert_with(|| std::sync::Arc::new(construir()))
        .clone()
}

/// Los directorios del tema elegido, que dependen de `icon-theme` y por eso
/// se pueden tirar: Ajustes cambia el tema sin reiniciar la sesión.
static DIRS: std::sync::Mutex<Option<std::sync::Arc<Vec<PathBuf>>>> = std::sync::Mutex::new(None);

/// Olvida el tema de iconos leído y todos los iconos ya cargados, para que la
/// próxima búsqueda mire el `icon-theme` de ahora. Sin esto el dock se quedaba
/// con los iconos del arranque: `directorios()` y `CACHE` valen para toda la
/// sesión y Ajustes alterna `BookOS-Tinted`/`-B` justo para que se note el cambio.
/// Olvida los iconos que se buscaron y no estaban, y conserva los encontrados.
///
/// Una app abierta antes de instalar su paquete (o instalada desde la tienda
/// con el dock ya pidiendo su icono) dejaba guardado el `None` toda la sesión,
/// y el launchpad la enseñaba con la inicial aunque el icono ya estuviera en
/// disco. Se llama donde se releen los `.desktop`, que es cuando una
/// instalación se hace visible.
// 0.1.1
pub fn olvidar_ausentes() {
    if let Some(cache) = CACHE.get() {
        cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, icono| icono.is_some());
    }
}

fn limpiar_cache_interna() {
    *DIRS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    if let Some(cache) = CACHE.get() {
        cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }
    crate::apps::olvidar_cache();
}

// 0.1.0
pub fn recargar_tema() {
    *MODO_ICONOS.lock().unwrap_or_else(|e| e.into_inner()) = ModoIconos::SegunGSettings;
    limpiar_cache_interna();
    let _ = std::thread::Builder::new()
        .name("bookos-icon-theme".into())
        .spawn(|| {
            let nuevo = leer_tema_gsettings();
            let mut cache = TEMA_GSETTINGS.lock().unwrap_or_else(|e| e.into_inner());
            let cambio = cache.as_ref() != Some(&nuevo);
            *cache = Some(nuevo);
            drop(cache);
            if cambio {
                limpiar_cache_interna();
            }
        });
}

/// Descarta la caché de directorios e iconos cuando cambia claro/oscuro sin
/// depender de que `gsettings` haya terminado de actualizarse.
// added 0.2.3
// modified 0.2.4 -- vacía DIRS, CACHE y caché de apps para recargar todo el tema
pub fn refrescar_segun_tema() {
    *MODO_ICONOS.lock().unwrap_or_else(|e| e.into_inner()) = ModoIconos::SegunTema;
    limpiar_cache_interna();
}

// 0.1.0
pub fn resolve_icon(name: &str) -> Option<PathBuf> {
    // Un nombre puede venir ya como ruta absoluta desde un `.desktop`.
    if name.starts_with('/') {
        let p = PathBuf::from(name);
        return p.is_file().then_some(p);
    }
    for dir in directorios().iter() {
        for ext in ["svg", "png", "xpm"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Lado máximo, en píxeles, al que se guarda un icono de mapa de bits.
///
/// El icono más grande que se dibuja es el del launchpad, unos 78 px lógicos:
/// a escala 2 son 156, y 256 deja margen para una pantalla a escala 3.
const LADO_RASTER: u32 = 256;

/// Carga un icono desde disco.
///
/// Los SVG se los queda iced (los rasteriza resvg al tamaño que toque). Los
/// mapas de bits se decodifican **aquí**: si el fichero está corrupto o en un
/// formato que no soportamos, devolvemos `None` y el item cae en la baldosa con
/// la inicial. Dejárselo a iced significaría un panic, y un panic del shell
/// apaga el panel y el dock enteros — un icono roto no puede costar tanto.
// 0.1.0
// modified 0.1.1 -- reduce los PNG enormes antes de cachearlos (uno de 1024 px eran 4,2 MB)
fn load_icon(path: &Path) -> Option<Icono> {
    if path.extension().is_some_and(|e| e == "svg") {
        return Some(Icono::Svg(svg::Handle::from_path(path)));
    }
    match image::ImageReader::open(path).ok()?.decode() {
        Ok(img) => {
            // La caché los guarda toda la sesión, y hay aplicaciones que traen
            // un PNG de 1024 px: medido, uno solo eran 4,2 MB de los 33 que el
            // compositor tenía reservados en reposo.
            let img = if img.width().max(img.height()) > LADO_RASTER {
                img.resize(
                    LADO_RASTER,
                    LADO_RASTER,
                    image::imageops::FilterType::Lanczos3,
                )
            } else {
                img
            };
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            Some(Icono::Raster(iced_image::Handle::from_rgba(
                w,
                h,
                rgba.into_raw(),
            )))
        }
        Err(err) => {
            tracing::warn!(?path, "no se pudo decodificar el icono: {err}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    // añadido en la 0.2.4
    fn el_directorio_de_iconos_cuenta_los_pixeles_de_la_variante_doble() {
        assert_eq!(super::tamano_de("32x32@2"), Some(64));
        assert_eq!(super::tamano_de("48x48"), Some(48));
        assert_eq!(super::tamano_de("scalable"), Some(u32::MAX));
    }

    #[test]
    // añadido en la 0.2.4
    fn las_insignias_del_buscador_dibujan_el_glifo_en_el_centro() {
        let opciones = resvg::usvg::Options::default();
        for nombre in ["emoji-clock", "vista-anadir"] {
            let svg = svg_insignia(nombre, "#ff9500").expect("la insignia está en el catálogo");
            let arbol = resvg::usvg::Tree::from_str(&svg, &opciones).expect("insignia válida");
            let mut imagen = resvg::tiny_skia::Pixmap::new(512, 512)
                .expect("dimensiones positivas de la insignia");
            resvg::render(
                &arbol,
                resvg::tiny_skia::Transform::identity(),
                &mut imagen.as_mut(),
            );
            let (filas, _) = imagen.pixels().as_chunks::<512>();
            assert!(
                filas[112..400]
                    .iter()
                    .any(|fila| fila[112..400].iter().any(|p| p.blue() == 255)),
                "la insignia {nombre} debe mostrar su glifo blanco sobre el fondo naranja"
            );
        }
    }

    /// Todas las insignias tienen que ser SVG legible: uno roto no avisa, sale
    /// el hueco vacío.
    #[test]
    fn las_insignias_se_leen() {
        let opciones = resvg::usvg::Options::default();
        for nombre in PROPIOS
            .iter()
            .map(|(n, _)| *n)
            .chain(SOLIDOS.iter().map(|(n, _, _)| *n))
        {
            let svg = svg_insignia(nombre, "#2F75FF").expect("el nombre sale del catálogo");
            assert!(
                resvg::usvg::Tree::from_str(&svg, &opciones).is_ok(),
                "la insignia «{nombre}» no se lee"
            );
        }
    }

    use super::*;

    /// Cada escritorio tiene su icono con su número **dibujado**, no escrito:
    /// un `<text>` aquí sale vacío porque resvg no tiene fuentes cargadas, y el
    /// aviso enseñaría un monitor en blanco. Este test es lo que impide volver
    /// a caer en ello.
    #[test]
    fn el_icono_de_escritorio_lleva_su_numero() {
        for n in 1..=crate::config::MAXIMO_ESCRITORIOS {
            let trazo = digito(n as u32);
            assert!(!trazo.is_empty(), "el escritorio {n} se queda sin número");
            assert!(trazo.starts_with('M'), "el dígito {n} no empieza con un M");
        }
        assert!(propio("escritorio-3").is_some());
        // Y un número fuera de la cuenta deja el monitor sin dígito en vez de
        // dibujar cualquier cosa.
        assert!(digito(0).is_empty());
        assert!(digito(9).is_empty());
        assert!(propio("escritorio-x").is_none());
    }

    /// Los nombres del dock por defecto tienen que resolverse en una máquina
    /// con Breeze y hicolor instalados. Es el test que habría cazado que
    /// faltaba `32x32` en la lista de tamaños: Firefox salía sin icono.
    #[test]
    fn los_iconos_del_dock_se_encuentran() {
        let t0 = std::time::Instant::now();
        let n = directorios().len();
        let indexado = t0.elapsed();
        let t1 = std::time::Instant::now();
        for nombre in [
            "utilities-terminal",
            "bookos-explorer",
            "firefox",
            "bookos-notepad",
        ] {
            assert!(resolve_icon(nombre).is_some(), "sin icono para {nombre}");
        }
        println!(
            "{n} directorios en {indexado:?}; 4 búsquedas en {:?}",
            t1.elapsed()
        );
    }

    /// `cargar` consulta primero los iconos propios y ambos caminos comparten
    /// caché. Esta llamada a un icono externo reproducía el interbloqueo que
    /// dejaba BookOS detenido antes de su primer fotograma.
    #[test]
    fn olvidar_ausentes_solo_tira_los_que_no_estaban() {
        let cache = CACHE.get_or_init(Default::default);
        cache.lock().expect("caché sin envenenar").extend([
            ("bookos-prueba-ausente".to_string(), None),
            (
                "bookos-prueba-presente".to_string(),
                Some(desde_svg("<svg/>")),
            ),
        ]);
        olvidar_ausentes();
        let mapa = cache.lock().expect("caché sin envenenar");
        assert!(!mapa.contains_key("bookos-prueba-ausente"));
        assert!(mapa.contains_key("bookos-prueba-presente"));
    }

    #[test]
    fn cargar_un_icono_externo_no_reentra_con_el_mutex_cogido() {
        assert!(cargar("network-disconnect").is_some());
        // La segunda consulta recorre el camino caliente de la caché.
        assert!(cargar("network-disconnect").is_some());
    }

    #[test]
    fn temas_para_pone_el_pack_del_tema_primero() {
        let claro = temas_para(true);
        let oscuro = temas_para(false);
        let pos = |lista: &[&str], nombre: &str| {
            lista
                .iter()
                .position(|&t| t == nombre)
                .expect("tema esperado en la tabla")
        };
        assert!(pos(claro, "BookOS-Light") < pos(claro, "BookOS-Dark"));
        assert!(pos(claro, "breeze") < pos(claro, "breeze-dark"));
        assert!(pos(oscuro, "BookOS-Dark") < pos(oscuro, "BookOS-Light"));
        assert!(pos(oscuro, "breeze-dark") < pos(oscuro, "breeze"));
    }

    #[test]
    fn resolver_elegido_ignora_gsettings_viejo_al_cambiar_tema_salvo_tintados() {
        let por_defecto = |claro| if claro { "BookOS-Light" } else { "BookOS-Dark" };
        assert_eq!(
            resolver_elegido(
                ModoIconos::SegunTema,
                false,
                Some("BookOS-Light".into()),
                por_defecto,
            ),
            Some("BookOS-Dark".into())
        );
        assert_eq!(
            resolver_elegido(
                ModoIconos::SegunTema,
                true,
                Some("BookOS-Dark".into()),
                por_defecto,
            ),
            Some("BookOS-Light".into())
        );
        assert_eq!(
            resolver_elegido(
                ModoIconos::SegunTema,
                false,
                Some("BookOS-Tinted-B".into()),
                por_defecto,
            ),
            Some("BookOS-Tinted-B".into())
        );
        assert_eq!(
            resolver_elegido(
                ModoIconos::SegunGSettings,
                true,
                Some("BookOS-Dark".into()),
                por_defecto,
            ),
            Some("BookOS-Dark".into())
        );
    }

    #[test]
    fn construir_directorios_prioriza_tema_activo_sobre_base_local() {
        let raiz = std::env::temp_dir().join(format!("bookos-icon-order-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        let user = raiz.join("user");
        let sys = raiz.join("sys");
        let user_light = user.join("BookOS-Light/scalable/apps");
        let user_hicolor = user.join("hicolor/scalable/apps");
        let sys_dark = sys.join("BookOS-Dark/scalable/apps");
        for d in [&user_light, &user_hicolor, &sys_dark] {
            std::fs::create_dir_all(d).expect("crear árbol temporal");
        }

        let dirs = construir_directorios(
            &[user.clone(), sys.clone()],
            &["BookOS-Dark", "BookOS-Light", "hicolor"],
        );
        let idx_dark = dirs.iter().position(|d| d == &sys_dark).expect("sys_dark");
        let idx_light = dirs
            .iter()
            .position(|d| d == &user_light)
            .expect("user_light");
        let idx_hicolor = dirs
            .iter()
            .position(|d| d == &user_hicolor)
            .expect("user_hicolor");
        assert!(idx_dark < idx_light);
        assert!(idx_light < idx_hicolor);

        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn tema_por_defecto_exige_directories_no_vacio() {
        let raiz = std::env::temp_dir().join(format!("bookos-icon-idx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&raiz);
        let dir_tema = raiz.join("BookOS-Dark");
        std::fs::create_dir_all(&dir_tema).expect("crear dir");
        std::fs::write(dir_tema.join("index.theme"), "[Icon Theme]\nName=BookOS\n")
            .expect("escribir index sin Directories");
        assert_eq!(
            tema_por_defecto_en(false, std::slice::from_ref(&raiz)),
            "breeze-dark"
        );

        std::fs::write(
            dir_tema.join("index.theme"),
            "[Icon Theme]\nName=BookOS\nDirectories=\n",
        )
        .expect("escribir index con Directories vacío");
        assert_eq!(
            tema_por_defecto_en(false, std::slice::from_ref(&raiz)),
            "breeze-dark"
        );

        std::fs::write(
            dir_tema.join("index.theme"),
            "[Icon Theme]\nName=BookOS\nDirectories=scalable/apps\n",
        )
        .expect("escribir index válido");
        assert_eq!(
            tema_por_defecto_en(false, std::slice::from_ref(&raiz)),
            "BookOS-Dark"
        );

        let _ = std::fs::remove_dir_all(&raiz);
    }
}

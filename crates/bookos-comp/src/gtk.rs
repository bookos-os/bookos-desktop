//! Los colores de BookOS para las aplicaciones GTK.
//!
//! El tema instalado (`BookOS-GTK-Theme`) trae la forma en `base.css` y pinta
//! con colores por nombre, `@bk_*`. Aquí se escriben esos colores a partir de
//! la paleta del fondo o del acento elegido, y cada GTK los recibe por donde
//! puede:
//!
//! - **GTK 3** lee `~/.config/gtk-3.0/gtk.css` una sola vez por proceso, pero
//!   recarga el tema entero cuando cambia su **nombre**. Por eso va un tema
//!   pequeño que importa el fijo y cuyo nombre lleva la huella de los colores.
//! - **GTK 4 con libadwaita** ignora el nombre del tema y solo lee
//!   `~/.config/gtk-4.0`. Ahí van los dos modos con `@media`, y en un fichero
//!   aparte: GTK relee lo importado, no el `gtk.css` de arriba.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use bookos_shell::Color;
use bookos_shell::tema::{self, Acento, hex, hexa};

const PREFIJO: &str = "BookOS-Vivo-";
const MARCA: &str = "/* Lo escribe BookOS: se rehace al cambiar de aspecto. */";
/// Lo que deja KDE en los dos `gtk.css`, que tiñe todo de Breeze.
const BREEZE: &str = "@import 'colors.css';";

type Papeles = Vec<(&'static str, Color)>;

/// Los papeles neutros sin color dinámico: los mismos valores que
/// `fuente/generar.py` en el repositorio del tema.
fn neutros(claro: bool, contraste: bool) -> Papeles {
    let velo = |a| hexa(if claro { 0x000000 } else { 0xffffff }, a);
    match (contraste, claro) {
        (false, true) => vec![
            ("bg", hex(0xf2f2f7)),
            ("card", hex(0xffffff)),
            ("sbg", velo(0.06)),
            ("tx", hex(0x000000)),
            ("tx2", hex(0x6c6c70)),
            ("div", velo(0.08)),
            ("brd", velo(0.10)),
            ("hov", velo(0.04)),
            ("act", velo(0.08)),
            ("toff", hex(0xe0e0e0)),
        ],
        (false, false) => vec![
            ("bg", hex(0x000000)),
            ("card", hex(0x1c1c1e)),
            ("sbg", velo(0.08)),
            ("tx", hex(0xffffff)),
            ("tx2", hex(0x9c9ca1)),
            ("div", velo(0.08)),
            ("brd", velo(0.10)),
            ("hov", velo(0.06)),
            ("act", velo(0.10)),
            ("toff", hex(0x48484a)),
        ],
        // Los de `tema::token` con alto contraste.
        (true, _) => vec![
            ("bg", hex(if claro { 0xffffff } else { 0x000000 })),
            ("card", hex(if claro { 0xffffff } else { 0x101010 })),
            ("sbg", velo(0.16)),
            ("tx", hex(if claro { 0x000000 } else { 0xffffff })),
            ("tx2", hex(if claro { 0x3a3a3c } else { 0xd1d1d6 })),
            ("div", velo(0.42)),
            ("brd", velo(0.55)),
            ("hov", velo(0.16)),
            ("act", velo(0.30)),
            ("toff", hex(if claro { 0xb8b8b8 } else { 0x5a5a5a })),
        ],
    }
}

/// Los papeles que cambian con la paleta del fondo, o `None` si le falta alguno.
fn de_la_paleta(paleta: &serde_json::Value, claro: bool) -> Option<(Papeles, Color, Color)> {
    let roles = paleta.get(if claro { "light" } else { "dark" })?;
    let rol = |nombre: &str| tema::color_css(roles.get(nombre)?.as_str()?);
    let papeles = [
        "bg", "card", "sbg", "tx", "tx2", "div", "brd", "hov", "act", "toff",
    ]
    .into_iter()
    .map(|nombre| Some((nombre, rol(nombre)?)))
    .collect::<Option<_>>()?;
    Some((papeles, rol("blue")?, rol("on-accent")?))
}

fn papeles(claro: bool, acento: Acento, paleta: Option<&serde_json::Value>) -> Papeles {
    let (mut papeles, relleno, sobre) = paleta
        .and_then(|paleta| de_la_paleta(paleta, claro))
        .unwrap_or_else(|| {
            let color = acento.color_en(claro);
            let sobre = tema::tinta_sobre(color);
            // Un botón lleva texto encima: `#007aff` con blanco da 4,0:1.
            let relleno = tema::resolver_tinta_en(color, sobre, 4.5);
            (neutros(claro, tema::alto_contraste()), relleno, sobre)
        });
    let papel = |nombre| {
        papeles
            .iter()
            .find(|(n, _)| *n == nombre)
            .expect("neutros y paleta traen siempre este papel")
            .1
    };
    let (card, toff) = (papel("card"), papel("toff"));
    // De las dos superficies, la que menos contrasta con el acento como texto.
    let peor = if claro { papel("bg") } else { card };
    papeles.extend([
        ("pop", card),
        ("seg", if claro { card } else { toff }),
        // El interruptor apagado claro da 1,3:1 sobre la tarjeta: sin filo no
        // se ve. En oscuro contrasta solo.
        (
            "lim",
            if claro {
                hex(0x7a7a80)
            } else {
                hexa(0x000000, 0.0)
            },
        ),
        ("lim_casilla", hex(0x7f7f85)),
        ("rojo", hex(0xd32f2f)),
        ("rojo_tx", hex(if claro { 0xda3229 } else { 0xff6961 })),
        ("verde", hex(if claro { 0x217d38 } else { 0x30d158 })),
        ("ambar", hex(if claro { 0x8f5600 } else { 0xffd60a })),
        ("ac", relleno),
        ("on", sobre),
        ("ac_tx", tema::resolver_tinta_en(relleno, peor, 4.5)),
        // La bola es blanca mientras se distinga del relleno.
        (
            "bola",
            if tema::contraste(Color::WHITE, relleno) >= 3.0 {
                Color::WHITE
            } else {
                sobre
            },
        ),
    ]);
    papeles
}

fn css(papeles: &Papeles) -> String {
    let canal = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    papeles
        .iter()
        .map(|(nombre, c)| {
            let (r, g, b) = (canal(c.r), canal(c.g), canal(c.b));
            if c.a >= 1.0 {
                format!("@define-color bk_{nombre} #{r:02x}{g:02x}{b:02x};\n")
            } else {
                format!(
                    "@define-color bk_{nombre} rgba({r}, {g}, {b}, {:.2});\n",
                    c.a
                )
            }
        })
        .collect()
}

/// Escribe solo si cambia, y de una vez: una app que arranque a media escritura
/// se quedaría con media paleta.
fn poner(ruta: &Path, texto: &str) -> io::Result<()> {
    if std::fs::read_to_string(ruta).is_ok_and(|actual| actual == texto) {
        return Ok(());
    }
    let carpeta = ruta.parent().expect("las rutas cuelgan de HOME");
    std::fs::create_dir_all(carpeta)?;
    let provisional = ruta.with_extension("css.tmp");
    std::fs::write(&provisional, texto)?;
    std::fs::rename(provisional, ruta)
}

/// Si ese `gtk.css` se puede pisar: no existe, es nuestro o es el de Breeze.
/// Uno escrito a mano se respeta.
fn es_nuestro(ruta: &Path) -> io::Result<bool> {
    match std::fs::read_to_string(ruta) {
        Ok(texto) => Ok(texto.starts_with(MARCA) || texto.trim() == BREEZE),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(err),
    }
}

/// Escribe los colores de ahora para GTK 3 y 4 y devuelve el nombre del tema
/// que los lleva. `None` si el tema de BookOS no está instalado.
pub fn escribir(home: &Path, claro: bool, acento: Acento) -> io::Result<Option<String>> {
    let temas = home.join(".local/share/themes");
    let Some(base) = [temas.clone(), PathBuf::from("/usr/share/themes")]
        .into_iter()
        .map(|carpeta| carpeta.join("BookOS-Light-Blue"))
        .find(|tema| tema.join("gtk-4.0/libadwaita/bookos.css").is_file())
    else {
        return Ok(None);
    };
    let paleta = (!tema::alto_contraste())
        .then(|| std::fs::read_to_string(home.join(".config/bookos/palette.json")).ok())
        .flatten()
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok());
    let modo = |claro| css(&papeles(claro, acento, paleta.as_ref()));
    let (de_dia, de_noche) = (modo(true), modo(false));
    let actual = if claro { &de_dia } else { &de_noche };

    let mut huella = DefaultHasher::new();
    (actual, &base).hash(&mut huella);
    let nombre = format!("{PREFIJO}{:016x}", huella.finish());
    for version in ["gtk-3.0", "gtk-4.0"] {
        let hoja = base.join(version).join("base.css");
        let importa = format!("@import url(\"file://{}\");\n\n", hoja.display());
        let destino = temas.join(&nombre).join(version);
        poner(&destino.join("gtk.css"), &format!("{importa}{actual}"))?;
        poner(
            &destino.join("gtk-dark.css"),
            &format!("{importa}{de_noche}"),
        )?;
    }

    let config = home.join(".config");
    let gtk3 = config.join("gtk-3.0/gtk.css");
    // GTK 3 no vuelve a leerlo: con colores dentro, una app abierta se quedaría
    // con los del modo en que arrancó.
    if es_nuestro(&gtk3)? {
        poner(&gtk3, &format!("{MARCA}\n"))?;
    }
    let gtk4 = config.join("gtk-4.0/gtk.css");
    if !es_nuestro(&gtk4)? {
        tracing::info!(
            ?gtk4,
            "hay un gtk.css propio: las apps libadwaita no se tiñen"
        );
        return Ok(Some(nombre));
    }
    let suelta = config.join("gtk-4.0/bookos");
    // Los de ahora van también sin `@media`: GTK anterior a la 4.20 no lo entiende.
    poner(
        &suelta.join("colores.css"),
        &format!(
            "{MARCA}\n{actual}\n@media (prefers-color-scheme: light) {{\n{de_dia}}}\n\
             @media (prefers-color-scheme: dark) {{\n{de_noche}}}\n"
        ),
    )?;
    let origen = base.join("gtk-4.0/libadwaita");
    poner(
        &suelta.join("bookos.css"),
        &std::fs::read_to_string(origen.join("bookos.css"))?,
    )?;
    std::fs::create_dir_all(suelta.join("assets"))?;
    for icono in std::fs::read_dir(origen.join("assets"))? {
        let icono = icono?;
        std::fs::copy(icono.path(), suelta.join("assets").join(icono.file_name()))?;
    }
    poner(
        &gtk4,
        &format!(
            "{MARCA}\n@import url(\"bookos/colores.css\");\n@import url(\"bookos/bookos.css\");\n"
        ),
    )?;
    Ok(Some(nombre))
}

/// Borra los temas vivos anteriores. Las apps abiertas ya tienen el suyo en
/// memoria y han recibido el nombre nuevo.
pub fn limpiar(home: &Path, actual: &str) {
    let Ok(temas) = std::fs::read_dir(home.join(".local/share/themes")) else {
        return;
    };
    for tema in temas.flatten() {
        let nombre = tema.file_name();
        if nombre
            .to_str()
            .is_some_and(|n| n.starts_with(PREFIJO) && n != actual)
            && let Err(err) = std::fs::remove_dir_all(tema.path())
        {
            tracing::warn!(?nombre, "no se pudo borrar un tema GTK viejo: {err}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn color(papeles: &Papeles, nombre: &str) -> Color {
        papeles
            .iter()
            .find(|(n, _)| *n == nombre)
            .expect("papel definido")
            .1
    }

    #[test]
    fn todos_los_acentos_se_leen_en_claro_y_en_oscuro() {
        for acento in Acento::TODOS {
            for claro in [true, false] {
                let p = papeles(claro, acento, None);
                let contraste = |a, b| tema::contraste(color(&p, a), color(&p, b));
                let caso = format!("{} claro={claro}", acento.nombre());
                assert!(contraste("on", "ac") >= 4.5, "botón {caso}");
                assert!(contraste("ac_tx", "bg") >= 4.5, "texto en lienzo {caso}");
                assert!(contraste("ac_tx", "card") >= 4.5, "texto en tarjeta {caso}");
                assert!(contraste("bola", "ac") >= 3.0, "bola {caso}");
            }
        }
    }

    #[test]
    fn una_paleta_incompleta_no_se_usa_a_medias() {
        let paleta = serde_json::json!({ "light": { "bg": "#EBF6F9" } });
        let p = papeles(true, Acento::Azul, Some(&paleta));
        assert_eq!(color(&p, "bg"), hex(0xf2f2f7));
    }

    #[test]
    fn tine_gtk_y_respeta_el_css_escrito_a_mano() {
        let home = std::env::temp_dir().join(format!("bookos-gtk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let pon = |ruta: &str, texto: &str| poner(&home.join(ruta), texto).expect("escribir");
        let lee = |ruta: &str| std::fs::read_to_string(home.join(ruta)).expect("leer");
        let base = ".local/share/themes/BookOS-Light-Blue";
        pon(&format!("{base}/gtk-4.0/libadwaita/bookos.css"), "capa");
        pon(
            &format!("{base}/gtk-4.0/libadwaita/assets/marca.svg"),
            "svg",
        );
        pon(".config/gtk-3.0/gtk.css", "label { color: red; }");
        pon(".config/gtk-4.0/gtk.css", BREEZE);

        let azul = escribir(&home, true, Acento::Azul)
            .expect("escribir los colores")
            .expect("tema instalado");
        let rosa = escribir(&home, true, Acento::Rosa)
            .expect("reescribir los colores")
            .expect("tema instalado");
        assert_ne!(azul, rosa, "sin nombre nuevo GTK 3 no recarga");
        limpiar(&home, &rosa);

        let temas = home.join(".local/share/themes");
        assert!(!temas.join(&azul).exists());
        assert!(temas.join(&rosa).join("gtk-3.0/gtk.css").is_file());
        assert!(temas.join("BookOS-Light-Blue").exists());
        assert_eq!(lee(".config/gtk-3.0/gtk.css"), "label { color: red; }");
        assert!(lee(".config/gtk-4.0/gtk.css").starts_with(MARCA));
        assert!(lee(".config/gtk-4.0/bookos/colores.css").contains("prefers-color-scheme: dark"));
        assert!(
            home.join(".config/gtk-4.0/bookos/assets/marca.svg")
                .is_file()
        );
        std::fs::remove_dir_all(&home).expect("borrar lo de la prueba");
    }
}

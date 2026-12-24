//! Presentación del reloj compartida por el dibujo y su geometría de capa.
use iced_core::alignment::Horizontal;
use iced_core::font::{Family, Weight};
use iced_core::{Color, Element, Font, Length, Theme};
use iced_tiny_skia::Renderer;
use iced_widget::{Space, column, container, row, text};

use crate::bloqueo::{grosor, tono_claro};
use crate::config::{Bloqueo, ColorReloj, DisenoReloj, FormatoReloj};
use crate::{tema, widget};

const FECHA: f32 = 22.0;

pub(crate) fn escala(diseno: DisenoReloj) -> f32 {
    match diseno {
        DisenoReloj::Linea | DisenoReloj::Digital => 1.0,
        DisenoReloj::Compacto => 0.72,
        DisenoReloj::Apilado => 0.72,
        DisenoReloj::Texto => 0.32,
    }
}

pub fn alto(config: &Bloqueo) -> f32 {
    let lineas = if matches!(
        config.reloj_diseno,
        DisenoReloj::Linea | DisenoReloj::Digital | DisenoReloj::Compacto
    ) {
        1.0
    } else {
        2.0
    };
    config.reloj_tamano
        * 1.3
        * (lineas * escala(config.reloj_diseno)
            + if config.reloj_formato == FormatoReloj::Horas12 {
                0.18
            } else {
                0.0
            })
        + if config.fecha { FECHA * 1.3 } else { 0.0 }
}

// añadido en la 0.2.4 -- el reloj es la misma pieza antes y después de iniciar sesión
pub fn vista<'a, Mensaje: 'a>(
    config: &Bloqueo,
    hora: &str,
    fecha: &str,
    es: bool,
    acento: Color,
    medidas: (f32, f32),
    alfa: f32,
) -> Element<'a, Mensaje, Theme, Renderer> {
    vista_con_tinta(config, hora, fecha, es, acento, medidas, alfa, false)
}

/// Lo ancho que sale el bloque: la más larga de sus líneas y su holgura.
// añadido en la 0.2.4 -- aparte de `vista_con_tinta` para saber qué trozo de foto tapa
pub(crate) fn ancho_bloque(
    config: &Bloqueo,
    hora: &str,
    fecha: &str,
    es: bool,
    unidad: f32,
) -> f32 {
    let familia = Family::Name(config.reloj_fuente.familia());
    let (lineas, periodo) = contenido(hora, config.reloj_formato, config.reloj_diseno, es);
    let tamano = config.reloj_tamano * escala(config.reloj_diseno) * unidad;
    let fuente_reloj = Font {
        family: familia,
        weight: grosor(config.reloj_grosor),
        ..Font::DEFAULT
    };
    let fuente_fecha = Font {
        family: familia,
        weight: Weight::Medium,
        ..Font::DEFAULT
    };
    let fecha_tamano = FECHA * unidad;
    let periodo_tamano = config.reloj_tamano * 0.18 * unidad;
    let mut ancho_reloj = lineas
        .iter()
        .map(|linea| widget::ancho_con_fuente_avanzado(linea, tamano, fuente_reloj))
        .fold(0.0_f32, f32::max);
    if let Some(periodo) = periodo {
        ancho_reloj = ancho_reloj.max(widget::ancho_con_fuente_avanzado(
            periodo,
            periodo_tamano,
            fuente_fecha,
        ));
    }
    if config.fecha {
        ancho_reloj = ancho_reloj.max(widget::ancho_con_fuente_avanzado(
            fecha,
            fecha_tamano,
            fuente_fecha,
        ));
    }
    ancho_reloj + 16.0 * unidad
}

/// `oscura`: la foto de detrás es clara y el blanco no se leería. El reloj
/// lleva un tono algo más claro que la fecha, que es más fina.
// añadido en la 0.2.4
#[allow(clippy::too_many_arguments)]
pub(crate) fn vista_con_tinta<'a, Mensaje: 'a>(
    config: &Bloqueo,
    hora: &str,
    fecha: &str,
    es: bool,
    acento: Color,
    (ancho, unidad): (f32, f32),
    alfa: f32,
    oscura: bool,
) -> Element<'a, Mensaje, Theme, Renderer> {
    let familia = Family::Name(config.reloj_fuente.familia());
    let (lineas, periodo) = contenido(hora, config.reloj_formato, config.reloj_diseno, es);
    let tamano = config.reloj_tamano * escala(config.reloj_diseno) * unidad;
    let fuente_reloj = Font {
        family: familia,
        weight: grosor(config.reloj_grosor),
        ..Font::DEFAULT
    };
    let fuente_fecha = Font {
        family: familia,
        weight: Weight::Medium,
        ..Font::DEFAULT
    };
    let fecha_tamano = FECHA * unidad;
    let periodo_tamano = config.reloj_tamano * 0.18 * unidad;
    let ancho_reloj = ancho_bloque(config, hora, fecha, es, unidad).min(ancho);
    let alinear = if config.reloj_x < 0.34 {
        Horizontal::Left
    } else if config.reloj_x > 0.66 {
        Horizontal::Right
    } else {
        Horizontal::Center
    };
    let color_fecha = if oscura {
        tema::hexa(0x0b2226, 1.0)
    } else {
        Color::WHITE
    };
    let color_hora = match config.reloj_color {
        _ if oscura => tema::hexa(0x0b3036, 1.0),
        ColorReloj::Blanco => Color::WHITE,
        ColorReloj::Tono => tono_claro(acento),
    };
    let linea = |contenido: String, tamano, fuente, color| {
        text(contenido)
            .size(tamano)
            .font(fuente)
            .shaping(iced_core::text::Shaping::Advanced)
            .color(color)
            .align_x(alinear)
            .width(Length::Fill)
    };
    let mut reloj = column![].align_x(alinear);
    if config.fecha {
        reloj = reloj.push(linea(
            fecha.to_owned(),
            fecha_tamano,
            fuente_fecha,
            tema::alfa(color_fecha, 0.9 * alfa),
        ));
    }
    for hora in lineas {
        reloj = reloj.push(linea(
            hora,
            tamano,
            fuente_reloj,
            tema::alfa(color_hora, alfa),
        ));
    }
    if let Some(periodo) = periodo {
        reloj = reloj.push(linea(
            periodo.into(),
            periodo_tamano,
            fuente_fecha,
            tema::alfa(color_hora, alfa),
        ));
    }
    // La posición recorre el espacio libre para conservar el anclaje del editor.
    let izquierda = (ancho - ancho_reloj).max(0.0) * config.reloj_x;
    row![
        Space::new().width(izquierda),
        container(reloj).width(ancho_reloj)
    ]
    .into()
}

pub(crate) fn contenido(
    hora: &str,
    formato: FormatoReloj,
    diseno: DisenoReloj,
    es: bool,
) -> (Vec<String>, Option<&'static str>) {
    let cifras = hora
        .split_once(':')
        .and_then(|(h, m)| Some((h.parse::<u8>().ok()?, m.parse::<u8>().ok()?)));
    let Some((h, m)) = cifras.filter(|(h, m)| *h < 24 && *m < 60) else {
        return (vec![hora.to_owned()], None);
    };
    let periodo = (formato == FormatoReloj::Horas12).then_some(if h < 12 { "AM" } else { "PM" });
    let horas = if periodo.is_some() {
        if h % 12 == 0 {
            12
        } else {
            h % 12
        }
    } else {
        h
    };
    let lineas = match diseno {
        DisenoReloj::Linea => vec![if periodo.is_some() {
            format!("{horas}:{m:02}")
        } else {
            format!("{horas:02}:{m:02}")
        }],
        DisenoReloj::Digital => vec![format!("{horas:02} · {m:02}")],
        DisenoReloj::Compacto => vec![format!("{horas}:{m:02}")],
        DisenoReloj::Apilado => vec![format!("{horas:02}"), format!("{m:02}")],
        DisenoReloj::Texto => vec![
            if es && horas == 1 {
                "una".into()
            } else {
                numero(horas, es)
            },
            if es {
                if m == 0 {
                    "en punto".into()
                } else {
                    format!("y {}", numero(m, true))
                }
            } else {
                if m == 0 {
                    "o’clock".into()
                } else {
                    numero(m, false)
                }
            },
        ],
    };
    (lineas, periodo)
}

fn numero(n: u8, es: bool) -> String {
    const ES: [&str; 30] = [
        "cero",
        "uno",
        "dos",
        "tres",
        "cuatro",
        "cinco",
        "seis",
        "siete",
        "ocho",
        "nueve",
        "diez",
        "once",
        "doce",
        "trece",
        "catorce",
        "quince",
        "dieciséis",
        "diecisiete",
        "dieciocho",
        "diecinueve",
        "veinte",
        "veintiuno",
        "veintidós",
        "veintitrés",
        "veinticuatro",
        "veinticinco",
        "veintiséis",
        "veintisiete",
        "veintiocho",
        "veintinueve",
    ];
    const EN: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    let base = if es {
        ES.get(usize::from(n))
    } else {
        EN.get(usize::from(n))
    };
    if let Some(base) = base {
        return (*base).to_owned();
    }
    let decena = if es {
        ["", "", "veinte", "treinta", "cuarenta", "cincuenta"]
    } else {
        ["", "", "twenty", "thirty", "forty", "fifty"]
    }[usize::from(n / 10)];
    if n % 10 == 0 {
        decena.into()
    } else {
        format!(
            "{decena}{}{}",
            if es { " y " } else { "-" },
            numero(n % 10, es)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formatos_conservan_medianoche_mediodia_y_minutos() {
        assert_eq!(
            contenido("06:36", FormatoReloj::Horas24, DisenoReloj::Digital, true).0,
            ["06 · 36"]
        );
        assert_eq!(
            contenido("06:36", FormatoReloj::Horas24, DisenoReloj::Compacto, true).0,
            ["6:36"]
        );

        assert_eq!(
            contenido("00:05", FormatoReloj::Horas12, DisenoReloj::Linea, true),
            (vec!["12:05".into()], Some("AM"))
        );
        assert_eq!(
            contenido("12:00", FormatoReloj::Horas12, DisenoReloj::Apilado, true),
            (vec!["12".into(), "00".into()], Some("PM"))
        );
        assert_eq!(
            contenido("23:59", FormatoReloj::Horas24, DisenoReloj::Texto, true).0,
            vec!["veintitrés", "y cincuenta y nueve"]
        );
        assert_eq!(
            contenido("01:00", FormatoReloj::Horas12, DisenoReloj::Texto, true).0,
            vec!["una", "en punto"]
        );
        assert_eq!(
            contenido("06:36", FormatoReloj::Horas24, DisenoReloj::Texto, false).0,
            vec!["six", "thirty-six"]
        );
    }
}

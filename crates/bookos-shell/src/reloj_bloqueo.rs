//! Presentación del reloj compartida por el dibujo y su geometría de capa.
use crate::config::{Bloqueo, DisenoReloj, FormatoReloj};

pub(crate) fn escala(diseno: DisenoReloj) -> f32 {
    match diseno {
        DisenoReloj::Linea | DisenoReloj::Digital => 1.0,
        DisenoReloj::Compacto => 0.72,
        DisenoReloj::Apilado => 0.72,
        DisenoReloj::Texto => 0.32,
    }
}

pub(crate) fn alto(config: &Bloqueo) -> f32 {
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
        + if config.fecha { 22.0 * 1.3 } else { 0.0 }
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

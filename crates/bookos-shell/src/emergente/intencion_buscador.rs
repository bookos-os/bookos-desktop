//! Enrutador de intenciones en lenguaje natural para el buscador y `@zenith`.
//!
//! Convierte frases escritas en `Meta+Espacio` en búsquedas web, aperturas de
//! URL, controles del escritorio, consultas de estado, cuentas o búsquedas de
//! archivos en 0 ms, sin despertar Python ni esperar a un modelo local.

use crate::apps;
use crate::tema::ModoTema;

use super::t;

/// Buscador o sitio web destino para una búsqueda directa.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MotorWeb {
    Google,
    DuckDuckGo,
    Bing,
    YouTube,
    Wikipedia,
    GitHub,
    Reddit,
    Maps,
    Traductor,
    Amazon,
    Crates,
    Mdn,
}

impl MotorWeb {
    pub fn nombre(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::DuckDuckGo => "DuckDuckGo",
            Self::Bing => "Bing",
            Self::YouTube => "YouTube",
            Self::Wikipedia => "Wikipedia",
            Self::GitHub => "GitHub",
            Self::Reddit => "Reddit",
            Self::Maps => "Google Maps",
            Self::Traductor => t("Traductor de Google", "Google Translate"),
            Self::Amazon => "Amazon",
            Self::Crates => "crates.io",
            Self::Mdn => "MDN",
        }
    }

    pub fn dominio(self) -> &'static str {
        match self {
            Self::Google => "google.com",
            Self::DuckDuckGo => "duckduckgo.com",
            Self::Bing => "bing.com",
            Self::YouTube => "youtube.com",
            Self::Wikipedia => "wikipedia.org",
            Self::GitHub => "github.com",
            Self::Reddit => "reddit.com",
            Self::Maps => "maps.google.com",
            Self::Traductor => "translate.google.com",
            Self::Amazon => t("amazon.es", "amazon.com"),
            Self::Crates => "crates.io",
            Self::Mdn => "developer.mozilla.org",
        }
    }

    pub fn url(self, consulta: &str, idioma: Option<&str>) -> String {
        let q = codificar_url(consulta);
        match self {
            Self::Google => format!("https://www.google.com/search?q={q}"),
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={q}"),
            Self::Bing => format!("https://www.bing.com/search?q={q}"),
            Self::YouTube => format!("https://www.youtube.com/results?search_query={q}"),
            Self::Wikipedia => {
                let lang = t("es", "en");
                format!("https://{lang}.wikipedia.org/w/index.php?search={q}")
            }
            Self::GitHub => format!("https://github.com/search?q={q}"),
            Self::Reddit => format!("https://www.reddit.com/search/?q={q}"),
            Self::Maps => format!("https://www.google.com/maps/search/?api=1&query={q}"),
            Self::Traductor => {
                let tl = idioma.unwrap_or_else(|| t("es", "en"));
                format!("https://translate.google.com/?sl=auto&tl={tl}&text={q}")
            }
            Self::Amazon => {
                let tld = t("es", "com");
                format!("https://www.amazon.{tld}/s?k={q}")
            }
            Self::Crates => format!("https://crates.io/search?q={q}"),
            Self::Mdn => format!("https://developer.mozilla.org/search?q={q}"),
        }
    }
}

/// Cambio absoluto o relativo de brillo o volumen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CambioNivel {
    Absoluto(u8),
    Relativo(i16),
}

/// Intención reconocida a partir de lo escrito.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Intencion {
    BuscarWeb {
        consulta: String,
        motor: MotorWeb,
        idioma: Option<&'static str>,
    },
    AbrirUrl {
        titulo: String,
        url: String,
    },
    Brillo(CambioNivel),
    Volumen(CambioNivel),
    NoMolestar(bool),
    Tema(ModoTema),
    LuzNocturna(bool),
    MantenerDespierto,
    Captura,
    Bloquear,
    Apagar,
    NuevoEscritorio,
    VistaEscritorios,
    AbrirApp(String),
    Estado(&'static str),
    Calcular(String),
    BuscarArchivo {
        nombre: String,
        explicito: bool,
    },
}

/// Codifica todos los bytes fuera del conjunto no reservado de RFC 3986
/// (`A-Za-z0-9-_.~`) como `%XX` en mayúsculas.
pub fn codificar_url(texto: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut salida = String::with_capacity(texto.len() * 3);
    for b in texto.as_bytes() {
        if matches!(b, b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~') {
            salida.push(*b as char);
        } else {
            salida.push('%');
            salida.push(HEX[(b >> 4) as usize] as char);
            salida.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    salida
}

#[derive(Clone, Debug)]
struct Token {
    /// Inicio y fin en bytes sobre el `texto` original (sin puntuación exterior).
    inicio: usize,
    fin: usize,
    /// Forma normalizada sin tildes ni puntuación exterior.
    norm: String,
}

fn es_puntuacion_exterior(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | ';' | ':' | '!' | '?' | '¡' | '¿' | '"' | '\'' | '(' | ')' | '«' | '»'
    )
}

fn tokenizar(texto: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut inicio_crudo: Option<usize> = None;

    let mut empujar = |start: usize, end: usize| {
        let segmento = &texto[start..end];
        let mut s = 0usize;
        let mut e = segmento.len();
        for (idx, ch) in segmento.char_indices() {
            if es_puntuacion_exterior(ch) {
                s = idx + ch.len_utf8();
            } else {
                break;
            }
        }
        while e > s {
            if let Some((idx, ch)) = segmento[s..e].char_indices().next_back()
                && es_puntuacion_exterior(ch)
            {
                e = s + idx;
            } else {
                break;
            }
        }
        if s < e {
            let limpio = &segmento[s..e];
            tokens.push(Token {
                inicio: start + s,
                fin: start + e,
                norm: apps::normalizar(limpio),
            });
        } else if !segmento.is_empty() {
            tokens.push(Token {
                inicio: start,
                fin: end,
                norm: apps::normalizar(segmento),
            });
        }
    };

    for (i, c) in texto.char_indices() {
        if c.is_whitespace() {
            if let Some(start) = inicio_crudo.take() {
                empujar(start, i);
            }
        } else if inicio_crudo.is_none() {
            inicio_crudo = Some(i);
        }
    }
    if let Some(start) = inicio_crudo {
        empujar(start, texto.len());
    }
    tokens
}

fn tramo(texto: &str, tokens: &[Token], desde: usize, hasta: usize) -> String {
    if desde >= hasta || desde >= tokens.len() || hasta > tokens.len() {
        return String::new();
    }
    let inicio = tokens[desde].inicio;
    let fin = tokens[hasta - 1].fin;
    texto[inicio..fin].trim().to_string()
}

fn recorte_vocativo_y_cortesia(texto: &str, mut tokens: Vec<Token>) -> (&str, Vec<Token>) {
    // Quita «oye zenith», «zenith» al principio.
    if tokens.len() >= 2 && tokens[0].norm == "oye" && tokens[1].norm == "zenith" {
        tokens.drain(0..2);
    } else if !tokens.is_empty() && tokens[0].norm == "zenith" {
        tokens.remove(0);
    }
    // Quita «por favor» / «please» al principio o al final.
    if tokens.len() >= 2 && tokens[0].norm == "por" && tokens[1].norm == "favor" {
        tokens.drain(0..2);
    } else if !tokens.is_empty() && tokens[0].norm == "please" {
        tokens.remove(0);
    }
    if tokens.len() >= 2
        && tokens[tokens.len() - 2].norm == "por"
        && tokens[tokens.len() - 1].norm == "favor"
    {
        let len = tokens.len();
        tokens.truncate(len - 2);
    } else if !tokens.is_empty() && tokens[tokens.len() - 1].norm == "please" {
        tokens.pop();
    }
    (texto, tokens)
}

fn dominio_de(url: &str) -> String {
    let sin_esquema = url
        .split_once("://")
        .map_or(url, |(_, resto)| resto);
    let host = sin_esquema
        .split(&['/', '?', '#'][..])
        .next()
        .unwrap_or(sin_esquema);
    if host
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case("www."))
    {
        host[4..].to_string()
    } else {
        host.to_string()
    }
}

fn url_explicita(texto: &str) -> Option<Intencion> {
    for palabra in texto.split_whitespace() {
        let limpia = palabra.trim_start_matches(['(', '[', '"', '\'', '«']);
        let limpia = limpia.trim_end_matches(['.', ',', ';', ')', ']', '!', '?', '"', '\'', '»']);
        let bajo = limpia.to_ascii_lowercase();
        if bajo.starts_with("http://") || bajo.starts_with("https://") {
            let sep = bajo.find("://")?;
            let resto = &bajo[sep + 3..];
            let host = resto.split(&['/', '?', '#'][..]).next().unwrap_or("");
            if !host.is_empty()
                && !host.chars().any(|c| c.is_whitespace() || c.is_control())
                && !limpia.chars().any(char::is_control)
            {
                let url = format!("{}{}", &bajo[..sep], &limpia[sep..]);
                return Some(Intencion::AbrirUrl {
                    titulo: dominio_de(&url),
                    url,
                });
            }
        }
    }
    None
}

fn idioma_codigo(norm: &str) -> Option<&'static str> {
    match norm {
        "ingles" | "english" => Some("en"),
        "espanol" | "castellano" | "spanish" => Some("es"),
        "frances" | "french" => Some("fr"),
        "aleman" | "german" => Some("de"),
        "italiano" | "italian" => Some("it"),
        "portugues" | "portuguese" => Some("pt"),
        "catalan" | "catala" => Some("ca"),
        "japones" | "japanese" => Some("ja"),
        _ => None,
    }
}

fn motor_por_palabras(palabras: &[&str]) -> Option<MotorWeb> {
    match palabras {
        ["google", "maps"] | ["maps"] => Some(MotorWeb::Maps),
        ["google"] => Some(MotorWeb::Google),
        ["youtube"] | ["yt"] => Some(MotorWeb::YouTube),
        ["wikipedia"] | ["wiki"] => Some(MotorWeb::Wikipedia),
        ["github"] | ["gh"] => Some(MotorWeb::GitHub),
        ["reddit"] => Some(MotorWeb::Reddit),
        ["duckduckgo"] | ["ddg"] => Some(MotorWeb::DuckDuckGo),
        ["bing"] => Some(MotorWeb::Bing),
        ["amazon"] => Some(MotorWeb::Amazon),
        ["crates"] | ["crates.io"] => Some(MotorWeb::Crates),
        ["mdn"] => Some(MotorWeb::Mdn),
        ["la", "web"] | ["web"] | ["internet"] => Some(MotorWeb::Google),
        _ => None,
    }
}

fn tiene_cualificador_web_sufijo(norms: &[&str]) -> Option<(usize, MotorWeb)> {
    // Sufijos ordenados de más largos a más cortos.
    const PATRONES: &[(&[&str], MotorWeb)] = &[
        (&["en", "google", "maps"], MotorWeb::Maps),
        (&["on", "google", "maps"], MotorWeb::Maps),
        (&["en", "la", "web"], MotorWeb::Google),
        (&["on", "the", "web"], MotorWeb::Google),
        (&["por", "la", "web"], MotorWeb::Google),
        (&["en", "internet"], MotorWeb::Google),
        (&["por", "internet"], MotorWeb::Google),
        (&["on", "internet"], MotorWeb::Google),
        (&["en", "google"], MotorWeb::Google),
        (&["on", "google"], MotorWeb::Google),
        (&["en", "youtube"], MotorWeb::YouTube),
        (&["on", "youtube"], MotorWeb::YouTube),
        (&["en", "wikipedia"], MotorWeb::Wikipedia),
        (&["on", "wikipedia"], MotorWeb::Wikipedia),
        (&["en", "wiki"], MotorWeb::Wikipedia),
        (&["on", "wiki"], MotorWeb::Wikipedia),
        (&["en", "github"], MotorWeb::GitHub),
        (&["on", "github"], MotorWeb::GitHub),
        (&["en", "reddit"], MotorWeb::Reddit),
        (&["on", "reddit"], MotorWeb::Reddit),
        (&["en", "maps"], MotorWeb::Maps),
        (&["on", "maps"], MotorWeb::Maps),
        (&["en", "duckduckgo"], MotorWeb::DuckDuckGo),
        (&["on", "duckduckgo"], MotorWeb::DuckDuckGo),
        (&["en", "ddg"], MotorWeb::DuckDuckGo),
        (&["on", "ddg"], MotorWeb::DuckDuckGo),
        (&["en", "bing"], MotorWeb::Bing),
        (&["on", "bing"], MotorWeb::Bing),
        (&["en", "amazon"], MotorWeb::Amazon),
        (&["on", "amazon"], MotorWeb::Amazon),
        (&["en", "crates"], MotorWeb::Crates),
        (&["on", "crates"], MotorWeb::Crates),
        (&["en", "crates.io"], MotorWeb::Crates),
        (&["en", "mdn"], MotorWeb::Mdn),
        (&["on", "mdn"], MotorWeb::Mdn),
        (&["online"], MotorWeb::Google),
    ];
    for &(patron, motor) in PATRONES {
        if norms.len() > patron.len() && norms[norms.len() - patron.len()..] == *patron {
            return Some((norms.len() - patron.len(), motor));
        }
    }
    None
}

fn tiene_cualificador_web_prefijo(norms: &[&str]) -> Option<(usize, MotorWeb)> {
    const PATRONES: &[(&[&str], MotorWeb)] = &[
        (&["en", "google", "maps"], MotorWeb::Maps),
        (&["on", "google", "maps"], MotorWeb::Maps),
        (&["en", "la", "web"], MotorWeb::Google),
        (&["on", "the", "web"], MotorWeb::Google),
        (&["por", "la", "web"], MotorWeb::Google),
        (&["en", "internet"], MotorWeb::Google),
        (&["por", "internet"], MotorWeb::Google),
        (&["on", "internet"], MotorWeb::Google),
        (&["en", "google"], MotorWeb::Google),
        (&["on", "google"], MotorWeb::Google),
        (&["en", "youtube"], MotorWeb::YouTube),
        (&["on", "youtube"], MotorWeb::YouTube),
        (&["en", "wikipedia"], MotorWeb::Wikipedia),
        (&["on", "wikipedia"], MotorWeb::Wikipedia),
        (&["en", "wiki"], MotorWeb::Wikipedia),
        (&["on", "wiki"], MotorWeb::Wikipedia),
        (&["en", "github"], MotorWeb::GitHub),
        (&["on", "github"], MotorWeb::GitHub),
        (&["en", "reddit"], MotorWeb::Reddit),
        (&["on", "reddit"], MotorWeb::Reddit),
        (&["en", "maps"], MotorWeb::Maps),
        (&["on", "maps"], MotorWeb::Maps),
        (&["en", "duckduckgo"], MotorWeb::DuckDuckGo),
        (&["on", "duckduckgo"], MotorWeb::DuckDuckGo),
        (&["en", "ddg"], MotorWeb::DuckDuckGo),
        (&["en", "bing"], MotorWeb::Bing),
        (&["on", "bing"], MotorWeb::Bing),
        (&["en", "amazon"], MotorWeb::Amazon),
        (&["on", "amazon"], MotorWeb::Amazon),
        (&["en", "crates"], MotorWeb::Crates),
        (&["on", "crates"], MotorWeb::Crates),
        (&["en", "mdn"], MotorWeb::Mdn),
        (&["on", "mdn"], MotorWeb::Mdn),
        (&["google"], MotorWeb::Google),
        (&["youtube"], MotorWeb::YouTube),
        (&["wikipedia"], MotorWeb::Wikipedia),
        (&["wiki"], MotorWeb::Wikipedia),
        (&["github"], MotorWeb::GitHub),
        (&["reddit"], MotorWeb::Reddit),
        (&["maps"], MotorWeb::Maps),
        (&["duckduckgo"], MotorWeb::DuckDuckGo),
        (&["ddg"], MotorWeb::DuckDuckGo),
        (&["bing"], MotorWeb::Bing),
        (&["amazon"], MotorWeb::Amazon),
        (&["crates"], MotorWeb::Crates),
        (&["mdn"], MotorWeb::Mdn),
    ];
    for &(patron, motor) in PATRONES {
        if norms.len() > patron.len() && norms[..patron.len()] == *patron {
            let mut salto = patron.len();
            if salto < norms.len() && matches!(norms[salto], "for" | "sobre" | "acerca") {
                salto += 1;
            }
            if salto < norms.len() {
                return Some((salto, motor));
            }
        }
    }
    None
}

fn es_pista_archivo(norm: &str, crudo: &str) -> bool {
    if matches!(
        norm,
        "archivo"
            | "archivos"
            | "carpeta"
            | "carpetas"
            | "documento"
            | "documentos"
            | "fichero"
            | "ficheros"
            | "pdf"
            | "llamado"
            | "llamada"
            | "file"
            | "files"
            | "folder"
            | "folders"
    ) {
        return true;
    }
    tiene_extension_archivo(crudo)
}

fn tiene_extension_archivo(crudo: &str) -> bool {
    let Some((_, ext)) = crudo.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "txt"
            | "pdf"
            | "rs"
            | "py"
            | "js"
            | "ts"
            | "toml"
            | "json"
            | "yaml"
            | "yml"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "svg"
            | "sh"
            | "conf"
            | "log"
            | "zip"
            | "tar"
            | "gz"
            | "docx"
            | "xlsx"
            | "odt"
            | "csv"
    )
}

fn es_palabra_interrogativa(norm: &str) -> bool {
    matches!(
        norm,
        "que"
            | "como"
            | "cual"
            | "cuales"
            | "cuando"
            | "donde"
            | "quien"
            | "quienes"
            | "cuanto"
            | "cuanta"
            | "cuantos"
            | "what"
            | "how"
            | "why"
            | "who"
            | "when"
            | "where"
            | "which"
    )
}

fn intentar_busqueda_web(texto: &str, tokens: &[Token], permitir_atajos: bool) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();

    // 1. Traducción directa: «traduce X [al inglés]» / «translate X [to spanish]»
    if matches!(norms[0], "traduce" | "traducir" | "translate") && tokens.len() >= 2 {
        let mut fin = tokens.len();
        let mut idioma = None;
        if tokens.len() >= 4 && matches!(norms[tokens.len() - 2], "al" | "a" | "to" | "into")
            && let Some(cod) = idioma_codigo(norms[tokens.len() - 1])
        {
            idioma = Some(cod);
            fin = tokens.len() - 2;
        }
        let consulta = tramo(texto, tokens, 1, fin);
        if !consulta.is_empty() {
            return Some(Intencion::BuscarWeb {
                consulta,
                motor: MotorWeb::Traductor,
                idioma,
            });
        }
    }

    // 2. Verbo directo de Google: «googlea X» / «guglea X»
    if matches!(norms[0], "googlea" | "guglea") && tokens.len() >= 2 {
        let consulta = tramo(texto, tokens, 1, tokens.len());
        if !consulta.is_empty() {
            return Some(Intencion::BuscarWeb {
                consulta,
                motor: MotorWeb::Google,
                idioma: None,
            });
        }
    }

    // 3. Rutas en Google Maps: «cómo llegar a X», «ruta a X», «directions to X»
    let inicio_maps = if norms.len() >= 4 && norms[0] == "como" && norms[1] == "llegar" && norms[2] == "a" {
        Some(3)
    } else if norms.len() >= 3
        && ((norms[0] == "ruta" && matches!(norms[1], "a" | "hacia"))
            || (norms[0] == "directions" && norms[1] == "to"))
    {
        Some(2)
    } else {
        None
    };
    if let Some(desde) = inicio_maps {
        let consulta = tramo(texto, tokens, desde, tokens.len());
        if !consulta.is_empty() {
            return Some(Intencion::BuscarWeb {
                consulta,
                motor: MotorWeb::Maps,
                idioma: None,
            });
        }
    }

    // 4. Reproducir en YouTube: «pon X en youtube» / «reproduce X en youtube» / «play X on youtube»
    if matches!(norms[0], "pon" | "ponme" | "reproduce" | "play")
        && let Some((fin, MotorWeb::YouTube)) = tiene_cualificador_web_sufijo(&norms)
    {
        let consulta = tramo(texto, tokens, 1, fin);
        if !consulta.is_empty() {
            return Some(Intencion::BuscarWeb {
                consulta,
                motor: MotorWeb::YouTube,
                idioma: None,
            });
        }
    }

    // 5. Verbo de búsqueda + cualificador web (delante o detrás) o pregunta/frase larga
    let verbo_len = if norms.len() >= 2 && norms[0] == "look" && norms[1] == "up" {
        Some(2)
    } else if matches!(
        norms[0],
        "busca" | "buscar" | "buscame" | "investiga" | "consulta" | "mira" | "search" | "lookup" | "find"
    ) {
        Some(1)
    } else {
        None
    };

    if let Some(vlen) = verbo_len {
        let resto_norms = &norms[vlen..];
        // 5a. Cualificador justo después del verbo: «busca en la web rust async»
        if let Some((salto, motor)) = tiene_cualificador_web_prefijo(resto_norms) {
            let consulta = tramo(texto, tokens, vlen + salto, tokens.len());
            if !consulta.is_empty() {
                return Some(Intencion::BuscarWeb {
                    consulta,
                    motor,
                    idioma: None,
                });
            }
        }
        // 5b. Cualificador al final: «busca rust async en la web»
        if let Some((fin_rel, motor)) = tiene_cualificador_web_sufijo(resto_norms) {
            let consulta = tramo(texto, tokens, vlen, vlen + fin_rel);
            if !consulta.is_empty() {
                return Some(Intencion::BuscarWeb {
                    consulta,
                    motor,
                    idioma: None,
                });
            }
        }
        // 5c. «busca <pregunta o >=4 palabras>» sin indicio de archivo local
        if !matches!(norms[0], "find" | "mira") && !resto_norms.is_empty() {
            let hay_pista_archivo = tokens[vlen..]
                .iter()
                .any(|t| es_pista_archivo(&t.norm, &texto[t.inicio..t.fin]));
            if !hay_pista_archivo {
                let es_pregunta = resto_norms.iter().any(|n| es_palabra_interrogativa(n));
                if es_pregunta || resto_norms.len() >= 4 {
                    let consulta = tramo(texto, tokens, vlen, tokens.len());
                    if !consulta.is_empty() {
                        return Some(Intencion::BuscarWeb {
                            consulta,
                            motor: MotorWeb::Google,
                            idioma: None,
                        });
                    }
                }
            }
        }
    }

    // 6. Atajo directo con nombre de motor (solo dentro de `@zenith`)
    if permitir_atajos
        && tokens.len() >= 2
        && let Some(motor) = motor_por_palabras(&[norms[0]])
    {
        let consulta = tramo(texto, tokens, 1, tokens.len());
        if !consulta.is_empty() {
            return Some(Intencion::BuscarWeb {
                consulta,
                motor,
                idioma: None,
            });
        }
    }

    None
}

fn es_tld_web(tld: &str) -> bool {
    matches!(
        tld,
        "com"
            | "org"
            | "net"
            | "es"
            | "io"
            | "dev"
            | "app"
            | "ai"
            | "gov"
            | "edu"
            | "eu"
            | "uk"
            | "de"
            | "fr"
            | "cat"
            | "social"
            | "gg"
            | "tv"
            | "co"
            | "info"
            | "xyz"
    )
}

fn intentar_dominio_o_sitio(texto: &str, tokens: &[Token]) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();

    let (con_verbo, desde) = if norms.len() >= 3
        && matches!(norms[0], "entra" | "ve" | "ir" | "go")
        && matches!(norms[1], "en" | "a" | "to")
    {
        (true, 2)
    } else if norms.len() >= 2
        && matches!(norms[0], "abre" | "abrir" | "entra" | "open" | "visit")
    {
        (true, 1)
    } else {
        (false, 0)
    };

    let resto = &tokens[desde..];
    if resto.is_empty() {
        return None;
    }

    // Dominio desnudo de un solo token: `github.com`, `www.example.org`, `docs.rs/iced`
    if resto.len() == 1 {
        let crudo = &texto[resto[0].inicio..resto[0].fin];
        if !crudo.contains(char::is_whitespace) && !crudo.starts_with('/') && crudo.contains('.') {
            let sin_ruta = crudo.split('/').next().unwrap_or(crudo);
            let tiene_ruta = crudo.contains('/');
            if !sin_ruta.starts_with('.')
                && !sin_ruta.ends_with('.')
                && !sin_ruta.contains("..")
                && let Some((_, tld)) = sin_ruta.rsplit_once('.')
            {
                let tld_bajo = tld.to_ascii_lowercase();
                let dominio_conocido = sin_ruta.eq_ignore_ascii_case("docs.rs");
                let prefijo_www = sin_ruta.to_ascii_lowercase().starts_with("www.");
                let tld_valido = es_tld_web(&tld_bajo) || dominio_conocido || prefijo_www;
                if tld_valido
                    && (tiene_ruta
                        || dominio_conocido
                        || prefijo_www
                        || !tiene_extension_archivo(sin_ruta))
                {
                    let url = format!("https://{crudo}");
                    return Some(Intencion::AbrirUrl {
                        titulo: dominio_de(&url),
                        url,
                    });
                }
            }
        }
    }

    if con_verbo {
        let sitio = resto.iter().map(|t| t.norm.as_str()).collect::<Vec<_>>();
        let conocido = match sitio.as_slice() {
            ["youtube"] => Some(("YouTube", "https://www.youtube.com/")),
            ["gmail"] | ["correo", "google"] => Some(("Gmail", "https://mail.google.com/")),
            ["drive"] | ["google", "drive"] => Some(("Google Drive", "https://drive.google.com/")),
            ["github"] => Some(("GitHub", "https://github.com/")),
            ["wikipedia"] => Some(("Wikipedia", "https://es.wikipedia.org/")),
            ["reddit"] => Some(("Reddit", "https://www.reddit.com/")),
            ["maps"] | ["google", "maps"] => Some(("Google Maps", "https://maps.google.com/")),
            ["traductor"] | ["translate"] | ["google", "translate"] => {
                Some(("Google Translate", "https://translate.google.com/"))
            }
            ["chatgpt"] => Some(("ChatGPT", "https://chatgpt.com/")),
            ["claude"] => Some(("Claude", "https://claude.ai/")),
            ["netflix"] => Some(("Netflix", "https://www.netflix.com/")),
            ["twitch"] => Some(("Twitch", "https://www.twitch.tv/")),
            ["whatsapp", "web"] => Some(("WhatsApp Web", "https://web.whatsapp.com/")),
            ["google", "calendar"] | ["calendario", "google"] => {
                Some(("Google Calendar", "https://calendar.google.com/"))
            }
            _ => None,
        };
        if let Some((titulo, url)) = conocido {
            return Some(Intencion::AbrirUrl {
                titulo: titulo.to_string(),
                url: url.to_string(),
            });
        }
    }

    None
}

fn extraer_numero(tokens: &[Token]) -> Option<u16> {
    for tok in tokens {
        let limpio = tok.norm.trim_end_matches('%');
        if !limpio.is_empty()
            && limpio.chars().all(|c| c.is_ascii_digit())
            && let Ok(n) = limpio.parse::<u16>()
        {
            return Some(n);
        }
    }
    None
}

fn intentar_control_sistema(tokens: &[Token], solo_con_verbo: bool) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();
    let contiene = |palabras: &[&str]| norms.iter().any(|n| palabras.contains(n));
    let tiene_frase = |a: &str, b: &str| norms.windows(2).any(|w| w == [a, b]);
    let tiene_frase3 = |a: &str, b: &str, c: &str| norms.windows(3).any(|w| w == [a, b, c]);

    let tiene_verbo = contiene(&[
        "pon", "ponme", "ajusta", "cambia", "sube", "subir", "aumenta", "baja", "bajar",
        "reduce", "oscurece", "activa", "activar", "enciende", "encender", "desactiva",
        "desactivar", "quita", "quitar", "apaga", "apagar", "silencia", "silenciar", "mute",
        "mutea", "haz", "hacer", "saca", "toma", "bloquea", "bloquear", "reinicia", "reiniciar",
        "suspende", "suspender", "cierra", "crea", "crear", "nuevo", "set", "turn", "enable",
        "disable", "increase", "raise", "decrease", "lower", "dim", "take", "lock", "shut",
        "restart", "new", "manten", "mantener", "keep",
    ]);

    if solo_con_verbo && (!tiene_verbo || tokens.len() < 2) {
        return None;
    }

    // 1. Brillo
    if contiene(&["brillo", "brightness"]) && !contiene(&["automatico", "automatica", "auto"]) {
        if contiene(&["maximo", "max", "tope", "full"]) {
            return Some(Intencion::Brillo(CambioNivel::Absoluto(100)));
        }
        if contiene(&["minimo", "min"]) {
            return Some(Intencion::Brillo(CambioNivel::Absoluto(5)));
        }
        let n = extraer_numero(tokens);
        if contiene(&["sube", "subir", "aumenta", "aumentar", "mas", "increase", "raise", "up"]) {
            let paso = n.unwrap_or(10).clamp(1, 100) as i16;
            return Some(Intencion::Brillo(CambioNivel::Relativo(paso)));
        }
        if contiene(&[
            "baja", "bajar", "reduce", "reducir", "menos", "oscurece", "decrease", "lower", "dim",
            "down",
        ]) {
            let paso = n.unwrap_or(10).clamp(1, 100) as i16;
            return Some(Intencion::Brillo(CambioNivel::Relativo(-paso)));
        }
        if let Some(v) = n {
            return Some(Intencion::Brillo(CambioNivel::Absoluto(v.clamp(5, 100) as u8)));
        }
    }

    // 2. Volumen / silencio
    if contiene(&["silencia", "silenciar", "mute", "mutea"])
        || tiene_frase3("quita", "el", "sonido")
        || tiene_frase3("quita", "el", "volumen")
        || tiene_frase("sin", "sonido")
    {
        return Some(Intencion::Volumen(CambioNivel::Absoluto(0)));
    }
    if contiene(&["volumen", "volume", "sonido", "audio"]) {
        if contiene(&["maximo", "max", "tope", "full"]) {
            return Some(Intencion::Volumen(CambioNivel::Absoluto(100)));
        }
        if contiene(&["minimo", "min", "silencio", "muted"]) {
            return Some(Intencion::Volumen(CambioNivel::Absoluto(0)));
        }
        let n = extraer_numero(tokens);
        if contiene(&["sube", "subir", "aumenta", "aumentar", "mas", "increase", "raise", "up"]) {
            let paso = n.unwrap_or(10).clamp(1, 100) as i16;
            return Some(Intencion::Volumen(CambioNivel::Relativo(paso)));
        }
        if contiene(&["baja", "bajar", "reduce", "reducir", "menos", "decrease", "lower", "down"]) {
            let paso = n.unwrap_or(10).clamp(1, 100) as i16;
            return Some(Intencion::Volumen(CambioNivel::Relativo(-paso)));
        }
        if let Some(v) = n {
            return Some(Intencion::Volumen(CambioNivel::Absoluto(v.min(100) as u8)));
        }
    }

    // 3. No molestar
    if tiene_frase("no", "molestar") || tiene_frase3("do", "not", "disturb") || contiene(&["dnd"]) {
        let apagar = contiene(&[
            "quita", "quitar", "desactiva", "desactivar", "apaga", "apagar", "deja", "sal", "off",
            "disable", "stop",
        ]);
        return Some(Intencion::NoMolestar(!apagar));
    }

    // 4. Tema
    if tiene_frase("modo", "oscuro") || tiene_frase("tema", "oscuro") || tiene_frase("dark", "mode") {
        return Some(Intencion::Tema(ModoTema::Oscuro));
    }
    if tiene_frase("modo", "claro") || tiene_frase("tema", "claro") || tiene_frase("light", "mode") {
        return Some(Intencion::Tema(ModoTema::Claro));
    }
    if tiene_frase("tema", "automatico")
        || tiene_frase("modo", "automatico")
        || tiene_frase("auto", "theme")
        || tiene_frase("automatic", "theme")
    {
        return Some(Intencion::Tema(ModoTema::Automatico));
    }

    // 5. Luz nocturna
    if tiene_frase("luz", "nocturna") || tiene_frase("night", "light") {
        let apagar = contiene(&[
            "quita", "quitar", "desactiva", "desactivar", "apaga", "apagar", "off", "disable",
        ]);
        let encender = contiene(&[
            "pon", "ponme", "activa", "activar", "enciende", "encender", "on", "enable",
        ]);
        if apagar {
            return Some(Intencion::LuzNocturna(false));
        }
        if encender || !solo_con_verbo {
            return Some(Intencion::LuzNocturna(true));
        }
    }

    // 6. Mantener despierto
    if tiene_frase("mantener", "despierto")
        || tiene_frase("manten", "despierto")
        || tiene_frase("keep", "awake")
        || tiene_frase3("no", "apagues", "la")
        || (!solo_con_verbo && contiene(&["cafeina", "caffeine"]))
    {
        return Some(Intencion::MantenerDespierto);
    }

    // 7. Captura de pantalla
    if tiene_frase("haz", "captura")
        || tiene_frase3("haz", "una", "captura")
        || tiene_frase("hacer", "captura")
        || tiene_frase("saca", "captura")
        || tiene_frase3("saca", "una", "captura")
        || tiene_frase("captura", "pantalla")
        || tiene_frase3("captura", "de", "pantalla")
        || tiene_frase3("take", "a", "screenshot")
        || tiene_frase("take", "screenshot")
        || (!solo_con_verbo && contiene(&["screenshot"]))
    {
        return Some(Intencion::Captura);
    }

    // 8. Bloquear sesión
    if tiene_frase("bloquea", "pantalla")
        || tiene_frase3("bloquea", "la", "pantalla")
        || tiene_frase3("bloquea", "la", "sesion")
        || tiene_frase("lock", "screen")
        || tiene_frase("lock", "session")
        || (!solo_con_verbo && contiene(&["bloquea", "bloquear"]))
    {
        return Some(Intencion::Bloquear);
    }

    // 9. Apagar / reiniciar / cerrar sesión
    if tiene_frase3("apaga", "el", "equipo")
        || tiene_frase3("apaga", "el", "ordenador")
        || tiene_frase3("apaga", "el", "pc")
        || tiene_frase3("reinicia", "el", "equipo")
        || tiene_frase3("reinicia", "el", "ordenador")
        || tiene_frase3("reinicia", "el", "pc")
        || tiene_frase("cerrar", "sesion")
        || tiene_frase("shut", "down")
        || tiene_frase("log", "out")
        || (!solo_con_verbo && contiene(&["apagar", "reiniciar", "suspender", "restart", "shutdown"]))
    {
        return Some(Intencion::Apagar);
    }

    // 10. Escritorios
    if tiene_frase("nuevo", "escritorio")
        || tiene_frase3("crea", "un", "escritorio")
        || tiene_frase("new", "desktop")
    {
        return Some(Intencion::NuevoEscritorio);
    }
    if tiene_frase3("vista", "de", "escritorios") || tiene_frase("desktops", "overview") {
        return Some(Intencion::VistaEscritorios);
    }

    None
}

fn intentar_estado(tokens: &[Token]) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();
    let contiene = |palabras: &[&str]| norms.iter().any(|n| palabras.contains(n));

    if contiene(&["bateria", "battery"]) {
        return Some(Intencion::Estado("bateria"));
    }
    if contiene(&["hora", "time"]) || (contiene(&["fecha", "date"]) && tokens.len() <= 4) {
        return Some(Intencion::Estado("hora"));
    }
    if contiene(&["memoria", "ram", "memory"]) && tokens.len() <= 6 {
        return Some(Intencion::Estado("memoria"));
    }
    if contiene(&["cpu", "procesador", "processor"]) && tokens.len() <= 6 {
        return Some(Intencion::Estado("cpu"));
    }
    if contiene(&["gpu", "grafica"]) && tokens.len() <= 6 {
        return Some(Intencion::Estado("gpu"));
    }
    if (contiene(&["red", "wifi", "internet", "network"]) && contiene(&["estado", "conectado", "tengo", "hay", "status", "connected"]))
        || (tokens.len() <= 2 && contiene(&["wifi", "red"]))
    {
        return Some(Intencion::Estado("red"));
    }
    None
}

fn intentar_calculo(texto: &str, tokens: &[Token], solo_con_frase_o_pct: bool) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();
    let prefijo = if norms.len() >= 3
        && ((norms[0] == "cuanto" && norms[1] == "es") || (norms[0] == "what" && norms[1] == "is"))
    {
        2
    } else if norms.len() >= 2 && matches!(norms[0], "calcula" | "calcular" | "calculate" | "compute") {
        1
    } else {
        0
    };

    let resto = &tokens[prefijo..];
    if resto.is_empty() {
        return None;
    }

    // Porcentaje natural: «15% de 200» o «15 % de 200» o «15% of 200»
    let resto_norms: Vec<&str> = resto.iter().map(|t| t.norm.as_str()).collect();
    if resto_norms.len() == 3
        && resto_norms[0].ends_with('%')
        && matches!(resto_norms[1], "de" | "of")
    {
        let x = resto_norms[0].trim_end_matches('%').replace(',', ".");
        let y = resto_norms[2].replace(',', ".");
        if x.parse::<f64>().is_ok() && y.parse::<f64>().is_ok() {
            return Some(Intencion::Calcular(format!("({x}/100)*{y}")));
        }
    }
    if resto_norms.len() == 4
        && resto_norms[1] == "%"
        && matches!(resto_norms[2], "de" | "of")
    {
        let x = resto_norms[0].replace(',', ".");
        let y = resto_norms[3].replace(',', ".");
        if x.parse::<f64>().is_ok() && y.parse::<f64>().is_ok() {
            return Some(Intencion::Calcular(format!("({x}/100)*{y}")));
        }
    }

    if solo_con_frase_o_pct && prefijo == 0 {
        return None;
    }

    let expr = tramo(texto, tokens, prefijo, tokens.len())
        .trim_end_matches('?')
        .trim()
        .to_string();
    let compacta: String = expr.chars().filter(|c| !c.is_whitespace()).collect();
    let es_cuenta = !compacta.is_empty()
        && compacta
            .chars()
            .all(|c| c.is_ascii_digit() || "+-*/^%().,xX×÷".contains(c))
        && compacta.chars().any(|c| c.is_ascii_digit())
        && compacta.chars().skip(1).any(|c| "+-*/^%xX×÷".contains(c));

    es_cuenta.then_some(Intencion::Calcular(expr))
}

fn intentar_abrir_app(texto: &str, tokens: &[Token]) -> Option<Intencion> {
    if tokens.len() < 2 {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();
    if !matches!(
        norms[0],
        "abre" | "abrir" | "inicia" | "iniciar" | "lanza" | "lanzar" | "ejecuta" | "ejecutar" | "open" | "launch" | "start"
    ) {
        return None;
    }
    if tokens[1..]
        .iter()
        .any(|t| es_pista_archivo(&t.norm, &texto[t.inicio..t.fin]))
    {
        return None;
    }
    let mut i = 1;
    while i < tokens.len()
        && matches!(
            norms[i],
            "el" | "la" | "los" | "las" | "un" | "una" | "the" | "app" | "aplicacion" | "programa"
        )
    {
        i += 1;
    }
    if i >= tokens.len() {
        return None;
    }
    let nombre = tramo(texto, tokens, i, tokens.len());
    (!nombre.is_empty()).then_some(Intencion::AbrirApp(nombre))
}

fn intentar_archivo(texto: &str, tokens: &[Token]) -> Option<Intencion> {
    if tokens.is_empty() {
        return None;
    }
    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();

    // 1. «... llamado X» / «... llamada X»
    if let Some(pos) = norms.iter().position(|n| matches!(*n, "llamado" | "llamada")) {
        let nombre = tramo(texto, tokens, pos + 1, tokens.len());
        if !nombre.is_empty() {
            return Some(Intencion::BuscarArchivo {
                nombre,
                explicito: true,
            });
        }
        return None;
    }

    // 2. «dónde está X» / «dónde tengo X» / «where is X»
    let inicio_donde = if norms.len() >= 3
        && matches!(norms[0], "donde" | "where")
        && matches!(norms[1], "esta" | "tengo" | "is")
    {
        Some(2)
    } else {
        None
    };

    let inicio = if let Some(i) = inicio_donde {
        i
    } else if matches!(
        norms[0],
        "busca" | "buscar" | "buscame" | "encuentra" | "encontrar" | "abre" | "abrir" | "find" | "open"
    ) {
        1
    } else {
        return None;
    };

    if inicio >= tokens.len() {
        return None;
    }

    let mut i = inicio;
    let mut explicito = false;
    while i < tokens.len() {
        if matches!(
            norms[i],
            "el" | "un" | "la" | "una" | "los" | "las" | "the" | "a" | "an" | "de" | "of" | "mi" | "my"
        ) {
            i += 1;
            continue;
        }
        if matches!(
            norms[i],
            "archivo" | "archivos" | "carpeta" | "carpetas" | "documento" | "documentos" | "fichero" | "file" | "folder"
        ) {
            explicito = true;
            i += 1;
            continue;
        }
        break;
    }

    if i >= tokens.len() {
        return None;
    }

    let resto_len = tokens.len() - i;
    let con_extension = tokens[i..]
        .iter()
        .any(|t| tiene_extension_archivo(&texto[t.inicio..t.fin]));
    if con_extension {
        explicito = true;
    }

    if inicio_donde.is_some() && !explicito && resto_len > 3 {
        return None;
    }
    if matches!(norms[0], "abre" | "abrir" | "open") && !explicito {
        return None;
    }
    if !explicito && resto_len > 3 {
        return None;
    }

    let nombre = tramo(texto, tokens, i, tokens.len());
    (!nombre.is_empty()).then_some(Intencion::BuscarArchivo { nombre, explicito })
}

/// Interpreta una frase completa escrita en el ámbito de `@zenith`.
pub fn interpretar(texto: &str) -> Option<Intencion> {
    let texto = texto.trim();
    if texto.is_empty() {
        return None;
    }
    let (_, tokens) = recorte_vocativo_y_cortesia(texto, tokenizar(texto));
    if tokens.is_empty() {
        return None;
    }

    if let Some(url) = url_explicita(texto) {
        return Some(url);
    }
    if let Some(web) = intentar_busqueda_web(texto, &tokens, true) {
        return Some(web);
    }
    if let Some(sitio) = intentar_dominio_o_sitio(texto, &tokens) {
        return Some(sitio);
    }
    if let Some(control) = intentar_control_sistema(&tokens, false) {
        return Some(control);
    }
    if let Some(estado) = intentar_estado(&tokens) {
        return Some(estado);
    }
    if let Some(calculo) = intentar_calculo(texto, &tokens, false) {
        return Some(calculo);
    }
    if let Some(app) = intentar_abrir_app(texto, &tokens) {
        return Some(app);
    }
    intentar_archivo(texto, &tokens)
}

/// Subconjunto conservador para `Ambito::Todo`: solo promueve frases
/// inequívocas sin pisar búsquedas normales de aplicaciones, ajustes o archivos.
pub fn interpretar_directo(texto: &str) -> Option<Intencion> {
    let texto = texto.trim();
    if texto.is_empty() || texto.starts_with('>') || texto.starts_with('@') {
        return None;
    }
    let (_, tokens) = recorte_vocativo_y_cortesia(texto, tokenizar(texto));
    if tokens.is_empty() {
        return None;
    }

    if let Some(url) = url_explicita(texto) {
        return Some(url);
    }
    if let Some(web) = intentar_busqueda_web(texto, &tokens, false) {
        return Some(web);
    }
    if let Some(sitio) = intentar_dominio_o_sitio(texto, &tokens) {
        return Some(sitio);
    }
    if let Some(control) = intentar_control_sistema(&tokens, true) {
        return Some(control);
    }
    intentar_calculo(texto, &tokens, true)
}

/// El nombre en «busca un archivo llamado X», «abre la carpeta X», «encuentra X».
/// Devuelve `None` para peticiones web, URLs o controles del sistema.
#[cfg(test)]
pub fn archivo_pedido(texto: &str) -> Option<&str> {
    let trimmed = texto.trim();
    if trimmed.is_empty() {
        return None;
    }
    let tokens = tokenizar(trimmed);
    let (_, tokens) = recorte_vocativo_y_cortesia(trimmed, tokens);
    if tokens.is_empty() {
        return None;
    }
    if url_explicita(trimmed).is_some()
        || intentar_busqueda_web(trimmed, &tokens, true).is_some()
        || intentar_dominio_o_sitio(trimmed, &tokens).is_some()
        || intentar_control_sistema(&tokens, false).is_some()
    {
        return None;
    }

    let norms: Vec<&str> = tokens.iter().map(|t| t.norm.as_str()).collect();
    if let Some(pos) = norms.iter().position(|n| matches!(*n, "llamado" | "llamada")) {
        let inicio = tokens.get(pos + 1)?.inicio;
        let fin = tokens.last()?.fin;
        let slice = trimmed[inicio..fin].trim();
        return (!slice.is_empty()).then_some(slice);
    }

    let inicio = if norms.len() >= 3
        && matches!(norms[0], "donde" | "where")
        && matches!(norms[1], "esta" | "tengo" | "is")
    {
        2
    } else if matches!(
        norms[0],
        "busca" | "buscar" | "buscame" | "encuentra" | "encontrar" | "abre" | "abrir" | "find" | "open"
    ) {
        1
    } else {
        return None;
    };

    let mut i = inicio;
    let mut explicito = false;
    while i < tokens.len() {
        if matches!(
            norms[i],
            "el" | "un" | "la" | "una" | "los" | "las" | "the" | "a" | "an" | "de" | "of" | "mi" | "my"
        ) {
            i += 1;
            continue;
        }
        if matches!(
            norms[i],
            "archivo" | "archivos" | "carpeta" | "carpetas" | "documento" | "documentos" | "fichero" | "file" | "folder"
        ) {
            explicito = true;
            i += 1;
            continue;
        }
        break;
    }
    let tok_inicio = tokens.get(i)?;
    let tok_fin = tokens.last()?;
    let slice = trimmed[tok_inicio.inicio..tok_fin.fin].trim();
    if slice.is_empty() {
        return None;
    }
    let con_extension = tokens[i..]
        .iter()
        .any(|t| tiene_extension_archivo(&trimmed[t.inicio..t.fin]));
    if matches!(norms[0], "abre" | "abrir" | "open") && !explicito && !con_extension {
        return None;
    }
    if !explicito && !con_extension && (tokens.len() - i) > 3 {
        return None;
    }
    Some(slice)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn busquedas_web_en_espanol_e_ingles() {
        assert_eq!(
            interpretar("busca rust async en la web"),
            Some(Intencion::BuscarWeb {
                consulta: "rust async".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca en la web cómo instalar fedora"),
            Some(Intencion::BuscarWeb {
                consulta: "cómo instalar fedora".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca música lofi en youtube"),
            Some(Intencion::BuscarWeb {
                consulta: "música lofi".into(),
                motor: MotorWeb::YouTube,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca wayland en wikipedia"),
            Some(Intencion::BuscarWeb {
                consulta: "wayland".into(),
                motor: MotorWeb::Wikipedia,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca iced en github"),
            Some(Intencion::BuscarWeb {
                consulta: "iced".into(),
                motor: MotorWeb::GitHub,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca café cerca en google maps"),
            Some(Intencion::BuscarWeb {
                consulta: "café cerca".into(),
                motor: MotorWeb::Maps,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("googlea tokio rust"),
            Some(Intencion::BuscarWeb {
                consulta: "tokio rust".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("traduce buenos días al inglés"),
            Some(Intencion::BuscarWeb {
                consulta: "buenos días".into(),
                motor: MotorWeb::Traductor,
                idioma: Some("en"),
            })
        );
        assert_eq!(
            interpretar("search rust async on the web"),
            Some(Intencion::BuscarWeb {
                consulta: "rust async".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("yt lofi beats"),
            Some(Intencion::BuscarWeb {
                consulta: "lofi beats".into(),
                motor: MotorWeb::YouTube,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("wiki linux"),
            Some(Intencion::BuscarWeb {
                consulta: "linux".into(),
                motor: MotorWeb::Wikipedia,
                idioma: None,
            })
        );
        assert_eq!(
            interpretar("busca cómo compilar rust en linux"),
            Some(Intencion::BuscarWeb {
                consulta: "cómo compilar rust en linux".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
    }

    #[test]
    fn urls_directas_y_dominios() {
        assert_eq!(
            interpretar("https://docs.rs/iced"),
            Some(Intencion::AbrirUrl {
                titulo: "docs.rs".into(),
                url: "https://docs.rs/iced".into(),
            })
        );
        assert_eq!(
            interpretar("abre github.com"),
            Some(Intencion::AbrirUrl {
                titulo: "github.com".into(),
                url: "https://github.com".into(),
            })
        );
        assert_eq!(
            interpretar("entra en youtube"),
            Some(Intencion::AbrirUrl {
                titulo: "YouTube".into(),
                url: "https://www.youtube.com/".into(),
            })
        );
        assert_eq!(
            interpretar("ve a docs.rs/iced"),
            Some(Intencion::AbrirUrl {
                titulo: "docs.rs".into(),
                url: "https://docs.rs/iced".into(),
            })
        );
    }

    #[test]
    fn nombres_de_archivo_no_se_confunden_con_urls() {
        for caso in ["notas.md", "main.rs", "script.sh", "informe.pdf"] {
            assert!(!matches!(interpretar(caso), Some(Intencion::AbrirUrl { .. })), "{caso}");
            assert!(
                !matches!(interpretar_directo(caso), Some(Intencion::AbrirUrl { .. })),
                "{caso}"
            );
        }
        assert_eq!(
            interpretar("busca un archivo llamado BookOS-HIG"),
            Some(Intencion::BuscarArchivo {
                nombre: "BookOS-HIG".into(),
                explicito: true,
            })
        );
        assert_eq!(
            interpretar("abre la carpeta Descargas"),
            Some(Intencion::BuscarArchivo {
                nombre: "Descargas".into(),
                explicito: true,
            })
        );
    }

    #[test]
    fn codificacion_url_segura() {
        assert_eq!(
            MotorWeb::Google.url("c++ 'hola'; rm -rf & $(id) ñá", None),
            "https://www.google.com/search?q=c%2B%2B%20%27hola%27%3B%20rm%20-rf%20%26%20%24%28id%29%20%C3%B1%C3%A1"
        );
    }

    #[test]
    fn controles_del_sistema() {
        assert_eq!(
            interpretar("pon el brillo al 40"),
            Some(Intencion::Brillo(CambioNivel::Absoluto(40)))
        );
        assert_eq!(
            interpretar("sube el brillo"),
            Some(Intencion::Brillo(CambioNivel::Relativo(10)))
        );
        assert_eq!(
            interpretar("baja el brillo 20"),
            Some(Intencion::Brillo(CambioNivel::Relativo(-20)))
        );
        assert_eq!(
            interpretar("pon el volumen al 50%"),
            Some(Intencion::Volumen(CambioNivel::Absoluto(50)))
        );
        assert_eq!(
            interpretar("silencia el sonido"),
            Some(Intencion::Volumen(CambioNivel::Absoluto(0)))
        );
        assert_eq!(
            interpretar("activa no molestar"),
            Some(Intencion::NoMolestar(true))
        );
        assert_eq!(
            interpretar("quita no molestar"),
            Some(Intencion::NoMolestar(false))
        );
        assert_eq!(
            interpretar("pon modo oscuro"),
            Some(Intencion::Tema(ModoTema::Oscuro))
        );
        assert_eq!(
            interpretar("enciende la luz nocturna"),
            Some(Intencion::LuzNocturna(true))
        );
        assert_eq!(interpretar("haz una captura"), Some(Intencion::Captura));
        assert_eq!(interpretar("bloquea la pantalla"), Some(Intencion::Bloquear));
    }

    #[test]
    fn estado_y_calculos_naturales() {
        assert_eq!(
            interpretar("cuánta batería me queda"),
            Some(Intencion::Estado("bateria"))
        );
        assert_eq!(interpretar("qué hora es"), Some(Intencion::Estado("hora")));
        assert_eq!(
            interpretar("cuánto es 15% de 200"),
            Some(Intencion::Calcular("(15/100)*200".into()))
        );
        assert_eq!(
            interpretar("calcula 2+3*4"),
            Some(Intencion::Calcular("2+3*4".into()))
        );
    }

    #[test]
    fn seguridad_utf8_con_tildes() {
        assert_eq!(
            interpretar("búscame programación en la web"),
            Some(Intencion::BuscarWeb {
                consulta: "programación".into(),
                motor: MotorWeb::Google,
                idioma: None,
            })
        );
        assert_eq!(
            archivo_pedido("abre la carpeta Imágenes"),
            Some("Imágenes")
        );
        assert_eq!(
            archivo_pedido("busca un archivo llamado programación.rs"),
            Some("programación.rs")
        );
        assert_eq!(archivo_pedido("busca rust async en la web"), None);
    }

    #[test]
    fn interpretar_directo_no_secuestra_palabras_sueltas() {
        assert_eq!(interpretar_directo("brillo"), None);
        assert_eq!(interpretar_directo("volumen"), None);
        assert_eq!(interpretar_directo("wiki linux"), None);
        assert_eq!(interpretar_directo("maps madrid"), None);
        assert!(matches!(
            interpretar_directo("pon el brillo al 40"),
            Some(Intencion::Brillo(CambioNivel::Absoluto(40)))
        ));
        assert!(matches!(
            interpretar_directo("busca rust async en la web"),
            Some(Intencion::BuscarWeb { .. })
        ));
    }
}

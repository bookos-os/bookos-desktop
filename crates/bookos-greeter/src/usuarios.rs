use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use bookos_shell::tema::{Acento, Tema};
use bookos_shell::{Config, ConfigBloqueo, Efectos, EncajeFondo, Superficies};
use iced::Color;
use iced::widget::image::Handle;
use image::GenericImageView;

const MAX_CONF: u64 = 64 * 1024;
const MAX_IMAGEN: u64 = 32 * 1024 * 1024;
/// Lado máximo que se decodifica. Lo publicado lo escribe el usuario, y sin
/// tope un PNG de 30000×30000 dejaría sin memoria la pantalla de acceso.
const MAX_LADO: u32 = 8192;

/// Los colores dinámicos que BookOS Settings saca del fondo de pantalla.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paleta {
    pub acento: Color,
    pub sobre_acento: Color,
    /// El tono claro de la paleta, para teñir el reloj.
    pub claro: Color,
}

impl Paleta {
    /// De `palette.css`, que trae un bloque por tema con los mismos nombres.
    // 0.1.1
    pub fn leer(css: &str, tema: Tema) -> Option<Self> {
        let (marca, tono) = match tema {
            Tema::Claro => (":root.light-mode{", "--accent-container"),
            Tema::Oscuro => (":root.dark-mode{", "--blue"),
        };
        let bloque = css.split_once(marca)?.1.split('}').next()?;
        let color = |nombre: &str| {
            let valor = bloque
                .split(';')
                .find_map(|par| par.trim().strip_prefix(nombre)?.strip_prefix(":#"))?;
            let rgb = u32::from_str_radix(valor.trim(), 16).ok()?;
            (valor.trim().len() == 6).then(|| bookos_shell::tema::hex(rgb))
        };
        Some(Self {
            acento: color("--blue")?,
            sobre_acento: color("--on-accent")?,
            claro: color(tono)?,
        })
    }
}

pub struct Apariencia {
    pub paleta: Option<Paleta>,
    pub tema: Tema,
    pub acento: Acento,
    pub bloqueo: ConfigBloqueo,
    pub escala: Option<f64>,
    pub efectos_reducidos: bool,
    pub superficies: Superficies,
    pub cristal_transparencia: u8,
    pub alto_contraste: bool,
    pub fondo: Option<PathBuf>,
    pub fondo_encaje: EncajeFondo,
    pub teclado: Option<String>,
}

pub struct Persona {
    pub cuenta: String,
    pub nombre: String,
    pub foto: Option<Handle>,
    pub miniatura: Option<Handle>,
    pub apariencia: Apariencia,
}

impl Persona {
    // 0.1.1
    pub fn nueva(cuenta: &str, nombre: &str, uid: Option<u32>, publicado: &Path) -> Self {
        let carpeta = uid.and_then(|uid| carpeta_de(publicado, cuenta, uid));
        let propio = |archivo: &str, tope: u64| {
            let (carpeta, uid) = (carpeta.as_deref()?, uid?);
            publicado_valido(&carpeta.join(archivo), uid, tope)
        };
        let config = propio("panel.conf", MAX_CONF)
            .and_then(|ruta| Some((std::fs::read_to_string(&ruta).ok()?, ruta)))
            .map_or_else(Config::default, |(texto, ruta)| {
                Config::desde_texto(&texto, &ruta)
            });
        let fondo = propio(
            match config.tema {
                Tema::Claro => "fondo-claro",
                Tema::Oscuro => "fondo-oscuro",
            },
            MAX_IMAGEN,
        );
        let foto = propio("avatar", MAX_IMAGEN)
            .or_else(|| {
                let ruta = PathBuf::from(format!("/var/lib/AccountsService/icons/{cuenta}"));
                ruta.is_file().then_some(ruta)
            })
            .and_then(|ruta| bookos_shell::bloqueo::foto_circular(ruta.to_str()?));
        Self {
            cuenta: cuenta.into(),
            nombre: nombre.into(),
            miniatura: foto.as_ref().and_then(miniatura),
            foto,
            apariencia: Apariencia {
                paleta: propio("palette.css", MAX_CONF)
                    .and_then(|ruta| std::fs::read_to_string(ruta).ok())
                    .and_then(|css| Paleta::leer(&css, config.tema)),
                tema: config.tema,
                acento: config.acento,
                bloqueo: config.bloqueo,
                escala: config.escala,
                efectos_reducidos: config.efectos == Efectos::Reducidos,
                superficies: config.superficies,
                cristal_transparencia: config.cristal_transparencia,
                alto_contraste: config.alto_contraste,
                fondo,
                fondo_encaje: config.fondo_encaje,
                teclado: config
                    .teclado
                    .map(|t| t.trim().to_lowercase())
                    .filter(|t| !t.is_empty()),
            },
        }
    }

    // 0.1.1
    pub fn iniciales(&self) -> String {
        self.nombre
            .split_whitespace()
            .filter_map(|palabra| palabra.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    }
}

// 0.1.1
pub fn raiz_publicada() -> PathBuf {
    std::env::var_os("BOOKOS_APARIENCIA_PUBLICA").map_or_else(
        || PathBuf::from(bookos_shell::APARIENCIA_PUBLICA),
        PathBuf::from,
    )
}

// 0.1.1
pub fn leer() -> Vec<Persona> {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    let publicado = raiz_publicada();
    listables(&passwd)
        .into_iter()
        .map(|(cuenta, uid, nombre)| Persona::nueva(&cuenta, &nombre, Some(uid), &publicado))
        .collect()
}

pub use bookos_shell::bloqueo::listables;

/// La carpeta publicada solo vale si es de quien dice ser. La raíz admite
/// escritura de cualquiera, así que el nombre de la carpeta no prueba nada.
// 0.1.1
fn carpeta_de(publicado: &Path, cuenta: &str, uid: u32) -> Option<PathBuf> {
    let carpeta = publicado.join(cuenta);
    let datos = std::fs::symlink_metadata(&carpeta).ok()?;
    (datos.is_dir() && datos.uid() == uid).then_some(carpeta)
}

// 0.1.1
pub fn publicado_valido(ruta: &Path, uid: u32, tope: u64) -> Option<PathBuf> {
    let datos = std::fs::symlink_metadata(ruta).ok()?;
    (datos.is_file() && datos.uid() == uid && datos.len() <= tope).then(|| ruta.to_path_buf())
}

// 0.1.1
fn miniatura(foto: &Handle) -> Option<Handle> {
    let Handle::Rgba {
        width,
        height,
        pixels,
        ..
    } = foto
    else {
        return None;
    };
    let origen = image::RgbaImage::from_raw(*width, *height, pixels.to_vec())?;
    // La lista dibuja el avatar a ~50 px. Reducir ahí la foto de 440 en cada
    // fotograma, con el filtro bilineal de tiny-skia, la deja con dientes.
    let lado = 128;
    let reducida =
        image::imageops::resize(&origen, lado, lado, image::imageops::FilterType::Triangle);
    Some(Handle::from_rgba(lado, lado, reducida.into_raw()))
}

/// Lado de una losa del fondo, en unidades de iced.
const LOSA: u32 = 256;

/// El fondo ya recortado, al tamaño físico de la ventana y partido en losas.
///
/// Al tamaño físico para que dibujarlo sea copiar y no reescalar. En losas
/// porque iced descarta las primitivas que no tocan la zona dañada, pero una
/// imagen la pinta siempre entera: con el fondo en una pieza, cada fotograma
/// de la lente costaba 50 ms a 2880×1800 aunque solo cambiase la lista.
#[derive(Clone)]
pub struct Fondo {
    /// Por filas: cada losa con su ancho y su alto en unidades de iced.
    pub losas: Vec<Vec<(Handle, f32, f32)>>,
}

type ClaveCache = (PathBuf, u32, u32, u32, bool, u8);
/// El último fondo cargado, para no volver a decodificarlo si se pide igual.
/// Uno solo: con seis, cada fondo que ya no se ve seguía ocupando sus 20,7 MB
/// (2880×1800×4), incluida la carga provisional a 1280×800 del arranque.
static CACHE_FONDOS: std::sync::Mutex<Option<(ClaveCache, Fondo)>> = std::sync::Mutex::new(None);

fn encaje_codigo(encaje: EncajeFondo) -> u8 {
    match encaje {
        EncajeFondo::Rellenar => 0,
        EncajeFondo::Ajustar => 1,
        EncajeFondo::Ancho => 2,
        EncajeFondo::Centrar => 3,
        EncajeFondo::Estirar => 4,
    }
}

// 0.1.1
// modificado en la 0.2.0 -- sin copias intermedias del fondo y caché de uno
pub fn cargar_fondo(
    ruta: &Path,
    (ancho, alto): (u32, u32),
    densidad: f32,
    automatico: bool,
    encaje: EncajeFondo,
) -> Option<Fondo> {
    let clave = (
        ruta.to_path_buf(),
        ancho,
        alto,
        (densidad * 100.0).round() as u32,
        automatico,
        encaje_codigo(encaje),
    );
    if let Ok(guard) = CACHE_FONDOS.lock()
        && let Some((k, fondo)) = guard.as_ref()
        && *k == clave
    {
        return Some(fondo.clone());
    }
    let mut lector = image::ImageReader::open(ruta)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut limites = image::Limits::default();
    limites.max_image_width = Some(MAX_LADO);
    limites.max_image_height = Some(MAX_LADO);
    lector.limits(limites);
    let imagen = lector.decode().ok()?.to_rgba8();
    if automatico {
        bookos_shell::tema::actualizar_acento_del_fondo(imagen.as_raw());
    }
    let (w, h) = imagen.dimensions();
    let entero = match encaje {
        EncajeFondo::Rellenar => {
            let escala = (ancho as f32 / w as f32).max(alto as f32 / h as f32);
            let (rw, rh) = (
                ((ancho as f32 / escala) as u32).clamp(1, w),
                ((alto as f32 / escala) as u32).clamp(1, h),
            );
            // Sin copia si ya viene al tamaño de la pantalla; si no, el original se
            // suelta en cuanto existe la versión escalada. Antes vivían a la vez el
            // original, la escalada y las losas: tres fondos enteros de memoria.
            if (w, h) == (ancho, alto) {
                imagen
            } else {
                let recorte =
                    image::imageops::crop_imm(&imagen, (w - rw) / 2, (h - rh) / 2, rw, rh);
                if (rw, rh) == (ancho, alto) {
                    recorte.to_image()
                } else {
                    image::imageops::resize(
                        &*recorte,
                        ancho,
                        alto,
                        image::imageops::FilterType::Triangle,
                    )
                }
            }
        }
        EncajeFondo::Estirar => {
            if (w, h) == (ancho, alto) {
                imagen
            } else {
                image::imageops::resize(
                    &imagen,
                    ancho,
                    alto,
                    image::imageops::FilterType::Triangle,
                )
            }
        }
        EncajeFondo::Ajustar | EncajeFondo::Ancho | EncajeFondo::Centrar => {
            let escala = match encaje {
                EncajeFondo::Ajustar => (ancho as f64 / w as f64).min(alto as f64 / h as f64),
                EncajeFondo::Ancho => ancho as f64 / w as f64,
                EncajeFondo::Centrar => 1.0,
                _ => unreachable!(),
            };
            let eje = |img: f64, pant: f64| {
                let escalada = img * escala;
                let visible = escalada.min(pant);
                let (de_img, de_pant) = (visible / escalada, visible / pant);
                (
                    ((1.0 - de_img) / 2.0 * img).round() as u32,
                    (de_img * img).round().max(1.0) as u32,
                    ((1.0 - de_pant) / 2.0 * pant).round() as i64,
                    (de_pant * pant).round().max(1.0) as u32,
                )
            };
            let (ix, iw, px, pw) = eje(f64::from(w), f64::from(ancho));
            let (iy, ih, py, ph) = eje(f64::from(h), f64::from(alto));
            let recorte =
                image::imageops::crop_imm(&imagen, ix.min(w.saturating_sub(1)), iy.min(h.saturating_sub(1)), iw.min(w), ih.min(h));
            let trozo = if (recorte.width(), recorte.height()) == (pw, ph) {
                recorte.to_image()
            } else {
                image::imageops::resize(
                    &*recorte,
                    pw,
                    ph,
                    image::imageops::FilterType::Triangle,
                )
            };
            let mut lienzo = image::RgbaImage::from_pixel(ancho, alto, image::Rgba([0, 0, 0, 255]));
            image::imageops::replace(&mut lienzo, &trozo, px, py);
            lienzo
        }
    };
    let lado = ((LOSA as f32 * densidad).round() as u32).max(1);
    let raw = entero.as_raw();
    let stride = (ancho * 4) as usize;
    let losas = (0..alto)
        .step_by(lado as usize)
        .map(|y| {
            let alto_losa = lado.min(alto - y);
            (0..ancho)
                .step_by(lado as usize)
                .map(|x| {
                    let ancho_losa = lado.min(ancho - x);
                    let bytes_fila = (ancho_losa * 4) as usize;
                    let mut buf = Vec::with_capacity(bytes_fila * alto_losa as usize);
                    for fila_y in y..(y + alto_losa) {
                        let inicio = fila_y as usize * stride + (x * 4) as usize;
                        buf.extend_from_slice(&raw[inicio..inicio + bytes_fila]);
                    }
                    (
                        Handle::from_rgba(ancho_losa, alto_losa, buf),
                        ancho_losa as f32 / densidad,
                        alto_losa as f32 / densidad,
                    )
                })
                .collect()
        })
        .collect();
    drop(entero);
    let fondo = Fondo { losas };
    if let Ok(mut guard) = CACHE_FONDOS.lock() {
        *guard = Some((clave, fondo.clone()));
    }
    Some(fondo)
}

// 0.1.1
pub fn fondo_por_defecto(tema: Tema) -> Option<PathBuf> {
    let claro = tema == Tema::Claro;
    let familia = bookos_shell::fondos::por_defecto(claro)?;
    let ruta = if claro { familia.claro } else { familia.oscuro };
    let raster = ruta.with_extension("png");
    Some(if raster.is_file() { raster } else { ruta })
}

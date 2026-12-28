use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
    // modificado en la 0.2.4 -- una sola letra, como en el bloqueo
    pub fn inicial(&self) -> String {
        self.nombre.chars().take(1).collect::<String>().to_uppercase()
    }

    /// Su acento, esté o no elegida: en la fila cada avatar lleva el suyo.
    // añadido en la 0.2.4
    pub fn acento(&self) -> Color {
        let ap = &self.apariencia;
        ap.paleta
            .map_or_else(|| ap.acento.color_en(ap.tema == Tema::Claro), |p| p.acento)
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
    // Los vecinos de la fila se dibujan a ~112 px. Reducir ahí la foto de 440 en cada
    // fotograma, con el filtro bilineal de tiny-skia, la deja con dientes.
    let lado = 128;
    let reducida =
        image::imageops::resize(&origen, lado, lado, image::imageops::FilterType::Triangle);
    Some(Handle::from_rgba(lado, lado, reducida.into_raw()))
}

/// Lado de una losa del fondo, en unidades de iced.
const LOSA: u32 = 256;

/// Cuántos píxeles de pantalla caben en uno de la copia desenfocada. Un
/// desenfoque de 13 lógicos no deja detalle más fino que eso, y a tamaño
/// entero tardaría 64 veces más.
const REDUCCION: u32 = 8;
/// El desenfoque del cristal, en lógicos: el que da el mismo resultado que el
/// Kawase del compositor en la maqueta.
const DESENFOQUE: f32 = 13.0;

/// Cómo se termina el fondo para que se lea encima.
#[derive(Clone, Copy, PartialEq)]
pub struct Acabado {
    pub claro: bool,
    /// Sin velo es como lo pinta la sesión: lo pide el relevo.
    pub velo: bool,
    /// La adaptación del material (`tema::adaptacion_cristal`), si es cristal.
    pub cristal: Option<f32>,
    /// Píxeles físicos por unidad lógica.
    pub px: f32,
}

/// El fondo ya recortado, al tamaño físico de la ventana y partido en losas.
///
/// Al tamaño físico para que dibujarlo sea copiar y no reescalar. En losas
/// porque iced descarta las primitivas que no tocan la zona dañada, pero una
/// imagen la pinta siempre entera: con el fondo en una pieza, cada fotograma
/// de la fila costaba 50 ms a 2880×1800 aunque solo cambiase la fila.
///
/// El velo va dentro de los píxeles: como capa aparte, cada zona repintada
/// pagaría una mezcla translúcida además de la copia.
#[derive(Clone)]
pub struct Fondo {
    /// Por filas: cada losa con su ancho y su alto en unidades de iced.
    pub losas: Vec<Vec<(Handle, f32, f32)>>,
    muestra: Arc<image::RgbaImage>,
    cristal: Option<Arc<image::RgbaImage>>,
}

impl Fondo {
    // añadido en la 0.2.4
    pub fn con_cristal(&self) -> bool {
        self.cristal.is_some()
    }

    /// ¿Se lee mal el blanco en esta zona (`x, y, ancho, alto`, de 0 a 1)?
    // añadido en la 0.2.4
    pub fn pide_tinta_oscura(&self, zona: [f32; 4]) -> bool {
        contraste_blanco(&self.muestra, zona, 1.0) < 3.0
    }

    /// El trozo de cristal que va detrás de una superficie, con sus esquinas ya
    /// recortadas: iced no redondea las imágenes en tiny-skia (solo el
    /// `clip_bounds`, que es un rectángulo). Medidas en píxeles físicos.
    // añadido en la 0.2.4
    pub fn vidrio(
        &self,
        (x, y): (i32, i32),
        (ancho, alto): (u32, u32),
        radio: f32,
        velo: Color,
    ) -> Option<Handle> {
        let cristal = self.cristal.as_ref()?;
        let (w, h) = cristal.dimensions();
        // Las columnas se repiten en cada fila: se calculan una vez.
        let eje = |origen: i32, n: u32, tope: u32| -> Vec<(u32, u32, f32)> {
            (0..n)
                .map(|i| {
                    let v = ((origen as f32 + i as f32 + 0.5) / REDUCCION as f32 - 0.5)
                        .clamp(0.0, (tope - 1) as f32);
                    let base = v as u32;
                    (base, (base + 1).min(tope - 1), v.fract())
                })
                .collect()
        };
        let (columnas, filas) = (eje(x, ancho, w), eje(y, alto, h));
        let tinte = [velo.r, velo.g, velo.b].map(|c| c * velo.a * 255.0);
        let queda = 1.0 - velo.a;
        let (medio_w, medio_h) = (ancho as f32 / 2.0, alto as f32 / 2.0);
        let radio = radio.min(medio_w).min(medio_h);
        let mut buf = Vec::with_capacity((ancho * alto * 4) as usize);
        for (j, &(y0, y1, ty)) in filas.iter().enumerate() {
            let dy = ((j as f32 + 0.5 - medio_h).abs() - (medio_h - radio)).max(0.0);
            for (i, &(x0, x1, tx)) in columnas.iter().enumerate() {
                let esquinas = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)]
                    .map(|(x, y)| cristal.get_pixel(x, y).0);
                for (c, tinte) in tinte.iter().enumerate() {
                    let [a, b, d, e] = esquinas.map(|p| f32::from(p[c]));
                    let (arriba, abajo) = (a + (b - a) * tx, d + (e - d) * tx);
                    let detras = arriba + (abajo - arriba) * ty;
                    buf.push((detras * queda + tinte).round() as u8);
                }
                let dx = ((i as f32 + 0.5 - medio_w).abs() - (medio_w - radio)).max(0.0);
                let dentro = (radio - dx.hypot(dy) + 0.5).clamp(0.0, 1.0);
                buf.push((dentro * 255.0).round() as u8);
            }
        }
        Some(Handle::from_rgba(ancho, alto, buf))
    }
}

/// El contraste del blanco sobre la luminancia media de una zona. `tras` es lo
/// que deja pasar un velo negro que aún no está pintado.
// añadido en la 0.2.4
fn contraste_blanco(imagen: &image::RgbaImage, [x, y, w, h]: [f32; 4], tras: f32) -> f32 {
    let (ancho, alto) = imagen.dimensions();
    let tramo = |de: f32, largo: f32, tope: u32| {
        let ini = ((de.clamp(0.0, 1.0) * tope as f32) as u32).min(tope - 1);
        let fin = (((de + largo).clamp(0.0, 1.0) * tope as f32).ceil() as u32).clamp(ini + 1, tope);
        ini..fin
    };
    let (xs, ys) = (tramo(x, w, ancho), tramo(y, h, alto));
    let lineal = |c: u8| {
        let c = f32::from(c) / 255.0 * tras;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let cuantos = (xs.len() * ys.len()) as f32;
    let suma: f32 = ys
        .flat_map(|y| xs.clone().map(move |x| (x, y)))
        .map(|(x, y)| {
            let [r, g, b, _] = imagen.get_pixel(x, y).0;
            0.2126 * lineal(r) + 0.7152 * lineal(g) + 0.0722 * lineal(b)
        })
        .sum();
    1.05 / (suma / cuantos + 0.05)
}

/// Oscurece lo justo para que se lea el blanco. En claro solo abajo, donde
/// están el nombre y el campo; y si la foto es tan clara que ni así, se aclara
/// el pie y la tinta va oscura.
// añadido en la 0.2.4
fn velar(imagen: &mut image::RgbaImage, claro: bool) {
    let (ancho, alto) = imagen.dimensions();
    let rampa = |y: f32, de: f32, a: f32| ((y - de) / (a - de)).clamp(0.0, 1.0);
    let muy_clara = claro
        && contraste_blanco(
            &image::imageops::thumbnail(imagen, 96, 60),
            [0.3, 0.66, 0.4, 0.29],
            0.62,
        ) < 3.0;
    for (y, fila) in imagen
        .as_mut()
        .chunks_exact_mut(ancho as usize * 4)
        .enumerate()
    {
        let y = y as f32 / alto as f32;
        let (color, alfa) = match (claro, muy_clara) {
            (false, _) => (0.0, 0.22),
            (true, false) => (0.0, 0.38 * rampa(y, 0.45, 0.73)),
            (true, true) => (255.0, 0.30 * rampa(y, 0.80, 0.91)),
        };
        if alfa == 0.0 {
            continue;
        }
        let tabla: [u8; 256] =
            std::array::from_fn(|c| (c as f32 * (1.0 - alfa) + color * alfa).round() as u8);
        for pixel in fila.chunks_exact_mut(4) {
            for canal in &mut pixel[..3] {
                *canal = tabla[usize::from(*canal)];
            }
        }
    }
}

/// La copia desenfocada con las cuentas del shader del compositor
/// (`desenfoque.rs`): aquí no hay compositor que desenfoque lo de detrás.
// añadido en la 0.2.4
fn esmerilar(imagen: &image::RgbaImage, claro: bool, adaptacion: f32, px: f32) -> image::RgbaImage {
    let (w, h) = imagen.dimensions();
    let chica = image::imageops::thumbnail(
        imagen,
        w.div_ceil(REDUCCION).max(1),
        h.div_ceil(REDUCCION).max(1),
    );
    let mut copia = image::imageops::blur(&chica, DESENFOQUE * px / REDUCCION as f32);
    let pesos = [0.2126, 0.7152, 0.0722];
    let media = |c: [f32; 3]| c[0] * pesos[0] + c[1] * pesos[1] + c[2] * pesos[2];
    let tinte = if claro { 1.0 } else { 0.85 };
    let k = 2.0 * adaptacion;
    for pixel in copia.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let c = [r, g, b].map(|c| f32::from(c) / 255.0);
        let luma = media(c);
        let vivo = c.map(|c| (luma + (c - luma) * 1.5).clamp(0.0, 1.0) * tinte);
        let fin = if claro {
            let m = media(vivo);
            let r = (1.0 - m / k.max(0.001)).max(0.0);
            let t = adaptacion * r * r / (1.0 - m).max(0.001);
            vivo.map(|c| c + (1.0 - c) * t)
        } else {
            let g = media(vivo.map(|c| c.powf(2.2))).max(0.0).powf(1.0 / 2.2);
            let r = (1.0 - (tinte - g) / (k * tinte).max(0.001)).max(0.0);
            let t = (g - adaptacion * tinte * r * r) / g.max(0.001);
            vivo.map(|c| c * t)
        };
        let [r, g, b] = fin.map(|c| (c * 255.0).round().clamp(0.0, 255.0) as u8);
        pixel.0 = [r, g, b, a];
    }
    copia
}

type ClaveCache = (PathBuf, u32, u32, u32, bool, u8, Acabado);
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
// modificado en la 0.2.4 -- sale con el velo y la copia del cristal hechos
pub fn cargar_fondo(
    ruta: &Path,
    (ancho, alto): (u32, u32),
    densidad: f32,
    automatico: bool,
    encaje: EncajeFondo,
    acabado: Acabado,
) -> Option<Fondo> {
    let clave = (
        ruta.to_path_buf(),
        ancho,
        alto,
        (densidad * 100.0).round() as u32,
        automatico,
        encaje_codigo(encaje),
        acabado,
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
    let mut entero = match encaje {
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
    if acabado.velo {
        velar(&mut entero, acabado.claro);
    }
    let muestra = Arc::new(image::imageops::thumbnail(&entero, 96, 60));
    let cristal = acabado
        .cristal
        .map(|adaptacion| Arc::new(esmerilar(&entero, acabado.claro, adaptacion, acabado.px)));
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
    let fondo = Fondo {
        losas,
        muestra,
        cristal,
    };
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

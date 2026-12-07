# Código relevante

Reproducción literal de las piezas que definen el material. Los números de línea
del encabezado de cada bloque corresponden al archivo original en el momento de
la auditoría. No se ha reordenado ni resumido nada dentro de los bloques.

Índice:

1. `crates/bookos-comp/src/desenfoque.rs` (completo)
2. `crates/bookos-shell/src/tema.rs` — estado del material, opacidad, colores
3. `crates/bookos-shell/src/config.rs` — `Superficies` y parseo
4. `crates/bookos-comp/src/ajustes.rs` — contrato D-Bus y aplicación
5. `crates/bookos-comp/src/shell.rs` — zonas de cristal
6. `crates/bookos-comp/src/backend/mod.rs` — preparación, firma y orden
7. `crates/bookos-shell/src/dock.rs` — fondo del dock
8. `crates/bookos-shell/src/emergente/control.rs` — tarjeta común
9. `crates/bookos-shell/src/bloqueo.rs` — fondo de bloqueo
10. `crates/bookos-shell/src/actividad.rs` — isla
11. `crates/bookos-shell/tests/cristal.rs` — pruebas del material
12. `../BookOS-Settings/src/modules/pages/desktop.js` — vista previa
13. `../BookOS-HIG/HIG-IA.md` — reglas y pendientes

---

## 1. `crates/bookos-comp/src/desenfoque.rs`

```rust
//! El fondo esmerilado que va detrás del panel, el dock y las emergentes.
//!
//! Es el primer efecto que se hace **en la GPU** y no rasterizando en CPU, y el
//! motivo de que se haga aquí y no dentro del shell: para desenfocar hace falta
//! lo que ya está pintado debajo, y eso solo existe en el framebuffer del
//! compositor. El shell dibuja en su propio buffer y no ve el escritorio.
//!
//! ## Cómo se desenfoca sin una segunda pasada
//!
//! Lo caro de un desenfoque gaussiano son las muestras: un radio grande a
//! resolución completa son cientos de lecturas por píxel. Aquí se usa el truco
//! de siempre: se copia la franja del framebuffer a una textura, se generan sus
//! **mipmaps** —que es un promediado por hardware, gratis—, se fija ese nivel
//! como base de la textura y el shader toma nueve muestras sobre él. El
//! resultado es un desenfoque amplio con el coste de nueve lecturas sobre una
//! textura ocho veces más pequeña.
//!
//! El precio es que la copia obliga a repintar la franja siempre que cambie
//! algo debajo, y eso lo sabe el llamante, no este módulo: aquí solo se dice
//! que el elemento cambió cuando se le avisa.
//!
//! ## Por qué la textura vive en el compositor y no en el elemento
//!
//! Los elementos de render se construyen y se tiran en **cada frame**. Una
//! textura de la anchura de la pantalla creada y destruida sesenta veces por
//! segundo es una asignación de GPU por frame; guardándola fuera se crea una
//! vez y se reutiliza mientras la franja no cambie de tamaño.

use std::cell::RefCell;
use std::rc::Rc;

use smithay::backend::renderer::Texture;
use smithay::backend::renderer::element::{Element, Id, Kind, RenderElement};
use smithay::backend::renderer::gles::{
    GlesError, GlesRenderer, GlesTexProgram, GlesTexture, Uniform, ffi,
};
use smithay::backend::renderer::utils::{CommitCounter, OpaqueRegions};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform};

/// El shader del desenfoque.
///
/// GLSL ES **1.00**, que es lo que compila Smithay: nada de `textureLod` ni de
/// `textureSize`, que son de la 3.00. El nivel reducido no se pide desde aquí
/// sino con `GL_TEXTURE_BASE_LEVEL` al preparar la textura; ver [`NIVEL`].
///
/// La línea `//_DEFINES_` es obligatoria y va con el guion bajo del final:
/// Smithay la sustituye por sus `#define` antes de compilar, y sin ella —o con
/// el nombre mal escrito— el shader no compila y no dice por qué.
const FRAGMENTO: &str = r#"#version 100

//_DEFINES_

precision mediump float;
uniform sampler2D tex;
uniform float alpha;
varying vec2 v_coords;

// Separación entre muestras, ya en coordenadas de textura: el shader no puede
// preguntar el tamaño de la textura en GLSL ES 1.00.
uniform vec2 paso;
// Cuánto se oscurece el resultado. El cristal de un tema oscuro no es solo el
// fondo borroso: sin bajar el brillo, el texto blanco del panel no se lee
// encima de una ventana clara.
uniform float tinte;
uniform float adaptacion;
// Radio de las esquinas y tamaño de la zona, ambos en píxeles físicos. Sin
// esto el cristal sale rectangular y asoma por las esquinas del dock, que son
// redondeadas: se veía un rectángulo oscuro alrededor.
uniform float radio;
uniform vec2 tamano;
// Dónde empieza y cuánto ocupa, en coordenadas de textura, el trozo de fondo
// que va detrás de esta zona. Hace falta porque `v_coords` recorre **el trozo
// del fondo**, no el rectángulo que se dibuja: sin normalizar con esto, el
// redondeo se calculaba sobre coordenadas de la imagen entera y el dock salía
// con las esquinas cuadradas.
uniform vec2 uv0;
uniform vec2 uv_tam;

/// Distancia con signo a un rectángulo redondeado centrado en el origen.
/// Negativa dentro, positiva fuera. Es la fórmula de siempre para esto.
float dist_caja(vec2 p, vec2 medio, float r) {
    vec2 q = abs(p) - medio + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    // Si hay redondeo, descartar las esquinas antes de muestrear la textura
    // ahorra lecturas y mezcla en los píxeles completamente transparentes.
    // Sin redondeo (panel, launchpad), `dentro` es 1 exacto sin calcular SDF.
    float dentro = 1.0;
    if (radio > 0.0) {
        vec2 p = (v_coords - uv0) / uv_tam * tamano;
        float d = dist_caja(p - tamano * 0.5, tamano * 0.5, radio);
        dentro = 1.0 - smoothstep(-1.0, 0.0, d);
        if (dentro <= 0.0) {
            discard;
        }
    }

    // Cuatro muestras bilineales en ±paso/2 aprovechan el filtro GL_LINEAR del
    // hardware para reproducir el núcleo gaussiano 3×3 (4-2-1 / 16) con menos
    // de la mitad de lecturas de textura (4 en lugar de 9 por píxel).
    vec2 medio = paso * 0.5;
    vec4 c = texture2D(tex, v_coords + vec2( medio.x,  medio.y));
    c +=     texture2D(tex, v_coords + vec2(-medio.x,  medio.y));
    c +=     texture2D(tex, v_coords + vec2( medio.x, -medio.y));
    c +=     texture2D(tex, v_coords + vec2(-medio.x, -medio.y));
    c *= 0.25;

    float luma = dot(c.rgb, vec3(0.2126, 0.7152, 0.0722));
    vec3 vivo = clamp(mix(vec3(luma), c.rgb, 1.32), 0.0, 1.0);
    // Comprime los extremos para que el claro no quede gris sobre un fondo
    // negro y el oscuro no se lave sobre uno blanco. Basta el mismo muestreo.
    float claro = step(1.0, tinte);
    vec3 fondo = mix(vivo * tinte, vec3(claro), adaptacion);
    gl_FragColor = vec4(fondo, 1.0) * alpha * dentro;
}
"#;

/// Cuánto se reduce la copia antes de desenfocar.
///
/// Nivel de mipmap que se usa como base al dibujar.
///
/// No es un sesgo del LOD: eso **no funciona aquí**, y costó una prueba
/// averiguarlo. El sesgo solo interviene cuando la textura se minifica, y el
/// cristal se dibuja a tamaño natural, o sea magnificando — el hardware se
/// queda en el nivel 0 y el desenfoque no aparecía por más que se subiera el
/// número. Lo que funciona es que la textura **sea** ya ese nivel: se sube a
/// un octavo de lado y se amplía con filtro lineal. Antes se subía entera y se
/// fijaba `GL_TEXTURE_BASE_LEVEL` en 3, con el mismo resultado, pero los
/// niveles 0 a 2 —que nadie podía leer— ocupaban 27 MB de GTT a 2880×1800.
///
/// 3 es un octavo de lado. Con 2 se lee el texto de detrás a través del dock,
/// que es lo que un cristal no debe dejar hacer; con 4 se pierde el color de
/// lo que tapa y queda un rectángulo gris.
const NIVEL: i32 = 3;

/// Separación de las muestras sobre ese nivel, en texels de ese nivel.
const PASO: f32 = 1.5;

/// Fuerza de desenfoque para superficies de cristal (panel, dock, tarjetas del
/// sistema): por encima de 1,5 [`Cristal::textura_para`] selecciona `fondo_suave`
/// (1/16 con dos pasadas gaussianas `[1, 2, 1] / 4`), más sedosa y con menos
/// ancho de banda en GPU.
pub const FUERZA_CRISTAL: f32 = 2.0;

/// Multiplicador del color ya desenfocado.
///
/// Por debajo de 1 oscurece. Hace falta algo, porque el texto blanco del panel
/// tiene que leerse también sobre una ventana clara, pero poco: a 0,55 el
/// cristal se veía casi negro y el color de detrás no llegaba a asomar. El
/// resto del contraste lo pone el propio fondo del panel, que va encima.
const TINTE: f32 = 0.85;

/// El shader compilado y la textura donde se copia el fondo, que sobreviven
/// entre frames.
struct CristalSaliente {
    textura: GlesTexture,
    suave: Option<GlesTexture>,
    tamano: (i32, i32),
    encaje: bookos_shell::EncajeFondo,
    inicio: std::time::Instant,
}

pub struct Cristal {
    programa: GlesTexProgram,
    /// El fondo del escritorio ya reducido a [`NIVEL`] (1/8 de lado), del que
    /// sale el desenfoque de dock y emergentes, junto al tamaño **original**
    /// del fondo: las cuentas de qué trozo queda detrás de cada zona se hacen
    /// en ese tamaño.
    ///
    /// Se guarda el `GlesTexture` y no el identificador crudo porque Smithay
    /// libera la textura cuando el último `GlesTexture` que la envuelve se
    /// suelta: quedándonos con uno, sobrevive mientras haya escritorio.
    fondo: Option<(GlesTexture, (i32, i32))>,
    /// Versión aún más reducida (1/16 de lado) y pre-suavizada para zonas a
    /// pantalla completa como el launchpad (`fuerza > 1.5`): evita que separar
    /// las 4 muestras bilineales en el shader produzca doble imagen.
    fondo_suave: Option<GlesTexture>,
    saliente: Option<CristalSaliente>,
}

impl Cristal {
    /// Compila el shader. `None` si el driver no lo acepta: el escritorio
    /// funciona igual sin cristal, con el panel opaco de siempre.
    // 0.1.0
    pub fn new(renderer: &mut GlesRenderer) -> Option<Rc<RefCell<Self>>> {
        // Para medir con y sin, y para salir del paso si un driver lo hace mal.
        if std::env::var_os("BOOKOS_SIN_CRISTAL").is_some() {
            tracing::info!("cristal desactivado por BOOKOS_SIN_CRISTAL");
            return None;
        }
        match renderer.compile_custom_texture_shader(
            FRAGMENTO,
            &[
                smithay::backend::renderer::gles::UniformName::new(
                    "paso",
                    smithay::backend::renderer::gles::UniformType::_2f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "tinte",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "adaptacion",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "radio",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "tamano",
                    smithay::backend::renderer::gles::UniformType::_2f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "uv0",
                    smithay::backend::renderer::gles::UniformType::_2f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "uv_tam",
                    smithay::backend::renderer::gles::UniformType::_2f,
                ),
            ],
        ) {
            Ok(programa) => Some(Rc::new(RefCell::new(Self {
                programa,
                fondo: None,
                fondo_suave: None,
                saliente: None,
            }))),
            Err(err) => {
                tracing::warn!("sin desenfoque, el driver no compiló el shader: {err}");
                None
            }
        }
    }

    /// Sube el fondo del escritorio con mipmaps. Se llama al cargarlo y cuando
    /// cambia el fotograma de una animación.
    // 0.1.0
    // modified 0.1.1 -- reutiliza la textura si el tamaño no cambia y rechaza un fondo con menos píxeles de los que dice
    // modified 0.2.0 -- reduce el fondo en CPU antes de subirlo: −27 MB de GTT
    pub fn preparar(&mut self, renderer: &mut GlesRenderer, rgba: &[u8], tam: (i32, i32)) {
        if rgba.len() < (tam.0 * tam.1 * 4) as usize {
            tracing::warn!("el fondo no tiene los píxeles que dice su tamaño");
            return;
        }
        let (reducido, tam_reducido) = reducir_rgba(rgba, tam);
        self.subir_reducido(renderer, &reducido, tam_reducido, tam);
    }

    /// Sube un fondo ya reducido en un hilo aparte, evitando recorrer los 20 MB
    /// del original en el hilo del compositor.
    // added 0.2.3
    pub fn subir_reducido(
        &mut self,
        renderer: &mut GlesRenderer,
        reducido: &[u8],
        tam_reducido: (i32, i32),
        tam: (i32, i32),
    ) {
        if reducido.len() < (tam_reducido.0 * tam_reducido.1 * 4) as usize {
            return;
        }
        let (suave, tam_suave) = suavizar_para_pantalla(reducido, tam_reducido);
        if let Some((ref tex, tam_actual)) = self.fondo
            && tam_actual == tam
            && actualizar_textura(renderer, tex, reducido, tam_reducido)
        {
            if let Some(ref tex_suave) = self.fondo_suave
                && tex_suave.size() == (tam_suave.0, tam_suave.1).into()
                && actualizar_textura(renderer, tex_suave, &suave, tam_suave)
            {
                return;
            }
            self.fondo_suave = crear_textura(renderer, &suave, tam_suave);
            return;
        }
        self.fondo = crear_textura(renderer, reducido, tam_reducido).map(|t| (t, tam));
        self.fondo_suave = crear_textura(renderer, &suave, tam_suave);
    }

    pub fn iniciar_fundido(
        &mut self,
        encaje: bookos_shell::EncajeFondo,
        inicio: std::time::Instant,
    ) {
        if let Some((textura, tamano)) = self.fondo.take() {
            self.saliente = Some(CristalSaliente {
                textura,
                tamano,
                encaje,
                inicio,
                suave: self.fondo_suave.take(),
            });
        }
    }

    pub fn actualizar_fundido(&mut self) -> bool {
        let Some(saliente) = self.saliente.as_ref() else {
            return false;
        };
        if saliente.inicio.elapsed() >= bookos_shell::tema::D_PAGINA
            || bookos_shell::tema::efectos_reducidos()
        {
            self.saliente = None;
        }
        true
    }

    /// La textura del fondo adecuada para `fuerza` y el multiplicador efectivo
    /// del paso en el shader. Para el launchpad (`fuerza > 1.5`) devuelve la
    /// versión 1/16 pre-suavizada con paso 1.0, evitando doble imagen.
    // 0.1.0
    // modified 0.2.4 -- selecciona la textura pre-suavizada cuando la fuerza es alta
    pub fn textura_para(&self, fuerza: f32) -> Option<(GlesTexture, (i32, i32), f32)> {
        let (tex, tam) = self.fondo.as_ref()?;
        if fuerza > 1.5
            && let Some(suave) = self.fondo_suave.as_ref()
        {
            return Some((suave.clone(), *tam, 1.0));
        }
        Some((tex.clone(), *tam, fuerza))
    }

    // 0.1.0
    pub fn programa(&self) -> &GlesTexProgram {
        &self.programa
    }
}

/// Promedia bloques de 2^[`NIVEL`] píxeles de lado: lo mismo que hacían los
/// tres primeros mipmaps de la GPU, salvo el redondeo intermedio (±1 de 255).
/// Los bordes de bloque se reparten sobre la imagen entera para que un lado
/// que no es múltiplo de ocho siga cubriendo el fondo completo.
// añadido en la 0.2.0
// modified 0.2.3 -- indexado directo por bloques de 4 bytes y pública en el crate para correr fuera del hilo principal
pub(crate) fn reducir_rgba(rgba: &[u8], tam: (i32, i32)) -> (Vec<u8>, (i32, i32)) {
    let (ancho, alto) = (tam.0.max(1) as usize, tam.1.max(1) as usize);
    let (ancho_r, alto_r) = ((ancho >> NIVEL).max(1), (alto >> NIVEL).max(1));
    let pixeles = rgba.as_chunks::<4>().0;
    if pixeles.len() < ancho * alto {
        return (vec![0u8; ancho_r * alto_r * 4], (ancho_r as i32, alto_r as i32));
    }
    let columnas: Vec<(usize, usize)> = (0..ancho_r)
        .map(|x| (x * ancho / ancho_r, (x + 1) * ancho / ancho_r))
        .collect();
    let mut salida = vec![0u8; ancho_r * alto_r * 4];
    let mut suma = vec![[0u32; 4]; ancho_r];
    for (y, fila_salida) in salida.chunks_exact_mut(ancho_r * 4).enumerate() {
        let (y0, y1) = (y * alto / alto_r, (y + 1) * alto / alto_r);
        suma.fill([0; 4]);
        for sy in y0..y1 {
            let fila = &pixeles[sy * ancho..(sy + 1) * ancho];
            for (bx, &(x0, x1)) in columnas.iter().enumerate() {
                let mut acc = suma[bx];
                for &p in &fila[x0..x1] {
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                }
                suma[bx] = acc;
            }
        }
        let filas = (y1 - y0) as u32;
        for (bx, &(x0, x1)) in columnas.iter().enumerate() {
            let n = (filas * (x1 - x0) as u32).max(1);
            let mitad = n / 2;
            let acc = suma[bx];
            let dst = &mut fila_salida[bx * 4..bx * 4 + 4];
            dst[0] = ((acc[0] + mitad) / n) as u8;
            dst[1] = ((acc[1] + mitad) / n) as u8;
            dst[2] = ((acc[2] + mitad) / n) as u8;
            dst[3] = ((acc[3] + mitad) / n) as u8;
        }
    }
    (salida, (ancho_r as i32, alto_r as i32))
}

/// Reduce un nivel más (de 1/8 a 1/16) y aplica dos pasadas de filtro
/// gaussiano separable `[1, 2, 1] / 4` en CPU. Sobre ~180×112 píxeles cuesta
/// decenas de microsegundos y solo corre al cambiar el fondo, eliminando por
/// completo la doble imagen en el launchpad sin añadir lecturas en GPU.
// añadido en la 0.2.4
fn suavizar_para_pantalla(rgba: &[u8], tam: (i32, i32)) -> (Vec<u8>, (i32, i32)) {
    let (w, h) = (tam.0.max(1) as usize, tam.1.max(1) as usize);
    let (wr, hr) = ((w >> 1).max(1), (h >> 1).max(1));
    let src = rgba.as_chunks::<4>().0;
    if src.len() < w * h {
        return (vec![0u8; wr * hr * 4], (wr as i32, hr as i32));
    }
    let mut a = vec![[0u8; 4]; wr * hr];
    for y in 0..hr {
        let (y0, y1) = (y * h / hr, ((y + 1) * h / hr).max(y * h / hr + 1));
        for x in 0..wr {
            let (x0, x1) = (x * w / wr, ((x + 1) * w / wr).max(x * w / wr + 1));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in y0..y1 {
                let fila = &src[sy * w..(sy + 1) * w];
                for &p in &fila[x0..x1] {
                    acc[0] += p[0] as u32;
                    acc[1] += p[1] as u32;
                    acc[2] += p[2] as u32;
                    acc[3] += p[3] as u32;
                    n += 1;
                }
            }
            let mitad = n / 2;
            a[y * wr + x] = [
                ((acc[0] + mitad) / n) as u8,
                ((acc[1] + mitad) / n) as u8,
                ((acc[2] + mitad) / n) as u8,
                ((acc[3] + mitad) / n) as u8,
            ];
        }
    }
    let mut b = vec![[0u8; 4]; wr * hr];
    for _ in 0..2 {
        // Pasada horizontal [1, 2, 1] / 4
        for y in 0..hr {
            let fila = y * wr;
            for x in 0..wr {
                let l = a[fila + x.saturating_sub(1)];
                let c = a[fila + x];
                let r = a[fila + (x + 1).min(wr - 1)];
                b[fila + x] = [
                    ((l[0] as u16 + (c[0] as u16) * 2 + r[0] as u16 + 2) >> 2) as u8,
                    ((l[1] as u16 + (c[1] as u16) * 2 + r[1] as u16 + 2) >> 2) as u8,
                    ((l[2] as u16 + (c[2] as u16) * 2 + r[2] as u16 + 2) >> 2) as u8,
                    ((l[3] as u16 + (c[3] as u16) * 2 + r[3] as u16 + 2) >> 2) as u8,
                ];
            }
        }
        // Pasada vertical [1, 2, 1] / 4
        for y in 0..hr {
            let u = y.saturating_sub(1) * wr;
            let c = y * wr;
            let d = (y + 1).min(hr - 1) * wr;
            for x in 0..wr {
                let pu = b[u + x];
                let pc = b[c + x];
                let pd = b[d + x];
                a[c + x] = [
                    ((pu[0] as u16 + (pc[0] as u16) * 2 + pd[0] as u16 + 2) >> 2) as u8,
                    ((pu[1] as u16 + (pc[1] as u16) * 2 + pd[1] as u16 + 2) >> 2) as u8,
                    ((pu[2] as u16 + (pc[2] as u16) * 2 + pd[2] as u16 + 2) >> 2) as u8,
                    ((pu[3] as u16 + (pc[3] as u16) * 2 + pd[3] as u16 + 2) >> 2) as u8,
                ];
            }
        }
    }
    let salida = a.into_iter().flatten().collect();
    (salida, (wr as i32, hr as i32))
}

fn actualizar_textura(
    renderer: &mut GlesRenderer,
    tex: &GlesTexture,
    rgba: &[u8],
    tam: (i32, i32),
) -> bool {
    let tex_id = tex.tex_id();
    renderer
        .with_context(|gl| unsafe {
            gl.BindTexture(ffi::TEXTURE_2D, tex_id);
            gl.TexSubImage2D(
                ffi::TEXTURE_2D,
                0,
                0,
                0,
                tam.0,
                tam.1,
                ffi::RGBA,
                ffi::UNSIGNED_BYTE,
                rgba.as_ptr() as *const _,
            );
            gl.BindTexture(ffi::TEXTURE_2D, 0);
        })
        .is_ok()
}

#[cfg(test)]
fn reducir(rgba: &[u8], tam: (i32, i32)) -> (Vec<u8>, (i32, i32)) {
    reducir_rgba(rgba, tam)
}

/// Sube el fondo ya reducido a una textura sin mipmaps: al estar ya a 1/8 de
/// lado siempre se magnifica al dibujarse, así que `GL_LINEAR` evita generar
/// una cadena de mipmaps que no se lee y ahorra ~33 % de VRAM/GTT.
// 0.1.0
// modified 0.2.0 -- recibe el fondo ya reducido y no fija el nivel base
// modified 0.2.4 -- usa GL_LINEAR sin mipmaps en la textura reducida
fn crear_textura(renderer: &mut GlesRenderer, rgba: &[u8], tam: (i32, i32)) -> Option<GlesTexture> {
    if rgba.len() < (tam.0 * tam.1 * 4) as usize {
        tracing::warn!("el fondo no tiene los píxeles que dice su tamaño");
        return None;
    }
    let id = renderer
        .with_context(|gl| unsafe {
            let mut id = 0;
            gl.GenTextures(1, &mut id);
            gl.BindTexture(ffi::TEXTURE_2D, id);
            gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
            gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
            // Sin esto, las muestras del borde traen el color del lado contrario
            // y el cristal sale con una raya de otro color en cada canto.
            gl.TexParameteri(
                ffi::TEXTURE_2D,
                ffi::TEXTURE_WRAP_S,
                ffi::CLAMP_TO_EDGE as i32,
            );
            gl.TexParameteri(
                ffi::TEXTURE_2D,
                ffi::TEXTURE_WRAP_T,
                ffi::CLAMP_TO_EDGE as i32,
            );
            gl.TexImage2D(
                ffi::TEXTURE_2D,
                0,
                ffi::RGBA as i32,
                tam.0,
                tam.1,
                0,
                ffi::RGBA,
                ffi::UNSIGNED_BYTE,
                rgba.as_ptr() as *const _,
            );
            gl.BindTexture(ffi::TEXTURE_2D, 0);
            id
        })
        .ok()?;
    // `false` en `opaque` es mentira piadosa: el shader escribe alfa 1, pero
    // decirle a Smithay que la textura es opaca le hace saltarse el blend y el
    // panel de encima dejaría de mezclarse.
    Some(unsafe { GlesTexture::from_raw(renderer, None, false, id, (tam.0, tam.1).into()) })
}

/// Un trozo de pantalla desenfocado, listo para meterse en la escena.
///
/// Se coloca **justo debajo** del elemento que lo usa de fondo: se dibuja
/// después de las ventanas —de ahí saca lo que desenfoca— y antes del panel.
#[derive(Clone)]
pub struct Desenfoque {
    id: Id,
    commit: CommitCounter,
    /// La zona a esmerilar, en físicos y relativa a la salida.
    rect: Rectangle<i32, Physical>,
    /// Radio de las esquinas, en píxeles físicos. El panel va a cero —llega a
    /// los bordes de la pantalla— y el dock al suyo, que flota.
    radio: f32,
    /// Tamaño del fondo en píxeles y de la pantalla en físicos: con los dos se
    /// sabe qué trozo de la imagen queda detrás de esta zona.
    fondo_tam: (i32, i32),
    pantalla: (i32, i32),
    /// Cómo cae el fondo en la pantalla: sin él, el cristal desenfocaría otro
    /// trozo de imagen que el que se ve alrededor de la barra.
    encuadre: crate::fondo::Encuadre,
    textura: GlesTexture,
    cristal: Rc<RefCell<Cristal>>,
    /// Multiplicador de [`PASO`] para esta zona.
    ///
    /// El panel y el dock van a 1: son franjas estrechas sobre las que hay que
    /// leer texto, y difuminar más los deja grises. El launchpad tapa la
    /// pantalla entera y ahí el fondo tiene que desaparecer de verdad, no
    /// quedarse a medio reconocer detrás de los iconos.
    fuerza: f32,
    /// Opacidad del desenfoque (0..=1). 1,0 en reposo para aprovechar
    /// [`opaque_regions`]; menor durante el fundido del launchpad.
    alfa: f32,
    anterior: Option<(GlesTexture, (i32, i32), crate::fondo::Encuadre)>,
    avance: f32,
}

impl Desenfoque {
    // Un argumento por campo: una estructura intermedia solo repetiría esta
    // misma lista.
    #[allow(clippy::too_many_arguments)]
    // 0.1.0
    // modificado en la 0.2.0 -- el cristal sigue al encaje elegido para el fondo
    pub fn new(
        id: Id,
        commit: CommitCounter,
        rect: Rectangle<i32, Physical>,
        radio: f32,
        fondo_tam: (i32, i32),
        pantalla: (i32, i32),
        encuadre: crate::fondo::Encuadre,
        textura: GlesTexture,
        cristal: Rc<RefCell<Cristal>>,
        fuerza: f32,
        alfa: f32,
    ) -> Self {
        Self {
            id,
            commit,
            rect,
            radio,
            fondo_tam,
            pantalla,
            encuadre,
            textura,
            cristal,
            fuerza,
            alfa,
            anterior: None,
            avance: 1.0,
        }
    }

    pub fn con_fundido(mut self, fuerza: f32) -> Self {
        {
            let cristal = self.cristal.borrow();
            if let Some(saliente) = cristal.saliente.as_ref() {
                let textura = if fuerza > 1.5 {
                    saliente.suave.as_ref().unwrap_or(&saliente.textura)
                } else {
                    &saliente.textura
                };
                self.anterior = Some((
                    textura.clone(),
                    saliente.tamano,
                    crate::fondo::Encuadre::calcular(
                        saliente.encaje,
                        saliente.tamano,
                        self.pantalla,
                    ),
                ));
                self.avance = bookos_shell::tema::C_ENTRADA.eval(bookos_shell::tema::fraccion(
                    saliente.inicio.elapsed(),
                    bookos_shell::tema::D_PAGINA,
                ));
            }
        }
        self
    }
}

impl Element for Desenfoque {
    // 0.1.0
    fn id(&self) -> &Id {
        &self.id
    }

    // 0.1.0
    fn current_commit(&self) -> CommitCounter {
        self.commit
    }

    // 0.1.0
    fn src(&self) -> Rectangle<f64, BufferCoords> {
        Rectangle::from_size((self.rect.size.w as f64, self.rect.size.h as f64).into())
    }

    // 0.1.0
    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.rect
    }

    fn alpha(&self) -> f32 {
        self.alfa
    }

    // 0.1.0
    fn location(&self, _scale: Scale<f64>) -> smithay::utils::Point<i32, Physical> {
        self.rect.loc
    }

    // 0.1.0
    fn transform(&self) -> Transform {
        Transform::Normal
    }

    // añadido en la 0.2.4 -- permite occlusion culling en Smithay (evita pintar
    // ventanas y fondo tapados detrás del launchpad, panel o interior del dock)
    fn opaque_regions(&self, _scale: Scale<f64>) -> OpaqueRegions<i32, Physical> {
        if self.alfa < 1.0 - 0.001 {
            return OpaqueRegions::default();
        }
        regiones_opacas_rect(self.rect.size, self.radio)
    }

    // 0.1.0
    fn kind(&self) -> Kind {
        Kind::Unspecified
    }
}

/// Rectángulos 100 % opacos (en coordenadas relativas al elemento) de una zona
/// de cristal. Sin redondeo cubre todo el rectángulo; con redondeo deja fuera
/// el suavizado de los bordes y las cuatro esquinas.
fn regiones_opacas_rect(
    size: smithay::utils::Size<i32, Physical>,
    radio: f32,
) -> OpaqueRegions<i32, Physical> {
    if size.w <= 0 || size.h <= 0 {
        return OpaqueRegions::default();
    }
    if radio <= 0.0 {
        return OpaqueRegions::from_slice(&[Rectangle::from_size(size)]);
    }
    // 2 px de margen en los bordes rectos absorbe el `smoothstep(-1, 0, d)` y
    // cualquier imprecisión `mediump` en GLES2.
    let borde = 2;
    let esquina = radio.ceil().max(0.0) as i32 + borde;
    let mut regiones = [Rectangle::default(); 2];
    let mut n = 0;
    if size.w > borde * 2 && size.h > esquina * 2 {
        regiones[n] = Rectangle::new((borde, esquina).into(), (size.w - borde * 2, size.h - esquina * 2).into());
        n += 1;
    }
    if size.w > esquina * 2 && size.h > borde * 2 {
        regiones[n] = Rectangle::new((esquina, borde).into(), (size.w - esquina * 2, size.h - borde * 2).into());
        n += 1;
    }
    OpaqueRegions::from_slice(&regiones[..n])
}

impl RenderElement<GlesRenderer> for Desenfoque {
    // 0.1.0
    fn draw(
        &self,
        frame: &mut <GlesRenderer as smithay::backend::renderer::RendererSuper>::Frame<'_, '_>,
        _src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
    ) -> Result<(), GlesError> {
        if let Some((textura, tamano, encuadre)) = &self.anterior {
            // Solo se duplican referencias a texturas durante los 280 ms del fundido.
            let anterior = Self {
                textura: textura.clone(),
                fondo_tam: *tamano,
                encuadre: *encuadre,
                anterior: None,
                avance: 1.0,
                alfa: self.alfa * (1.0 - self.avance)
                    / (1.0 - self.alfa * self.avance).max(f32::EPSILON),
                ..self.clone()
            };
            anterior.draw(frame, _src, dst, damage, _opaque_regions)?;
        }
        let cristal = self.cristal.clone();
        let cristal = cristal.borrow();
        let tam = (dst.size.w.max(1), dst.size.h.max(1));

        // El trozo del fondo que queda justo detrás de esta zona, según cómo
        // esté encajado en la pantalla.
        let (ancho_fondo, alto_fondo) = (self.fondo_tam.0 as f64, self.fondo_tam.1 as f64);
        let (ancho_pantalla, alto_pantalla) = (self.pantalla.0 as f64, self.pantalla.1 as f64);
        let detras = self.encuadre.detras_de(crate::fondo::Trozo {
            x: dst.loc.x as f64 / ancho_pantalla,
            y: dst.loc.y as f64 / alto_pantalla,
            w: tam.0 as f64 / ancho_pantalla,
            h: tam.1 as f64 / alto_pantalla,
        });
        let src: Rectangle<f64, BufferCoords> = Rectangle::new(
            (detras.x * ancho_fondo, detras.y * alto_fondo).into(),
            (detras.w * ancho_fondo, detras.h * alto_fondo).into(),
        );

        // La textura está reducida: `src` va en píxeles del fondo original y
        // Smithay lo quiere en los de la textura.
        let reducida = self.textura.size();
        let (rx, ry) = (
            reducida.w as f64 / ancho_fondo,
            reducida.h as f64 / alto_fondo,
        );
        frame.render_texture_from_to(
            &self.textura,
            Rectangle::new(
                (src.loc.x * rx, src.loc.y * ry).into(),
                (src.size.w * rx, src.size.h * ry).into(),
            ),
            dst,
            damage,
            &[],
            Transform::Normal,
            (self.alfa * self.avance).clamp(0.0, 1.0),
            Some(cristal.programa()),
            &[
                // De texels de la textura reducida (1/8 o 1/16) a coordenadas
                // de textura normalizadas [0, 1].
                Uniform::new(
                    "paso",
                    (
                        PASO * self.fuerza / reducida.w.max(1) as f32,
                        PASO * self.fuerza / reducida.h.max(1) as f32,
                    ),
                ),
                Uniform::new(
                    "tinte",
                    if bookos_shell::tema::es_claro() {
                        1.0
                    } else {
                        TINTE
                    },
                ),
                Uniform::new("radio", self.radio),
                Uniform::new(
                    "adaptacion",
                    if bookos_shell::tema::cristal() {
                        0.14f32
                    } else {
                        0.0f32
                    },
                ),
                Uniform::new("tamano", (tam.0 as f32, tam.1 as f32)),
                Uniform::new(
                    "uv0",
                    (
                        (src.loc.x / ancho_fondo) as f32,
                        (src.loc.y / alto_fondo) as f32,
                    ),
                ),
                Uniform::new(
                    "uv_tam",
                    (
                        (src.size.w / ancho_fondo) as f32,
                        (src.size.h / alto_fondo) as f32,
                    ),
                ),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // añadido en la 0.2.0
    #[test]
    fn reducir_promedia_bloques_de_ocho() {
        // Mitad izquierda negra y derecha blanca: cada bloque cae entero en un
        // lado, así que no puede salir ningún gris.
        let (ancho, alto) = (32, 16);
        let rgba: Vec<u8> = (0..ancho * alto)
            .flat_map(|i| {
                if i % ancho < ancho / 2 {
                    [0, 0, 0, 255]
                } else {
                    [255; 4]
                }
            })
            .collect();
        let (salida, tam) = reducir(&rgba, (ancho as i32, alto as i32));
        assert_eq!(tam, (4, 2));
        let fila: Vec<u8> = salida[..16].iter().step_by(4).copied().collect();
        assert_eq!(fila, [0, 0, 255, 255]);
    }

    // añadido en la 0.2.0
    #[test]
    fn reducir_con_lados_que_no_son_multiplo_de_ocho() {
        // 2880×1800 es múltiplo; un monitor de 1366 de ancho no. El color
        // uniforme tiene que salir intacto y cubrir todo el fondo.
        let (ancho, alto) = (1366, 7);
        let rgba = [10u8, 20, 30, 255].repeat(ancho * alto);
        let (salida, tam) = reducir(&rgba, (ancho as i32, alto as i32));
        assert_eq!(tam, (170, 1));
        assert!(salida.chunks_exact(4).all(|p| p == [10, 20, 30, 255]));
    }

    // añadido en la 0.2.4
    #[test]
    fn regiones_opacas_sin_radio_cubren_todo_el_rectangulo() {
        let r = regiones_opacas_rect((2880, 1800).into(), 0.0);
        let rects: Vec<_> = r.into_iter().collect();
        assert_eq!(rects, vec![Rectangle::from_size((2880, 1800).into())]);
    }

    // añadido en la 0.2.4
    #[test]
    fn regiones_opacas_con_radio_dejan_fuera_esquinas_y_borde() {
        let r = regiones_opacas_rect((400, 80).into(), 18.0);
        let rects: Vec<_> = r.into_iter().collect();
        assert_eq!(
            rects,
            vec![
                Rectangle::new((2, 20).into(), (396, 40).into()),
                Rectangle::new((20, 2).into(), (360, 76).into()),
            ]
        );
    }

    // añadido en la 0.2.4
    #[test]
    fn regiones_opacas_vacias_si_no_cabe_el_radio() {
        let r = regiones_opacas_rect((10, 10).into(), 12.0);
        assert_eq!(r.into_iter().count(), 0);
    }

    // añadido en la 0.2.4
    #[test]
    fn suavizar_para_pantalla_reduce_y_conserva_color_uniforme() {
        let rgba = [40u8, 80, 120, 255].repeat(32 * 16);
        let (salida, tam) = suavizar_para_pantalla(&rgba, (32, 16));
        assert_eq!(tam, (16, 8));
        assert!(salida.chunks_exact(4).all(|p| p == [40, 80, 120, 255]));
    }
}
```

---

## 2. `crates/bookos-shell/src/tema.rs`

### Estado del material y transparencia (248-288)

```rust
static CRISTAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Elige el material del panel superior y del dock (`superficies` en
/// `panel.conf`). Devuelve si cambió.
// añadido en la 0.2.4
// modificado en la 0.2.4 -- cubre también el panel superior
pub fn aplicar_cristal(cristal: bool) -> bool {
    CRISTAL.swap(cristal, Ordering::Relaxed) != cristal
}

pub const TRANSPARENCIA_CRISTAL_PREDETERMINADA: u8 = 50;
static TRANSPARENCIA_CRISTAL: AtomicU8 = AtomicU8::new(TRANSPARENCIA_CRISTAL_PREDETERMINADA);

pub fn aplicar_transparencia_cristal(valor: u8) -> bool {
    let valor = valor.min(100);
    TRANSPARENCIA_CRISTAL.swap(valor, Ordering::Relaxed) != valor
}

pub fn transparencia_cristal() -> u8 {
    TRANSPARENCIA_CRISTAL.load(Ordering::Relaxed)
}

pub(crate) fn opacidad_cristal(normal: f32, minima: f32) -> f32 {
    let transparencia = f32::from(transparencia_cristal()) / 50.0;
    // Cada superficie tiene su propio límite de contraste. El punto medio
    // mantiene el acabado que ya tenían las configuraciones existentes.
    if transparencia <= 1.0 {
        1.0 + (normal - 1.0) * transparencia
    } else {
        normal + (minima - normal) * (transparencia - 1.0)
    }
}

/// ¿Van el panel superior y el dock de cristal? Con efectos reducidos o alto
/// contraste vuelve a opaco: sin desenfoque detrás, un velo translúcido dejaría
/// leer las ventanas y perdería contraste.
// añadido en la 0.2.4
// modificado en la 0.2.4 -- también desactiva en alto contraste
pub fn cristal() -> bool {
    CRISTAL.load(Ordering::Relaxed) && !efectos_reducidos() && !alto_contraste()
}
```

### Colores, tintes, bordes y relieve (1204-1347)

```rust
/// Fondo del panel superior. Opaco por defecto (blanco en claro, negro en
/// oscuro) y con alto contraste o efectos reducidos; en modo cristal es un
/// velo esmerilado sobre el desenfoque del compositor, con contraste ≥ 4,5:1
/// en el peor caso (blanco o negro puros detrás).
// modificado en la 0.2.4 -- material cristal en el panel superior
pub fn panel() -> Color {
    if cristal() {
        return tinte_cristal_barras(if es_claro() {
            hexa(0xf7f6f2, opacidad_cristal(0.64, 0.48))
        } else {
            hexa(0x181918, opacidad_cristal(0.64, 0.48))
        });
    }
    if es_claro() {
        hex(0xffffff)
    } else {
        hex(0x000000)
    }
}

pub(crate) fn tinte_cristal_barras(base: Color) -> Color {
    // La barra y el dock abarcan zonas amplias del escritorio. El fondo
    // desenfocado aporta el matiz principal y el acento solo lo acompaña.
    mezclar(base, tinte_cristal(base), 0.15)
}

/// Relleno base de las superficies flotantes de cristal (conmutadores, vista de
/// escritorios, OSD, buscador, píldoras táctiles). En opaco devuelve [`card`].
pub fn cristal_superficie() -> Color {
    if !cristal() {
        return card();
    }
    tinte_cristal(if es_claro() {
        hexa(0xf7f8fc, opacidad_cristal(0.68, 0.58))
    } else {
        hexa(0x141519, opacidad_cristal(0.62, 0.55))
    })
}

fn tinte_cristal(base: Color) -> Color {
    let acento = acento_actual().color();
    let neutro = 0.2126 * acento.r + 0.7152 * acento.g + 0.0722 * acento.b;
    // Solo aporta el matiz del acento. Su brillo haría que el cristal oscuro
    // perdiese contraste al elegir un amarillo o un verde claro.
    let canal = |base: f32, acento: f32| (base + (acento - neutro) * 0.14).clamp(0.0, 1.0);
    Color {
        r: canal(base.r, acento.r),
        g: canal(base.g, acento.g),
        b: canal(base.b, acento.b),
        ..base
    }
}

/// Contorno fino de las superficies de cristal. En opaco devuelve [`borde`].
pub fn cristal_borde() -> Color {
    if !cristal() {
        return borde();
    }
    if es_claro() {
        hexa(0x273047, 0.14)
    } else {
        hexa(0xffffff, 0.23)
    }
}

/// Conserva el color propio de cada superficie, incluido el tinte de los
/// avisos. El fondo opaco también sirve para calcular el contraste del texto.
pub fn material_fondo(opaco: Color) -> Color {
    if !cristal() {
        return opaco;
    }
    let base = cristal_superficie();
    // Con 0,72 el texto secundario del aviso caía a 4,3:1 en los extremos
    // blanco y negro. Con 0,76 pasa de 4,7:1 sin perder todo el color de abajo.
    alfa(mezclar(base, opaco, 0.5), opacidad_cristal(0.76, 0.75))
}

pub fn material_borde(opaco: Color) -> Color {
    if cristal() {
        cristal_borde()
    } else {
        opaco
    }
}

pub(crate) fn relieve_cristal(fondo: Color) -> iced_core::Background {
    if !cristal() {
        return fondo.into();
    }
    let intensidad = if es_claro() { 0.42 } else { 0.045 };
    let brillo = alfa(mezclar(fondo, Color::WHITE, intensidad), fondo.a);
    // El reflejo comparte relleno con la tarjeta para no sumar otra capa
    // durante su animación de entrada.
    iced_core::gradient::Linear::new(iced_core::Radians(std::f32::consts::PI))
        .add_stop(0.0, brillo)
        .add_stop(0.48, fondo)
        .add_stop(1.0, fondo)
        .into()
}

pub(crate) fn material_relleno(opaco: Color) -> iced_core::Background {
    relieve_cristal(material_fondo(opaco))
}

/// Contorno visible dentro de una textura del shell, en píxeles lógicos.
#[derive(Clone, Copy, Debug)]
pub struct FormaCristal {
    pub rect: iced_core::Rectangle,
    pub radio: f32,
}

impl FormaCristal {
    pub fn nueva(x: f32, y: f32, ancho: f32, alto: f32, radio: f32) -> Self {
        Self {
            rect: iced_core::Rectangle::new(
                iced_core::Point::new(x, y),
                iced_core::Size::new(ancho, alto),
            ),
            radio,
        }
    }

    pub fn con_margen((ancho, alto): (f32, f32), margen: f32, radio: f32) -> Self {
        Self::nueva(
            margen,
            margen,
            ancho - margen * 2.0,
            alto - margen * 2.0,
            radio,
        )
    }
}

/// Resalte al pasar el cursor sobre una superficie de cristal.
pub fn cristal_hover() -> Color {
    if !cristal() {
        return hover();
    }
    if es_claro() {
        hexa(0x000000, 0.09)
    } else {
        hexa(0xffffff, 0.14)
    }
}
```

---

## 3. `crates/bookos-shell/src/config.rs`

### El enum `Superficies` (100-120)

```rust
    Completos,
    Reducidos,
}

/// De qué están hechos el panel superior y el dock: color opaco teñido del
/// acento o cristal, el fondo de pantalla desenfocado bajo un velo sin teñir.
/// El cristal no lleva acento porque ya lo colorea el fondo, y el acento
/// automático sale de ese mismo fondo: sumados quedaba cargado.
// añadido en la 0.2.4
// modificado en la 0.2.4 -- cubre también el panel superior
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Superficies {
    #[default]
    Opaco,
    Cristal,
}

/// Tamaño del panel de arriba. Tres y no un deslizador como el del dock: el
/// alto final lo decide también la pantalla (ver `Shell::panel_pantalla`), y
/// un número en píxeles prometería algo que luego no se cumple.
// añadido en la 0.2.0
```

### Campos de configuración (460-480)

```rust
    /// pide una posición, y sacarla del sistema significa geoclue —un servicio
    /// con su permiso y su agente— o pedirle al usuario que escriba latitud y
    /// longitud en un fichero. Dos horas se entienden solas y se cambian en un
    /// segundo. Si algún día hay posición, esto se calcula desde ella sin que
    /// cambie nada más: el resto del código ya solo habla de estas dos horas.
    pub tema_oscuro_desde: crate::tema::HoraDelDia,
    /// El color de acento, de la tabla cerrada de [`crate::tema::Acento`].
    /// Efectos visuales: completos o reducidos. Ver [`Efectos`].
    pub efectos: Efectos,
    /// Opaco o cristal. Ver [`Superficies`].
    // añadido en la 0.2.4
    pub superficies: Superficies,
    /// Transparencia del cristal. 50 conserva el material de las configuraciones anteriores.
    pub cristal_transparencia: u8,
    /// Paleta con bordes y separadores reforzados para mejorar la lectura.
    pub alto_contraste: bool,
    /// Si la píldora de la batería lleva el número dentro.
    // añadido en la 0.2.2
    pub bateria_porcentaje: bool,
    /// Si junto a la píldora se escribe el tiempo que queda (`1:25`).
    // añadido en la 0.2.2
```

### Parseo (1260-1290)

```rust
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .collect();
                        config.concentracion_permitidas.insert(modo, apps);
                    }
                }
                "efectos" => match valor.trim() {
                    "completos" => config.efectos = Efectos::Completos,
                    "reducidos" => config.efectos = Efectos::Reducidos,
                    otro => tracing::warn!(otro, "«efectos» solo entiende completos o reducidos"),
                },
                "superficies" => match valor.trim().to_ascii_lowercase().as_str() {
                    "opaco" | "opaque" => config.superficies = Superficies::Opaco,
                    "cristal" | "frosted" => config.superficies = Superficies::Cristal,
                    otro => tracing::warn!(otro, "«superficies» solo entiende opaco o cristal"),
                },
                "cristal_transparencia" => match valor.trim().parse::<u8>() {
                    Ok(v @ 0..=100) => config.cristal_transparencia = v,
                    _ => tracing::warn!("«cristal_transparencia» debe estar entre 0 y 100"),
                },
                "alto_contraste" => {
                    if let Some(v) = booleano(valor, ruta, n + 1) {
                        config.alto_contraste = v;
                    }
                }
                "captura_cursor" => {
                    if let Some(v) = booleano(valor, ruta, n + 1) {
                        config.captura_cursor = v;
                    }
                }
                "bateria_porcentaje" => {
```

---

## 4. `crates/bookos-comp/src/ajustes.rs`

### `GetConfig` (195-215)

```rust
        "velocidad_touchpad": config.entrada.velocidad_touchpad,
        "velocidad_raton": config.entrada.velocidad_raton,
        "toque_para_clic": config.entrada.toque_para_clic,
        "scroll_natural": config.entrada.scroll_natural,
    });
    json["salvapantallas_inactividad"] = config.salvapantallas_inactividad.into();
    json["atenuacion_inactividad"] = config.atenuacion_inactividad.into();
    json["salvapantallas_estilo"] = config.salvapantallas_estilo.nombre().into();
    json["fondo_encaje"] = config.fondo_encaje.nombre().into();
    // añadido en la 0.2.4
    json["superficies"] = match config.superficies {
        bookos_shell::Superficies::Opaco => "opaco",
        bookos_shell::Superficies::Cristal => "cristal",
    }
    .into();
    json["cristal_transparencia"] = config.cristal_transparencia.into();
    json["apagado_inactividad"] = config.apagado_inactividad.into();
    // Fuera del `json!`: con una clave más, el macro pasa del límite de
    // recursión de rustc.
    json["sonido_volumen"] = config.sonido_volumen.into();
    json["sonidos_interfaz"] = config.sonidos_interfaz.into();
```

### Validación (515-545)

```rust
                v
            }
            "efectos" => {
                let v = texto(valor, clave)?;
                if !matches!(v.as_str(), "completos" | "reducidos") {
                    return Err("«efectos» debe ser completos o reducidos".into());
                }
                v
            }
            "superficies" => {
                let v = texto(valor, clave)?.trim().to_ascii_lowercase();
                match v.as_str() {
                    "opaco" | "opaque" => "opaco".to_string(),
                    "cristal" | "frosted" => "cristal".to_string(),
                    _ => return Err("«superficies» debe ser opaco o cristal".into()),
                }
            }
            "cristal_transparencia" => valor
                .as_u64()
                .filter(|&n| n <= 100)
                .ok_or("«cristal_transparencia» debe ser un entero entre 0 y 100")?
                .to_string(),
            "alto_contraste"
            | "bateria_porcentaje"
            | "bateria_tiempo"
            | "bateria_colores"
            | "bloqueo_huella"
            | "brillo_automatico_pantalla"
            | "brillo_automatico_teclado"
            | "teclas_especiales"
            | "captura_cursor"
```

### Aplicación en caliente (1695-1735)

```rust
    {
        state.recolocar_encajadas();
        state.revisar_barras();
    }

    if matches!(seccion, "material" | "desktop" | "escritorio") {
        bookos_shell::tema::aplicar_cristal(
            config.superficies == bookos_shell::Superficies::Cristal,
        );
        bookos_shell::tema::aplicar_transparencia_cristal(config.cristal_transparencia);
        if let Some(shell) = state.shell.as_mut() {
            shell.repintar_barras();
        }
        if seccion == "material" {
            state.needs_redraw = true;
            return;
        }
    }

    // El tema se aplica **antes** de tocar el fondo: `Eleccion::para_el_tema`
    // pregunta por el que esté puesto, y con el orden al revés se recargaría la
    // imagen del tema viejo. Lo aplica el shell, que es quien tiene que
    // repintarse con él, y ese cambio es global al proceso.
    if matches!(seccion, "appearance" | "apariencia" | "all") {
        state.modo_tema = config.modo_tema;
        state.horas_tema = (config.tema_claro_desde, config.tema_oscuro_desde);
        bookos_shell::tema::aplicar_modo(config.modo_tema);
        bookos_shell::tema::aplicar_alto_contraste(config.alto_contraste);
        // Antes de `aplicar_apariencia`, para que panel y dock pinten ya con el
        // material y estado efectivo de efectos correctos.
        // añadido en la 0.2.4
        bookos_shell::tema::aplicar_cristal(
            config.superficies == bookos_shell::Superficies::Cristal,
        );
        bookos_shell::tema::aplicar_transparencia_cristal(config.cristal_transparencia);
        // Antes de avisar al portal: este lee los efectos reducidos (para
        // `reduced-motion` y `enable-animations`) y con el orden al revés
        // contestaba con el valor de la vez anterior.
        // modificado en la 0.2.3
        if let Some(shell) = state.shell.as_mut() {
            shell.aplicar_efectos_config(config.efectos);
```

---

## 5. `crates/bookos-comp/src/shell.rs`

### Constantes, canales y `ZonaCristal` (200-232)

```rust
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
```

### `zonas_cristal_con` (1815-1954)

```rust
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
        if self.shell.emergente_tapa_la_pantalla()
            || (!completa
                && self.emergente_mostrada == Some("launchpad")
                && self.emergente.is_some())
        {
            return vec![ZonaCristal {
                canal: CanalCristal::Pantalla,
                rect: Rectangle::new((0, 0).into(), (self.screen.0, self.screen.1).into()),
                radio: 0.0,
                fuerza: FUERZA_PANTALLA,
                alfa: self.avance_emergente().clamp(0.0, 1.0),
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
        let (dw, dh) = self.shell.dock_buffer_size();
        let dock_y = (self.dock.location.y + self.desplazamiento(Barra::Dock)).round() as i32;
        if cristal
            && self.captura.is_none()
            && (!completa || self.dibujar_dock_en_completa())
            && dock_y < self.screen.1
        {
            zonas.push(ZonaCristal {
                canal: CanalCristal::Dock,
                rect: Rectangle::new(
                    (self.dock.location.x.round() as i32, dock_y).into(),
                    (dw as i32, dh as i32).into(),
                ),
                radio: bookos_shell::tema::R_TARJETA * escala,
                fuerza: crate::desenfoque::FUERZA_CRISTAL,
                alfa: 1.0,
            });
        }
        zonas
    }
```

### Rect del conmutador (1956-1980)

```rust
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
```

---

## 6. `crates/bookos-comp/src/backend/mod.rs`

### Preparar la textura del cristal (484-500)

```rust
fn componer(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    output: &Output,
) -> Vec<OverlayElement> {
    if std::mem::take(&mut state.fondo_cristal_pendiente)
        && let (Some(fondo), Some(cristal)) = (state.fondo.as_ref(), state.cristal.as_ref())
    {
        let (rgba, tam) = fondo.rgba();
        cristal.borrow_mut().preparar(renderer, rgba, tam);
        state.cristal_commit.increment();
    }
    let scale = output.current_scale().fractional_scale();
    let (ancho_pantalla, alto_pantalla) = output
        .current_mode()
        .map(|m| (m.size.w, m.size.h))
        .unwrap_or((1, 1));
```

### Firma del cristal (630-675)

```rust
    let zonas_cristal = if !bookos_shell::tema::efectos_reducidos() {
        state
            .shell
            .as_ref()
            .map(|s| s.zonas_cristal(completa && !vista_escritorios))
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    if !bookos_shell::tema::efectos_reducidos() && state.cristal.is_some() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        bookos_shell::tema::es_claro().hash(&mut h);
        cristal_activo.hash(&mut h);
        if vista_tactil && cristal_activo {
            state
                .vista_tactil
                .as_ref()
                .map(|v| (v.alfa_cristal() * 1000.0).round() as u32)
                .hash(&mut h);
        }
        if cristal_activo
            && state
                .shell
                .as_ref()
                .and_then(|s| s.conmutador_cristal_rect())
                .is_some()
        {
            ((alfa_tarjeta * 1000.0).round() as u32).hash(&mut h);
        }
        if mostrando_ventanas && cristal_activo {
            let alfa_exp = ((entrada as f32) * alfa_mini).clamp(0.0, 1.0);
            ((alfa_exp * 1000.0).round() as u32).hash(&mut h);
        }
        for z in &zonas_cristal {
            (z.canal as u8).hash(&mut h);
            ((z.alfa * 1000.0).round() as u32).hash(&mut h);
        }
        let firma = h.finish();
        if firma != state.ultimo_cristal_firma {
            state.ultimo_cristal_firma = firma;
            state.cristal_commit.increment();
        }
    }

```

### Emisión de zonas y orden (1155-1210)

```rust

    // El velo de la emergente va detrás del shell y delante de las ventanas: es
    // lo que hace que el escritorio se vea apagado por debajo sin que el shell
    // tenga que rasterizar la pantalla entera en CPU.
    elementos.extend(
        state
            .shell
            .as_ref()
            .and_then(|shell| shell.velo())
            .map(OverlayElement::Color),
    );

    // El cristal va detrás del panel, del dock y del velo, y delante de las
    // ventanas. Detrás del velo y no delante porque el launchpad desenfoca la
    // pantalla entera: con el cristal por delante, el velo quedaba tapado y el
    // escritorio se veía nítido y sin apagar debajo de los iconos.
    // Con los efectos reducidos no hay cristal: el desenfoque es lo más caro
    // que dibuja este compositor —copia el framebuffer y lo vuelve a muestrear
    // por cada zona— y el panel y el dock se ven igual de bien con su color
    // plano, que es lo que hacían antes de que existiera.
    if !bookos_shell::tema::efectos_reducidos()
        && let Some(cristal) = state.cristal.as_ref()
    {
        for z in zonas_cristal {
            emitir_desenfoque(
                &mut elementos,
                id_cristal(z.canal as usize),
                state.cristal_commit,
                cristal,
                state.fondo.as_ref(),
                pantalla_tam,
                z.rect,
                z.radio,
                z.fuerza,
                z.alfa,
            );
        }
        if mostrando_ventanas && cristal_activo {
            let alfa_exp = ((entrada as f32) * alfa_mini).clamp(0.0, 1.0);
            emitir_desenfoque(
                &mut elementos,
                id_cristal(6),
                state.cristal_commit,
                cristal,
                state.fondo.as_ref(),
                pantalla_tam,
                Rectangle::new((0, 0).into(), (ancho_pantalla, alto_pantalla).into()),
                0.0,
                3.0,
                alfa_exp,
            );
        }
    }

    // Con el bloqueo echado no se dibuja ninguna ventana. No es cosmética: si
    // se dibujan, el escritorio se ve por debajo de la pantalla de bloqueo y
```

### `emitir_texturas_shell` y `emitir_desenfoque` (2283-2367)

```rust
fn id_cristal(i: usize) -> smithay::backend::renderer::element::Id {
    use smithay::backend::renderer::element::Id;
    use std::sync::OnceLock;
    static IDS: OnceLock<[Id; 8]> = OnceLock::new();
    IDS.get_or_init(|| std::array::from_fn(|_| Id::new()))[i.min(7)].clone()
}

/// El desenfoque pertenece al mismo nivel que su textura. Si se deja detrás
/// de todo el shell, una tarjeta que cruza otra acaba mostrando la de abajo
/// a través de su tinte.
fn emitir_texturas_shell(
    elementos: &mut Vec<OverlayElement>,
    texturas: impl IntoIterator<Item = crate::shell::TexturaShell>,
    state: &BookosComp,
    pantalla: (i32, i32),
) {
    for textura in texturas {
        elementos.push(OverlayElement::Memory(textura.textura));
        if let Some(cristal) = state.cristal.as_ref() {
            for zona in textura.cristal.into_iter().flatten() {
                emitir_desenfoque(
                    elementos,
                    zona.id,
                    state.cristal_commit,
                    cristal,
                    state.fondo.as_ref(),
                    pantalla,
                    zona.rect,
                    zona.radio,
                    crate::desenfoque::FUERZA_CRISTAL,
                    zona.alfa,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emitir_desenfoque(
    elementos: &mut Vec<OverlayElement>,
    id: smithay::backend::renderer::element::Id,
    commit: smithay::backend::renderer::utils::CommitCounter,
    cristal: &std::rc::Rc<std::cell::RefCell<crate::desenfoque::Cristal>>,
    fondo: Option<&crate::fondo::Fondo>,
    pantalla: (i32, i32),
    rect: Rectangle<i32, smithay::utils::Physical>,
    radio: f32,
    fuerza: f32,
    alfa: f32,
) {
    if alfa <= 0.001 || rect.size.w <= 0 || rect.size.h <= 0 {
        return;
    }
    let Some(fondo) = fondo else {
        return;
    };
    let encuadre = fondo.encuadre(pantalla);
    if !encuadre.tiene_imagen_detras(crate::fondo::Trozo {
        x: rect.loc.x as f64 / pantalla.0.max(1) as f64,
        y: rect.loc.y as f64 / pantalla.1.max(1) as f64,
        w: rect.size.w as f64 / pantalla.0.max(1) as f64,
        h: rect.size.h as f64 / pantalla.1.max(1) as f64,
    }) {
        return;
    }
    let Some((textura, fondo_tam, fuerza_efectiva)) = cristal.borrow().textura_para(fuerza) else {
        return;
    };
    elementos.push(OverlayElement::Cristal(
        crate::desenfoque::Desenfoque::new(
            id,
            commit,
            rect,
            radio,
            fondo_tam,
            pantalla,
            encuadre,
            textura,
            cristal.clone(),
            fuerza_efectiva,
            alfa,
        )
        .con_fundido(fuerza),
    ));
}
```

---

## 7. `crates/bookos-shell/src/dock.rs` — fondo (60-80)

```rust
pub const MARGIN: f32 = 12.0;

/// El desenfoque ya distingue las zonas claras y oscuras del fondo.
/// Una base más ligera deja que ese contraste se lea a lo largo del dock.
pub fn fondo() -> Color {
    if tema::cristal() {
        return tema::tinte_cristal_barras(if tema::es_claro() {
            tema::hexa(0xf7f6f2, tema::opacidad_cristal(0.74, 0.50))
        } else {
            tema::hexa(0x191b1a, tema::opacidad_cristal(0.72, 0.50))
        });
    }
    let base = if tema::es_claro() {
        tema::card()
    } else {
        tema::mezclar(tema::card(), Color::BLACK, 0.40)
    };
    // En claro, el doble: el 7 % sobre blanco (#F4F7FF con azul) no se veía.
    let tinte = if tema::es_claro() { 0.14 } else { 0.07 };
    tema::mezclar(base, tema::acento(), tinte)
}
```

---

## 8. `crates/bookos-shell/src/emergente/control.rs` — tarjeta (225-252)

```rust
pub fn nivel_barra(x: f32, x0: f32, ancho: f32) -> u8 {
    (((x - x0) / ancho).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// La caja de una tarjeta emergente: fondo, borde, radio y margen del sistema.
// 0.1.0
pub fn tarjeta<'a>(contenido: PanelElement<'a>, ancho: f32, margen: f32) -> PanelElement<'a> {
    container(contenido)
        .padding(margen)
        .width(Length::Fixed(ancho))
        // El radio de fondo no recorta a los hijos por sí solo. Sin este clip,
        // una tarjeta alta podía pintar hasta las esquinas cuadradas del
        // buffer, especialmente al quedar pegada al borde inferior.
        .clip(true)
        .style(|_| container::Style {
            // En Apariencia, el antiguo degradado y los rellenos interiores
            // translúcidos llevaban el repintado a 23 ms a escala 2.
            background: Some(tema::material_fondo(tema::card()).into()),
            border: Border {
                radius: tema::R_POPOVER.into(),
                width: 1.0,
                color: tema::material_borde(tema::borde()),
            },
            ..Default::default()
        })
        .into()
}

```

---

## 9. `crates/bookos-shell/src/bloqueo.rs` — fondo del campo (150-172)

```rust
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

```

---

## 10. `crates/bookos-shell/src/actividad.rs` — isla

### Superficie (186-200)

```rust
/// La isla cerrada es un squircle, no una píldora: con la mitad del alto de
/// radio se leía como un botón de cápsula. 10 es el radio de «botón pequeño» de
/// la tabla del HIG, y a estos 26 px de alto deja esquinas claramente cuadradas.
const RADIO_COMPACTO: f32 = 10.0;
/// La superficie de la isla, en el tono de control del tema (maqueta «Panel e
/// isla»): en oscuro es `card()` (`#1C1C1E`: sobre el panel negro ya se ve
/// dónde pulsar, y el negro puro desaparecía); en claro, `#D8D8DD`, un gris
/// que la separa del panel blanco sin filo. Antes era negra en los dos temas y
/// su texto el del tema oscuro, forzado al pintar (`Shell::draw_actividad`).
// modificado en la 0.2.3
fn isla() -> Color {
    tema::card()
}
/// Radio de la tarjeta abierta con su columna: el de diálogo, el mayor de la
/// tabla del HIG (§4).
```

### Borde y sombra (3091-3107)

```rust
fn borde_isla() -> Border {
    Border {
        color: tema::cristal_borde(),
        width: if tema::cristal() { 1.0 } else { 0.0 },
        ..Default::default()
    }
}

fn sombra_isla() -> Shadow {
    // El reproductor abierto tardaba 32 ms por repintado a escala 2. El
    // borde del cristal separa la isla del fondo sin evaluar la sombra por píxel.
    if tema::cristal() {
        Shadow::default()
    } else {
        tema::sombra_popover()
    }
}
```

---

## 11. `crates/bookos-shell/tests/cristal.rs`

### Ayudantes y comprobación de material (81-140)

```rust

fn comprobar_material(
    nombre: &str,
    (w, h): (u32, u32),
    shell: &mut Shell,
    mut pintar: impl FnMut(&mut Shell, &mut [u8]),
) {
    tema::aplicar_cristal(false);
    shell.invalidar_material();
    let mut opaco = vec![0; (w * h * 4) as usize];
    pintar(shell, &mut opaco);
    tema::aplicar_cristal(true);
    shell.invalidar_material();
    let mut cristal = vec![0; opaco.len()];
    pintar(shell, &mut cristal);
    let cambio = opaco
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cristal.as_chunks::<4>().0)
        .filter(|(antes, despues)| antes[3] == 255 && (165..=239).contains(&despues[3]))
        .count();
    assert!(
        cambio > (w * h / 50) as usize,
        "{nombre}: solo {cambio} píxeles de cristal"
    );
}

fn srgb_a_lineal(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminancia(c: Color) -> f32 {
    0.2126 * srgb_a_lineal(c.r) + 0.7152 * srgb_a_lineal(c.g) + 0.0722 * srgb_a_lineal(c.b)
}

fn contraste(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminancia(a), luminancia(b));
    let (clara, oscura) = if la > lb { (la, lb) } else { (lb, la) };
    (clara + 0.05) / (oscura + 0.05)
}

fn sobre(velo: Color, fondo: Color) -> Color {
    let a = velo.a.clamp(0.0, 1.0);
    Color::from_rgb(
        velo.r * a + fondo.r * (1.0 - a),
        velo.g * a + fondo.g * (1.0 - a),
        velo.b * a + fondo.b * (1.0 - a),
    )
}

fn config_de(tema: Tema, superficies: Superficies) -> Config {
    Config {
        tema,
        superficies,
        ..Default::default()
```

### Contraste WCAG y transparencia (206-323)

```rust

#[test]
fn cristal_cambia_tokens_y_cumple_contraste_wcag_en_claro_y_oscuro() {
    let _guard = TEMA_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tema::aplicar_alto_contraste(false);
    tema::aplicar_efectos_reducidos(false);

    for t in [Tema::Oscuro, Tema::Claro] {
        tema::aplicar(t);
        tema::aplicar_cristal(false);
        assert_eq!(tema::panel().a, 1.0, "panel opaco en {t:?}");
        assert_eq!(dock_fondo().a, 1.0, "dock opaco en {t:?}");

        tema::aplicar_cristal(true);
        let p = tema::panel();
        let d = dock_fondo();
        let s = tema::cristal_superficie();
        assert!(p.a < 0.8 && p.a > 0.3, "panel translúcido en {t:?}: {}", p.a);
        assert!(d.a < 0.8 && d.a > 0.3, "dock translúcido en {t:?}: {}", d.a);
        assert!(
            s.a < 0.8 && s.a > 0.3,
            "superficie cristal translúcida en {t:?}: {}",
            s.a
        );

        // Peor caso tras el desenfoque del compositor: blanco*0.85 en oscuro,
        // negro puro en claro.
        let peor_fondo = if t == Tema::Oscuro {
            Color::from_rgb(0.85, 0.85, 0.85)
        } else {
            Color::BLACK
        };
        let cr_panel = contraste(tema::texto(), sobre(p, peor_fondo));
        let cr_dock = contraste(tema::texto(), sobre(d, peor_fondo));
        let cr_sup = contraste(tema::texto(), sobre(s, peor_fondo));
        assert!(
            cr_panel >= 4.5,
            "contraste insuficiente en panel {t:?}: {cr_panel:.2}"
        );
        assert!(
            cr_dock >= 4.5,
            "contraste insuficiente en dock {t:?}: {cr_dock:.2}"
        );
        assert!(
            cr_sup >= 4.5,
            "contraste insuficiente en superficie {t:?}: {cr_sup:.2}"
        );

        let extremo = if t == Tema::Claro {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let aviso_extremo = tema::mezclar(
            tema::card(),
            extremo,
            if t == Tema::Claro { 0.28 } else { 0.22 },
        );
        for (fondo, texto) in [
            (tema::card(), tema::texto2()),
            (aviso_extremo, tema::aviso_texto2()),
        ] {
            let compuesto = sobre(tema::material_fondo(fondo), extremo);
            let contraste = contraste(texto, compuesto);
            assert!(contraste >= 4.5, "texto secundario en {t:?}: {contraste:.2}");
        }

        // Alto contraste y efectos reducidos devuelven todos a opaco.
        tema::aplicar_alto_contraste(true);
        assert_eq!(tema::panel().a, 1.0);
        assert_eq!(dock_fondo().a, 1.0);
        assert_eq!(tema::cristal_superficie().a, 1.0);
        tema::aplicar_alto_contraste(false);

        tema::aplicar_efectos_reducidos(true);
        assert_eq!(tema::panel().a, 1.0);
        assert_eq!(dock_fondo().a, 1.0);
        assert_eq!(tema::cristal_superficie().a, 1.0);
        tema::aplicar_efectos_reducidos(false);
    }
}

#[test]
fn transparencia_ajusta_las_barras_y_conserva_la_legibilidad() {
    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");

    for t in [Tema::Claro, Tema::Oscuro] {
        let mut shell = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Cristal));
        shell.dock_usar_capas();
        let mut anterior = (256, 256);
        for porcentaje in [0, 50, 100] {
            tema::aplicar_transparencia_cristal(porcentaje);
            shell.invalidar_material();
            let (panel, pw, _, dock, dw, dh) = pintar_barras(&mut shell);
            let alfas = (
                u16::from(alfa_en(&panel, pw, 1, 1)),
                u16::from(alfa_en(&dock, dw, 6, dh / 2)),
            );
            assert!(
                alfas.0 < anterior.0 && alfas.1 < anterior.1,
                "{t:?}, {porcentaje} %"
            );
            if porcentaje == 0 {
                assert_eq!(alfas, (255, 255), "{t:?}");
            }
            anterior = alfas;
        }

        // Extremos tras la adaptación del fondo en el shader de cristal.
        let gris = if t == Tema::Claro { 0.14 } else { 0.85 * 0.86 };
        let fondo = Color::from_rgb(gris, gris, gris);
        for (nombre, color) in [("panel", tema::panel()), ("dock", dock_fondo())] {
            assert!(
                contraste(tema::texto(), sobre(color, fondo)) >= 4.5,
                "{nombre} en {t:?}"
            );
        }
        tema::aplicar_cristal(false);
```

---

## 12. `../BookOS-Settings/src/modules/pages/desktop.js` — vista previa (260-275)

```js
        const ahora=new Date(),min=ahora.getHours()*60+ahora.getMinutes();
        return desde===hasta||!(desde<hasta?min>=desde&&min<hasta:min>=desde||min<hasta);
    };
    const cristalActivo=()=>d.superficies==='cristal'&&cristalDisponible();
    const puedeAjustar=Number.isInteger(d.cristal_transparencia);
    const opacidades=(modo,nivel)=>{
        const oscuro=vistaOscura(modo), fraccion=nivel/50;
        const opacidad=(media,minima)=>fraccion<=1?1+(media-1)*fraccion:media+(minima-media)*(fraccion-1);
        return {
            '--material-barra':opacidad(0.64,0.48),
            '--material-dock':opacidad(oscuro?0.72:0.74,0.50),
            '--material-aviso':opacidad(0.76,0.75),
        };
    };
    const nivelInicial=puedeAjustar?d.cristal_transparencia:50;
    const opacidadInicial=Object.entries(opacidades(d.tema,nivelInicial)).map(([k,v])=>`${k}:${v}`).join(';');
```

---

## 13. `../BookOS-HIG/HIG-IA.md`

### §6 Elevación, transparencia y blur (116-130)

```markdown
## 6. Elevación, transparencia y blur

| Nivel | Sombra | Uso |
|---|---|---|
| 0 | `0 1px 3px rgba(0,0,0,.05), 0 0 0 .5px rgba(0,0,0,.02)` · oscuro: ninguna | tarjetas |
| 1 | `0 4px 20px rgba(0,0,0,.15)` | toast |
| 2 | `0 6px 22px rgba(0,0,0,.18)` + `inset 0 1px 0 rgba(255,255,255,.04)` | popover |
| 3 | `0 20px 56px rgba(0,0,0,.30)` (sudo `0 24px 48px`) | modal |

- Tarjetas en oscuro: sin sombra. Sin sombras para jerarquía interna.
- Blur solo en lo temporal: overlay diálogo `.45` + 6 px · sudo `.55` + 12 px · toast 20 px. Popover: card al 92 %, sin blur.
- El cristal del panel/dock/emergentes lo pone el compositor; una app no desenfoca el escritorio.
- El texto y los controles sobre cristal mantienen el contraste de §2 sobre el fondo real, no sobre un fondo supuesto. Si un fondo lo rompe, lo corrige el compositor en el material (más opacidad o tinte), nunca la app ni el color semántico del componente.
- Con transparencia reducida, alto contraste o coste excesivo medido, usa una superficie opaca del tema; conserva jerarquía con espacio, tinta y límites funcionales. El desenfoque nunca es necesario para leer ni identificar un control.

```

### §16.3 Respuesta, fotogramas y consumo (290-305)

```markdown
### 16.3. Respuesta, fotogramas y consumo

Estos son objetivos de diseño para verificar en hardware identificado; no describen rendimiento ya medido ni garantizan capacidades de la implementación.

| Aspecto | Objetivo y evidencia |
|---|---|
| Respuesta a entrada local | Primer cambio visual/estado de espera en ≤ 100 ms en p95; mide desde la entrada hasta la presentación. Confirmar recepción no equivale a confirmar éxito de una operación externa. |
| Fluidez | Presupuesto por fotograma `1000 / Hz`: 16,7 ms a 60 Hz, 8,3 ms a 120 Hz, 6,9 ms a 144 Hz. Registra intervalos de presentación p95/p99 y proporción de fotogramas que pierden su plazo durante gestos/animaciones; el promedio de FPS no basta. |
| Reposo y energía | Sin bucles de animación ni repintados continuos decorativos cuando no cambia nada visible. Suspende demos y trabajo visual oculto; reproducción o tareas reales mantienen solo lo necesario. Compara CPU/GPU y, si se puede medir, potencia antes/después con la misma carga. |
| Alcance de medición | Anota equipo, GPU/controlador, resolución, escala, Hz, tema, escenario y alimentación. Incluye el equipo mínimo admitido cuando esté definido, o identifica expresamente el equipo de referencia; comprueba alta frecuencia si se anuncia soporte. |

- Duración de una animación y presupuesto de fotograma son cosas distintas. La velocidad sigue el tiempo transcurrido, no un número fijo de fotogramas; cambiar de Hz no altera muelles ni distancias. La entrada puede interrumpir mientras se presenta la transición.
- Saca E/S y cálculo pesado del hilo de interfaz, agrupa cambios y repinta solo lo necesario. Conserva la representación accesible al virtualizar listas. No añadas otra animación para ocultar una espera que debería corregirse.
- Si se mide coste excesivo o está activo el ahorro de energía, reduce primero blur/transparencia, sombras costosas y demos. Conserva foco, contraste, estado y respuesta; aplica el cambio de efectos en un límite estable, sin parpadeos ni variaciones continuas durante un gesto.
- No declares mejora de fluidez, consumo o latencia sin antes/después comparables. Si falta hardware, herramienta o integración, indica exactamente qué objetivo no se pudo medir.

```

### §17 Fuente de verdad y pendientes (306-319)

```markdown
## 17. Fuente de verdad y estado

- El HIG define el comportamiento deseado. El código muestra el comportamiento implementado; una discrepancia no convierte automáticamente el comportamiento existente en norma.
- Si código y HIG difieren, sigue el HIG para trabajo nuevo y señala la discrepancia cuando afecte el cambio. Actualiza esta guía solo cuando la decisión de diseño haya cambiado, no para justificar una desviación accidental. Los contratos de API y la configuración efectiva siguen teniendo como fuente los componentes que los publican.
- La paleta en ejecución sigue siendo la fuente de valores de color efectivos; este documento define cómo elegir y validar sus roles.
- Ante contradicción, esta guía prevalece sobre ejemplos visuales y documentos de `Antiguo-HIG/`. No deduzcas una API, señal o preferencia de un diseño: comprueba el contrato publicado o el código antes de implementarla.
- Excepción visual: documenta necesidad, pantalla/componente afectado, regla que cambia y comprobación de accesibilidad/adaptación. Accesibilidad, contraste y conservación de datos no se rebajan por una preferencia estética. Una limitación técnica se registra como pendiente con su alternativa disponible; no cuenta como cumplimiento.

Pendientes registrados:

- **Paleta en apps sin foco.** `bookos-palette.js` solo relee la paleta en el evento `focus`; una app visible sin foco conserva el color anterior hasta que se activa. Alternativa disponible: la relectura al enfocar. Falta un aviso del cambio entre procesos.
- **Contraste de la paleta generada.** `palette.rs` asigna los roles por tono fijo y no mide los pares que publica. Hasta tener esa comprobación, las semillas extremas (amarillo, cian saturado, casi gris) se verifican a mano.
- **Material del compositor.** El tinte del cristal (`desenfoque.rs`) es constante y no se adapta a la luminancia del fondo. Sin medición sobre fondos difíciles no hay fallo demostrado.

```

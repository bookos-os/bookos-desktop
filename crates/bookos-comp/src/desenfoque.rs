//! El fondo esmerilado que va detrás del panel, el dock y las emergentes.
//!
//! La fuente es el wallpaper reducido en CPU, no una captura del framebuffer.
//! Las texturas y el programa sobreviven a los elementos de cada fotograma:
//! cambiar una ventana no obliga a preparar otra vez el esmerilado.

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
/// sino subiendo una textura ya reducida; ver [`NIVEL`].
///
/// La línea `//_DEFINES_` es obligatoria y va con el guion bajo del final:
/// Smithay la sustituye por sus `#define` antes de compilar, y sin ella —o con
/// el nombre mal escrito— el shader no compila y no dice por qué.
// modified 0.2.4 -- la adaptación al tema solo actúa cerca del extremo
// modified 0.2.4 -- el grano fijo se distingue en los degradados sin animarlos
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
uniform float tema_claro;
uniform float tonal;
uniform float escala_contorno;
uniform float intensidad_contorno;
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

// Subir el tramado de medio nivel a 1,8 % hacía visible su diagonal. Una
// segunda muestra sin esa trama aporta 4,1 niveles RGB de pico a pico.
const float AMPLITUD_GRANO = 0.016;

/// Distancia con signo a un rectángulo redondeado centrado en el origen.
/// Negativa dentro, positiva fuera. Es la fórmula de siempre para esto.
float dist_caja(vec2 p, vec2 medio, float r) {
    vec2 q = abs(p) - medio + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}

void main() {
    // Si hay redondeo, descartar las esquinas antes de muestrear la textura
    // ahorra lecturas y mezcla en los píxeles completamente transparentes.
    // Sin redondeo, `dentro` es 1: solo el prototipo de contorno necesita SDF.
    float dentro = 1.0;
    vec2 p = (v_coords - uv0) / uv_tam * tamano - tamano * 0.5;
    float d = 0.0;
    if (radio > 0.0 || escala_contorno > 0.0) {
        d = dist_caja(p, tamano * 0.5, radio);
    }
    if (radio > 0.0) {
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

    vec3 pesos = vec3(0.2126, 0.7152, 0.0722);
    float luma = dot(c.rgb, pesos);
    // 1,5 y no 1,32: con 1,32 el fondo quedaba gris bajo el velo; el
    // material de macOS satura bastante más lo de detrás.
    float saturacion = 1.5;
    if (tonal > 0.0) {
        float croma = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
        saturacion = mix(1.5, 1.0, smoothstep(0.65, 1.0, croma));
    }
    vec3 vivo = clamp(mix(vec3(luma), c.rgb, saturacion), 0.0, 1.0);
    vec3 fondo = vivo * tinte;

    // La adaptación solo protege el contraste del texto, y eso solo hace
    // falta en el extremo: fondo blanco en oscuro, negro en claro. Antes se
    // empujaba todo el fondo un `adaptacion` hacia negro o blanco por igual
    // (−34 % en oscuro al 100 % de transparencia), y los tonos medios, que
    // no lo necesitan, llegaban apagados: se veía humo, no lo de detrás.
    // Ahora una curva con rodilla en 2·adaptacion deja intacto lo que queda
    // lejos del extremo y lleva el extremo exactamente adonde lo llevaba la
    // mezcla uniforme, que es lo que comprueba `tests/cristal.rs`.
    float k = 2.0 * adaptacion;
    if (tema_claro > 0.5) {
        // La media codificada `m` y no la luminancia: por convexidad de la
        // curva sRGB, mezclar hacia blanco hasta que la media llegue a
        // `objetivo` deja la luminancia por encima de la del gris
        // `adaptacion`, también en colores saturados.
        float m = dot(fondo, pesos);
        float r = max(1.0 - m / max(k, 0.001), 0.0);
        float objetivo = m + adaptacion * r * r;
        fondo = mix(fondo, vec3(1.0), (objetivo - m) / max(1.0 - m, 0.001));
    } else {
        // En oscuro se escala, que conserva el matiz: escalar en sRGB escala
        // la luminancia por la misma potencia en los tres canales, así que
        // basta con medir el gris equivalente `g`. Con `tinte` ≤ 1 por canal,
        // `g` no pasa de `tinte`, y el blanco acaba en tinte·(1 − adaptacion).
        float g = pow(max(dot(pow(fondo, vec3(2.2)), pesos), 0.0), 1.0 / 2.2);
        float r = max(1.0 - (tinte - g) / max(k * tinte, 0.001), 0.0);
        float objetivo = g - adaptacion * tinte * r * r;
        fondo *= objetivo / max(g, 0.001);
    }

    if (escala_contorno > 0.0) {
        // La banda queda dentro del filo del shell (1 lógico), sin otro trazo
        // sobre él ni píxeles fuera de la máscara. La normal analítica evita
        // otras evaluaciones del SDF y no requiere derivadas de GLES.
        vec2 q = abs(p) - tamano * 0.5 + radio;
        vec2 exterior = max(q, 0.0);
        vec2 normal;
        if (length(exterior) > 0.0) {
            normal = normalize(exterior) * sign(p);
        } else {
            normal = q.x > q.y ? vec2(sign(p.x), 0.0) : vec2(0.0, sign(p.y));
        }
        float profundidad = -d / escala_contorno;
        float banda = smoothstep(1.0, 1.75, profundidad)
                    * (1.0 - smoothstep(1.75, 4.0, profundidad));
        float luz = dot(normal, vec2(-0.31622777, -0.94868330));
        // En la esquina de referencia, 1× cambiaba 2 niveles RGB en oscuro
        // y 1 en claro: el velo de las tarjetas atenúa aproximadamente un 76 %.
        // Graduar solo la amplitud permite comparar sin ensanchar otro borde.
        float realce = intensidad_contorno * mix(0.045, 0.035, tema_claro) * max(luz, 0.0) * banda;
        float sombra = intensidad_contorno * mix(0.020, 0.030, tema_claro) * max(-luz, 0.0) * banda;
        fondo = mix(fondo, vec3(1.0), realce) * (1.0 - sombra);
    }
    // El ruido de gradiente entrelazado aguanta mediump, al contrario que un hash
    // con sin(). Se ancla a la pantalla para no obligar a repintar en reposo.
    float grano = fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(0.06711056, 0.00583715))));
    fondo += (grano - 0.5) / 255.0;
    // Los argumentos pequeños conservan la fracción en mediump. La caída en
    // los extremos evita desplazar el blanco y el negro al recortar el grano.
    vec3 semilla = fract(mod(gl_FragCoord.xyx, 251.0) * vec3(0.1031, 0.11369, 0.13787));
    semilla += dot(semilla, semilla.yzx + vec3(1.7, 2.1, 2.5));
    float textura = fract((semilla.x + semilla.y) * semilla.z);
    float margen_grano = smoothstep(0.07, 0.20, luma) * (1.0 - smoothstep(0.80, 0.93, luma));
    fondo += (textura - 0.5) * AMPLITUD_GRANO * margen_grano;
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
    prototipos: Prototipos,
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

/// Variantes internas leídas una vez: no hay sondeo ni cambios durante un gesto.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Prototipos {
    tonal: bool,
    contorno: IntensidadContorno,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum IntensidadContorno {
    #[default]
    Desactivado,
    X1,
    X2,
    X3,
    X4,
}

impl IntensidadContorno {
    fn desde_valor(valor: Option<&str>) -> Self {
        match valor {
            Some("1") => Self::X1,
            Some("2") => Self::X2,
            Some("3") => Self::X3,
            Some("4") => Self::X4,
            _ => Self::Desactivado,
        }
    }

    fn para_composicion(
        modo: bookos_shell::tema::ComposicionCristal,
        anterior: Option<&str>,
    ) -> Self {
        use bookos_shell::tema::ComposicionCristal;
        match modo {
            ComposicionCristal::A => Self::X3,
            ComposicionCristal::B | ComposicionCristal::C => Self::Desactivado,
            // Sin variable, el filo con luz a ×2: a ×1 cambiaba 1-2 niveles y
            // no se distinguía; `BOOKOS_CRISTAL_CONTORNO=0` lo apaga.
            ComposicionCristal::Original => Self::desde_valor(anterior.or(Some("2"))),
        }
    }

    fn factor(self) -> f32 {
        match self {
            Self::Desactivado => 0.0,
            Self::X1 => 1.0,
            Self::X2 => 2.0,
            Self::X3 => 3.0,
            Self::X4 => 4.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PerfilCristal {
    Superficie { escala: f32 },
    Fondo,
    Isla,
}

impl PerfilCristal {
    fn parametros(self, prototipos: Prototipos, cristal: bool) -> (f32, f32) {
        if !cristal || self == Self::Isla {
            return (0.0, 0.0);
        }
        let escala = match self {
            Self::Superficie { escala }
                if prototipos.contorno != IntensidadContorno::Desactivado =>
            {
                escala
            }
            _ => 0.0,
        };
        (u8::from(prototipos.tonal) as f32, escala)
    }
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
                    "tema_claro",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "tonal",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "escala_contorno",
                    smithay::backend::renderer::gles::UniformType::_1f,
                ),
                smithay::backend::renderer::gles::UniformName::new(
                    "intensidad_contorno",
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
                prototipos: Prototipos {
                    // Por defecto: no satura más lo que ya es muy saturado.
                    // `BOOKOS_CRISTAL_TONAL=0` lo apaga para comparar.
                    tonal: std::env::var("BOOKOS_CRISTAL_TONAL").as_deref() != Ok("0"),
                    contorno: IntensidadContorno::para_composicion(
                        bookos_shell::tema::composicion_cristal(),
                        std::env::var("BOOKOS_CRISTAL_CONTORNO").ok().as_deref(),
                    ),
                },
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

    /// Sube el fondo reducido, sin mipmaps, al cargarlo y cuando cambia
    /// el fotograma de una animación.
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
pub(crate) fn suavizar_para_pantalla(rgba: &[u8], tam: (i32, i32)) -> (Vec<u8>, (i32, i32)) {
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
/// Se coloca justo debajo de su superficie y sustituye el contenido tapado
/// por el wallpaper esmerilado, sin leer las ventanas.
#[derive(Clone)]
pub struct Desenfoque {
    region_contextual: Option<Rectangle<i32, Physical>>,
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
    /// Es el paso efectivo devuelto por `textura_para`, no la fuerza solicitada:
    /// las superficies y el launchpad comparten hoy la textura suave y paso 1.
    fuerza: f32,
    /// Opacidad del desenfoque (0..=1). 1,0 en reposo para aprovechar
    /// [`opaque_regions`]; menor durante el fundido del launchpad.
    alfa: f32,
    anterior: Option<(GlesTexture, (i32, i32), crate::fondo::Encuadre)>,
    avance: f32,
    perfil: PerfilCristal,
}

impl Desenfoque {
    pub(crate) fn usar_contextual(&mut self, textura: GlesTexture, region: Rectangle<i32, Physical>, commit: CommitCounter) {
        self.region_contextual = Some(region);
        self.textura = textura;
        self.fondo_tam = (region.size.w, region.size.h);
        self.fuerza = 1.0;
        self.commit = commit;
    }

    // modified 0.2.4 -- también la isla: solo esmerilaba el fondo de pantalla
    // y no las ventanas que tenía debajo
    pub(crate) fn admite_contextual(&self) -> bool {
        self.anterior.is_none()
            && matches!(
                self.perfil,
                PerfilCristal::Superficie { .. } | PerfilCristal::Isla
            )
    }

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
        perfil: PerfilCristal,
    ) -> Self {
        Self {
            region_contextual: None,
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
            perfil,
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
        let (tonal, escala_contorno) = self
            .perfil
            .parametros(cristal.prototipos, bookos_shell::tema::cristal());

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
        let src: Rectangle<f64, BufferCoords> = if let Some(region) = self.region_contextual {
            Rectangle::new(((self.rect.loc.x - region.loc.x) as f64, (self.rect.loc.y - region.loc.y) as f64).into(), (tam.0 as f64, tam.1 as f64).into())
        } else { Rectangle::new(
            (detras.x * ancho_fondo, detras.y * alto_fondo).into(),
            (detras.w * ancho_fondo, detras.h * alto_fondo).into(),
        ) };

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
                Uniform::new(
                    "tema_claro",
                    if bookos_shell::tema::es_claro() {
                        1.0f32
                    } else {
                        0.0
                    },
                ),
                Uniform::new("tonal", tonal),
                Uniform::new("escala_contorno", escala_contorno),
                Uniform::new("intensidad_contorno", cristal.prototipos.contorno.factor()),
                Uniform::new("radio", self.radio),
                Uniform::new(
                    "adaptacion",
                    if bookos_shell::tema::cristal() {
                        bookos_shell::tema::adaptacion_cristal()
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

    #[test]
    fn composicion_no_acumula_el_contorno_gpu_con_el_borde_integrado() {
        use bookos_shell::tema::ComposicionCristal;
        for modo in [ComposicionCristal::B, ComposicionCristal::C] {
            assert_eq!(
                IntensidadContorno::para_composicion(modo, Some("4")),
                IntensidadContorno::Desactivado
            );
        }
        assert_eq!(
            IntensidadContorno::para_composicion(ComposicionCristal::A, Some("4")),
            IntensidadContorno::X3
        );
        assert_eq!(
            IntensidadContorno::para_composicion(ComposicionCristal::Original, Some("4")),
            IntensidadContorno::X4
        );
    }

    #[test]
    fn contorno_admite_cuatro_intensidades_y_conserva_la_activacion_anterior() {
        for (valor, factor) in [("0", 0.0), ("1", 1.0), ("2", 2.0), ("3", 3.0), ("4", 4.0)] {
            assert_eq!(
                IntensidadContorno::desde_valor(Some(valor)).factor(),
                factor
            );
        }
        for valor in [None, Some(""), Some("5"), Some("-1"), Some("2.5")] {
            assert_eq!(
                IntensidadContorno::desde_valor(valor),
                IntensidadContorno::Desactivado
            );
        }
    }

    #[test]
    fn prototipos_independientes_respetan_opaco_isla_y_fondo() {
        for tonal in [false, true] {
            for contorno in [
                IntensidadContorno::Desactivado,
                IntensidadContorno::X1,
                IntensidadContorno::X2,
                IntensidadContorno::X3,
                IntensidadContorno::X4,
            ] {
                let prototipos = Prototipos { tonal, contorno };
                let superficie = PerfilCristal::Superficie { escala: 1.75 };
                let esperados = (
                    u8::from(tonal) as f32,
                    if contorno == IntensidadContorno::Desactivado {
                        0.0
                    } else {
                        1.75
                    },
                );
                assert_eq!(superficie.parametros(prototipos, true), esperados);
                assert_eq!(superficie.parametros(prototipos, false), (0.0, 0.0));
                assert_eq!(PerfilCristal::Isla.parametros(prototipos, true), (0.0, 0.0));
                assert_eq!(
                    PerfilCristal::Fondo.parametros(prototipos, true),
                    (esperados.0, 0.0)
                );
            }
        }
    }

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

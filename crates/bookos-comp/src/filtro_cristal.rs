//! Filtro regional aislado: Dual Kawase, cuatro reducciones 2× y cuatro
//! ampliaciones 2× de vuelta hasta 1/2.
//!
//! Antes se reducía con una media 2×2 hasta 1/16, se suavizaba allí y el
//! shader del material ampliaba ×16 de golpe con el filtro bilineal. Eso
//! dejaba una retícula de rombos sobre texto y, al moverse lo de detrás, cada
//! píxel de desplazamiento cambiaba qué bloque de 16×16 se promediaba: el
//! cristal parpadeaba al hacer scroll bajo el dock. Ver la prueba
//! `medir_parpadeo_y_anchura_del_cristal` para los números.
#![allow(dead_code)]

use super::FuenteGpu;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{Capability, GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{ContextId, Offscreen, Renderer, Texture};
use smithay::utils::{Physical, Rectangle, Size};

const VERTICE_GLES: &str = r#"#version 100
attribute vec2 pos;
varying vec2 v_coords;
void main() {
    v_coords = pos * 0.5 + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const FRAGMENTO_GLES: &str = r#"#version 100
precision mediump float;
uniform sampler2D tex;
uniform vec2 paso;
uniform vec2 limite;
uniform float reducir;
varying vec2 v_coords;
vec4 muestra(vec2 p) {
    return texture2D(tex, clamp(p, limite, vec2(1.0) - limite));
}
void main() {
    vec4 c;
    if (reducir > 0.5) {
        // Centro con peso 4 y las cuatro diagonales: las muestras se solapan
        // entre texels vecinos de la salida, al contrario que la media 2×2,
        // y una línea fina no salta de un texel a otro al moverse.
        c = (muestra(v_coords) * 4.0
          + muestra(v_coords + paso) + muestra(v_coords - paso)
          + muestra(v_coords + vec2(paso.x, -paso.y))
          + muestra(v_coords + vec2(-paso.x, paso.y))) / 8.0;
    } else {
        c = (muestra(v_coords + vec2(-2.0 * paso.x, 0.0))
          + muestra(v_coords + vec2(2.0 * paso.x, 0.0))
          + muestra(v_coords + vec2(0.0, -2.0 * paso.y))
          + muestra(v_coords + vec2(0.0, 2.0 * paso.y))
          + 2.0 * (muestra(v_coords + paso) + muestra(v_coords - paso)
                 + muestra(v_coords + vec2(paso.x, -paso.y))
                 + muestra(v_coords + vec2(-paso.x, paso.y)))) / 12.0;
    }
    gl_FragColor = c;
}
"#;

const TRIANGULO_PANTALLA: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];

/// Estado GLES2 compartido entre todas las zonas de cristal de una salida:
/// un único shader compilado, un único FBO y un triángulo a pantalla completa.
pub struct ContextoFiltro {
    estado: Option<EstadoGlFiltro>,
}

#[derive(Clone)]
struct EstadoGlFiltro {
    contexto: ContextId<GlesTexture>,
    programa: ffi::types::GLuint,
    fbo: ffi::types::GLuint,
    vbo: ffi::types::GLuint,
    loc_pos: u32,
    loc_tex: ffi::types::GLint,
    loc_paso: ffi::types::GLint,
    loc_limite: ffi::types::GLint,
    loc_reducir: ffi::types::GLint,
}

impl Default for ContextoFiltro {
    fn default() -> Self {
        Self::nuevo()
    }
}

impl ContextoFiltro {
    pub fn nuevo() -> Self {
        Self { estado: None }
    }

    pub fn limpiar(&mut self, renderer: &mut GlesRenderer) {
        let Some(estado) = self.estado.take() else {
            return;
        };
        if renderer.context_id() != estado.contexto {
            return;
        }
        let _ = renderer.with_context(|gl| unsafe {
            if estado.programa != 0 {
                gl.DeleteProgram(estado.programa);
            }
            if estado.fbo != 0 {
                gl.DeleteFramebuffers(1, &estado.fbo);
            }
            if estado.vbo != 0 {
                gl.DeleteBuffers(1, &estado.vbo);
            }
        });
    }

    fn asegurar(&mut self, renderer: &mut GlesRenderer) -> anyhow::Result<EstadoGlFiltro> {
        let contexto = renderer.context_id();
        if let Some(estado) = self.estado.as_ref()
            && estado.contexto == contexto
        {
            return Ok(estado.clone());
        }
        self.limpiar(renderer);
        let estado = renderer
            .with_context(|gl| unsafe { crear_estado_gl(gl, contexto.clone()) })
            .map_err(|e| anyhow::anyhow!("contexto GLES para filtro: {e}"))??;
        self.estado = Some(estado.clone());
        Ok(estado)
    }
}

unsafe fn compilar_shader_gl(
    gl: &ffi::Gles2,
    tipo: ffi::types::GLenum,
    fuente: &str,
) -> anyhow::Result<ffi::types::GLuint> {
    let shader = unsafe { gl.CreateShader(tipo) };
    anyhow::ensure!(shader != 0, "CreateShader devolvió 0");
    let ptr = fuente.as_ptr() as *const ffi::types::GLchar;
    let len = fuente.len() as ffi::types::GLint;
    unsafe {
        gl.ShaderSource(shader, 1, &ptr, &len);
        gl.CompileShader(shader);
    }
    let mut ok = ffi::FALSE as ffi::types::GLint;
    unsafe { gl.GetShaderiv(shader, ffi::COMPILE_STATUS, &mut ok) };
    if ok == ffi::FALSE as ffi::types::GLint {
        let mut max_len = 0;
        unsafe { gl.GetShaderiv(shader, ffi::INFO_LOG_LENGTH, &mut max_len) };
        let mut log = vec![0u8; max_len.max(1) as usize];
        let mut len = 0;
        unsafe {
            gl.GetShaderInfoLog(
                shader,
                log.len() as ffi::types::GLint,
                &mut len,
                log.as_mut_ptr() as *mut ffi::types::GLchar,
            );
            gl.DeleteShader(shader);
        }
        let msg = String::from_utf8_lossy(&log[..len.max(0) as usize]);
        anyhow::bail!("error compilando shader del filtro: {msg}");
    }
    Ok(shader)
}

unsafe fn crear_estado_gl(
    gl: &ffi::Gles2,
    contexto: ContextId<GlesTexture>,
) -> anyhow::Result<EstadoGlFiltro> {
    let vert = unsafe { compilar_shader_gl(gl, ffi::VERTEX_SHADER, VERTICE_GLES)? };
    let frag = match unsafe { compilar_shader_gl(gl, ffi::FRAGMENT_SHADER, FRAGMENTO_GLES) } {
        Ok(f) => f,
        Err(err) => {
            unsafe { gl.DeleteShader(vert) };
            return Err(err);
        }
    };
    let programa = unsafe { gl.CreateProgram() };
    unsafe {
        gl.AttachShader(programa, vert);
        gl.AttachShader(programa, frag);
        gl.LinkProgram(programa);
        gl.DetachShader(programa, vert);
        gl.DetachShader(programa, frag);
        gl.DeleteShader(vert);
        gl.DeleteShader(frag);
    }
    let mut ok = ffi::FALSE as ffi::types::GLint;
    unsafe { gl.GetProgramiv(programa, ffi::LINK_STATUS, &mut ok) };
    if ok == ffi::FALSE as ffi::types::GLint {
        let mut max_len = 0;
        unsafe { gl.GetProgramiv(programa, ffi::INFO_LOG_LENGTH, &mut max_len) };
        let mut log = vec![0u8; max_len.max(1) as usize];
        let mut len = 0;
        unsafe {
            gl.GetProgramInfoLog(
                programa,
                log.len() as ffi::types::GLint,
                &mut len,
                log.as_mut_ptr() as *mut ffi::types::GLchar,
            );
            gl.DeleteProgram(programa);
        }
        let msg = String::from_utf8_lossy(&log[..len.max(0) as usize]);
        anyhow::bail!("error enlazando programa del filtro: {msg}");
    }
    let loc_pos = unsafe { gl.GetAttribLocation(programa, c"pos".as_ptr()) };
    if loc_pos < 0 {
        unsafe { gl.DeleteProgram(programa) };
        anyhow::bail!("atributo 'pos' ausente en el shader del filtro");
    }
    let loc_tex = unsafe { gl.GetUniformLocation(programa, c"tex".as_ptr()) };
    let loc_paso = unsafe { gl.GetUniformLocation(programa, c"paso".as_ptr()) };
    let loc_limite = unsafe { gl.GetUniformLocation(programa, c"limite".as_ptr()) };
    let loc_reducir = unsafe { gl.GetUniformLocation(programa, c"reducir".as_ptr()) };

    let mut fbo = 0;
    let mut vbo = 0;
    unsafe {
        gl.GenFramebuffers(1, &mut fbo);
        gl.GenBuffers(1, &mut vbo);
        gl.BindBuffer(ffi::ARRAY_BUFFER, vbo);
        gl.BufferData(
            ffi::ARRAY_BUFFER,
            std::mem::size_of_val(&TRIANGULO_PANTALLA) as isize,
            TRIANGULO_PANTALLA.as_ptr() as *const _,
            ffi::STATIC_DRAW,
        );
        gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
    }
    Ok(EstadoGlFiltro {
        contexto,
        programa,
        fbo,
        vbo,
        loc_pos: loc_pos as u32,
        loc_tex,
        loc_paso,
        loc_limite,
        loc_reducir,
    })
}

/// Una instancia por fuente regional; el resultado se sobrescribe al actualizar.
pub struct FiltroRegional {
    recursos: Option<Recursos>,
    contexto_local: ContextoFiltro,
}

struct Recursos {
    contexto: ContextId<GlesTexture>,
    tamano: Size<i32, smithay::utils::Buffer>,
    /// De 1/2 a 1/16. Al volver, cada ampliación sobrescribe el nivel de su
    /// tamaño: Dual Kawase no vuelve a leer la bajada, y así no hace falta
    /// una segunda cadena de texturas.
    niveles: Vec<GlesTexture>,
    fuente: u32,
    version: u64,
    region: Rectangle<i32, Physical>,
    valido: bool,
    sincronizacion: SyncPoint,
}

pub struct CristalFiltrado {
    pub textura: GlesTexture,
    /// Solo este interior evita extender artificialmente los bordes del recorte.
    pub interior: Rectangle<i32, Physical>,
    pub region: Rectangle<i32, Physical>,
    pub sincronizacion: SyncPoint,
    pub actualizado: bool,
}

// Alcance de cada pasada, con D = DESPLAZAMIENTO y contando el texel que
// añade el filtro bilineal: bajando, D/2 texels de entrada más uno
// (2,25 × 1+2+4+8 = 33,75 px); subiendo, D más uno (3,5 × 16+8+4+2 =
// 105 px); y el material, ±0,75 texels de 1/2 más uno (3,5 px). 142,25 se
// redondea a 144.
pub const MARGEN_FILTRO: i32 = 144;
/// Separación de las muestras, en medios texels de la entrada.
///
/// 2,5 iguala la fuerza del filtro anterior: un borde blanco/negro pasa del
/// 90 al 10 % en 76 px con los dos (1 → 33 px, 2 → 63, 3 → 92). Medido con
/// `medir_parpadeo_y_anchura_del_cristal`.
const DESPLAZAMIENTO: f32 = 2.5;

impl FiltroRegional {
    pub fn nuevo() -> Self {
        Self {
            recursos: None,
            contexto_local: ContextoFiltro::nuevo(),
        }
    }

    pub fn limpiar(&mut self, renderer: &mut GlesRenderer) {
        self.recursos = None;
        self.contexto_local.limpiar(renderer);
    }

    /// `FuenteRegional` debe capturar el área visible ampliada por MARGEN_FILTRO.
    /// El resultado aún no incluye tinte, saturación ni la mezcla del material.
    // modified 0.2.4 -- Dual Kawase: vuelve por pasos hasta 1/2 en vez de dejar 1/16
    pub fn filtrar(
        &mut self,
        renderer: &mut GlesRenderer,
        fuente: &FuenteGpu,
    ) -> anyhow::Result<CristalFiltrado> {
        let mut local = std::mem::take(&mut self.contexto_local);
        let res = self.filtrar_con(renderer, fuente, &mut local);
        self.contexto_local = local;
        res
    }

    /// Variante que reutiliza un [`ContextoFiltro`] compartido entre todas las
    /// zonas de cristal de la salida, ejecutando las 7 pasadas Dual Kawase en
    /// un único FBO sin flushes ni cercos intermedios.
    pub fn filtrar_con(
        &mut self,
        renderer: &mut GlesRenderer,
        fuente: &FuenteGpu,
        compartido: &mut ContextoFiltro,
    ) -> anyhow::Result<CristalFiltrado> {
        anyhow::ensure!(
            renderer.context_id() == fuente.contexto,
            "la fuente pertenece a otro contexto GLES"
        );
        let tamano = fuente.textura.size();
        let interior = interior_valido(fuente.region, fuente.limites);
        anyhow::ensure!(
            interior.size.w > 0 && interior.size.h > 0,
            "la región no contiene un interior con margen suficiente"
        );
        let estado = compartido.asegurar(renderer)?;
        if self
            .recursos
            .as_ref()
            .is_none_or(|r| r.contexto != fuente.contexto || r.tamano != tamano)
        {
            let mut niveles: Vec<GlesTexture> = Vec::with_capacity(4);
            let mut t = tamano;
            for _ in 0..4 {
                t = ((t.w + 1) / 2, (t.h + 1) / 2).into();
                niveles.push(renderer.create_buffer(Fourcc::Abgr8888, t)?);
            }
            renderer
                .with_context(|gl| unsafe {
                    for tex in &niveles {
                        gl.BindTexture(ffi::TEXTURE_2D, tex.tex_id());
                        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
                        gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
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
                    }
                    gl.BindTexture(ffi::TEXTURE_2D, 0);
                    gl.BindFramebuffer(ffi::FRAMEBUFFER, estado.fbo);
                    gl.FramebufferTexture2D(
                        ffi::FRAMEBUFFER,
                        ffi::COLOR_ATTACHMENT0,
                        ffi::TEXTURE_2D,
                        niveles[0].tex_id(),
                        0,
                    );
                    let status = gl.CheckFramebufferStatus(ffi::FRAMEBUFFER);
                    gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
                    anyhow::ensure!(
                        status == ffi::FRAMEBUFFER_COMPLETE,
                        "FBO del filtro regional incompleto: {status:#x}"
                    );
                    Ok(())
                })
                .map_err(|e| anyhow::anyhow!("configurando texturas del filtro: {e}"))??;
            self.recursos = Some(Recursos {
                contexto: fuente.contexto.clone(),
                tamano,
                niveles,
                fuente: 0,
                version: 0,
                region: fuente.region,
                valido: false,
                sincronizacion: SyncPoint::signaled(),
            });
        }
        let r = self
            .recursos
            .as_mut()
            .expect("recursos creados para la fuente");
        let actualizar = !r.valido
            || r.version != fuente.version
            || r.fuente != fuente.textura.tex_id()
            || r.region != fuente.region;
        if actualizar {
            r.valido = false;
            let instancing = renderer.capabilities().contains(&Capability::Instancing);
            let src_id = fuente.textura.tex_id();
            let src_tam = fuente.textura.size();
            let niveles_meta: Vec<(u32, Size<i32, smithay::utils::Buffer>)> =
                r.niveles.iter().map(|t| (t.tex_id(), t.size())).collect();
            renderer
                .with_context(|gl| unsafe {
                    gl.Disable(ffi::SCISSOR_TEST);
                    gl.Disable(ffi::BLEND);
                    gl.UseProgram(estado.programa);
                    gl.BindFramebuffer(ffi::FRAMEBUFFER, estado.fbo);
                    gl.ActiveTexture(ffi::TEXTURE0);
                    gl.Uniform1i(estado.loc_tex, 0);
                    gl.BindTexture(ffi::TEXTURE_2D, src_id);
                    gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MIN_FILTER, ffi::LINEAR as i32);
                    gl.TexParameteri(ffi::TEXTURE_2D, ffi::TEXTURE_MAG_FILTER, ffi::LINEAR as i32);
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
                    gl.BindBuffer(ffi::ARRAY_BUFFER, estado.vbo);
                    gl.EnableVertexAttribArray(estado.loc_pos);
                    if instancing {
                        gl.VertexAttribDivisor(estado.loc_pos, 0);
                    }
                    gl.VertexAttribPointer(
                        estado.loc_pos,
                        2,
                        ffi::FLOAT,
                        ffi::FALSE,
                        0,
                        std::ptr::null(),
                    );

                    let pasada_gl = |in_id: u32,
                                     in_tam: Size<i32, smithay::utils::Buffer>,
                                     out_id: u32,
                                     out_tam: Size<i32, smithay::utils::Buffer>,
                                     reducir: bool| {
                        gl.FramebufferTexture2D(
                            ffi::FRAMEBUFFER,
                            ffi::COLOR_ATTACHMENT0,
                            ffi::TEXTURE_2D,
                            out_id,
                            0,
                        );
                        gl.Viewport(0, 0, out_tam.w, out_tam.h);
                        gl.BindTexture(ffi::TEXTURE_2D, in_id);
                        gl.Uniform2f(
                            estado.loc_paso,
                            DESPLAZAMIENTO * 0.5 / in_tam.w as f32,
                            DESPLAZAMIENTO * 0.5 / in_tam.h as f32,
                        );
                        gl.Uniform2f(
                            estado.loc_limite,
                            0.5 / in_tam.w as f32,
                            0.5 / in_tam.h as f32,
                        );
                        gl.Uniform1f(estado.loc_reducir, if reducir { 1.0 } else { 0.0 });
                        gl.DrawArrays(ffi::TRIANGLES, 0, 3);
                    };

                    let (mut in_id, mut in_tam) = (src_id, src_tam);
                    for &(out_id, out_tam) in &niveles_meta {
                        pasada_gl(in_id, in_tam, out_id, out_tam, true);
                        in_id = out_id;
                        in_tam = out_tam;
                    }
                    for i in (0..niveles_meta.len() - 1).rev() {
                        let (in_id, in_tam) = niveles_meta[i + 1];
                        let (out_id, out_tam) = niveles_meta[i];
                        pasada_gl(in_id, in_tam, out_id, out_tam, false);
                    }

                    gl.DisableVertexAttribArray(estado.loc_pos);
                    gl.BindBuffer(ffi::ARRAY_BUFFER, 0);
                    gl.BindTexture(ffi::TEXTURE_2D, 0);
                    gl.UseProgram(0);
                    gl.BindFramebuffer(ffi::FRAMEBUFFER, 0);
                })
                .map_err(|e| anyhow::anyhow!("ejecutando filtro regional: {e}"))?;

            r.sincronizacion = SyncPoint::signaled();
            r.fuente = fuente.textura.tex_id();
            r.version = fuente.version;
            r.region = fuente.region;
            r.valido = true;
        }
        Ok(CristalFiltrado {
            textura: r.niveles[0].clone(),
            interior,
            region: fuente.region,
            sincronizacion: r.sincronizacion.clone(),
            actualizado: actualizar,
        })
    }
}

// En el borde real de salida el clamp del shader extiende el último texel;
// solo los límites artificiales del recorte necesitan el halo completo.
pub(crate) fn interior_valido(
    region: Rectangle<i32, Physical>,
    limites: Rectangle<i32, Physical>,
) -> Rectangle<i32, Physical> {
    let izquierda = if region.loc.x == limites.loc.x {
        0
    } else {
        MARGEN_FILTRO
    };
    let arriba = if region.loc.y == limites.loc.y {
        0
    } else {
        MARGEN_FILTRO
    };
    let derecha = if region.loc.x + region.size.w == limites.loc.x + limites.size.w {
        0
    } else {
        MARGEN_FILTRO
    };
    let abajo = if region.loc.y + region.size.h == limites.loc.y + limites.size.h {
        0
    } else {
        MARGEN_FILTRO
    };
    Rectangle::new(
        (region.loc.x + izquierda, region.loc.y + arriba).into(),
        (
            (region.size.w - izquierda - derecha).max(0),
            (region.size.h - arriba - abajo).max(0),
        )
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fuente_cristal::FuenteRegional;
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::{Id, Kind};
    use smithay::backend::renderer::utils::CommitCounter;
    use smithay::output::{Mode, Output, PhysicalProperties, Scale as Escala, Subpixel};
    use smithay::utils::Transform;

    #[test]
    #[ignore = "requiere EGL y BOOKOS_CRISTAL_CONTEXTUAL=1"]
    fn captura_y_filtrado_gles_reutilizan_el_resultado_sin_dano() -> anyhow::Result<()> {
        let dispositivo = EGLDevice::enumerate()?
            .next()
            .ok_or_else(|| anyhow::anyhow!("no hay dispositivo EGL para la prueba"))?;
        // EGL conserva la propiedad del dispositivo durante la vida del contexto.
        let display = unsafe { EGLDisplay::new(dispositivo)? };
        let contexto = EGLContext::new(&display)?;
        let mut renderer = unsafe { GlesRenderer::new(contexto)? };
        let salida = Output::new(
            "prueba-regional".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BookOS".into(),
                model: "Prueba GLES".into(),
            },
        );
        salida.change_current_state(
            Some(Mode {
                size: (512, 384).into(),
                refresh: 60000,
            }),
            Some(Transform::Normal),
            Some(Escala::Fractional(1.75)),
            Some((0, 0).into()),
        );
        let elementos = [SolidColorRenderElement::new(
            Id::new(),
            Rectangle::from_size((512, 384).into()),
            CommitCounter::default(),
            [0.4, 0.6, 0.8, 1.0],
            Kind::Unspecified,
        )];
        // Lejos de los bordes de la salida: el interior pierde MARGEN_FILTRO
        // por cada lado y aún le quedan 112×72.
        let region = Rectangle::new((8, 8).into(), (400, 360).into());
        let mut captura = FuenteRegional::nueva(&salida);
        let mut filtro = FiltroRegional::nuevo();
        let fuente = captura
            .actualizar(&mut renderer, region, &elementos)?
            .expect("interruptor experimental activo en la prueba");
        assert!(fuente.actualizado);
        let primero = filtro.filtrar(&mut renderer, &fuente)?;
        primero.sincronizacion.wait()?;
        assert_eq!(primero.textura.size(), (200, 180).into());
        let fuente = captura
            .actualizar(&mut renderer, region, &elementos)?
            .expect("interruptor experimental activo en la prueba");
        assert!(!fuente.actualizado);
        let segundo = filtro.filtrar(&mut renderer, &fuente)?;
        assert!(!segundo.actualizado);
        assert_eq!(primero.textura.tex_id(), segundo.textura.tex_id());
        segundo.sincronizacion.wait()?;
        let cambio = [SolidColorRenderElement::new(
            Id::new(),
            Rectangle::from_size((512, 384).into()),
            CommitCounter::default(),
            [0.8, 0.2, 0.1, 1.0],
            Kind::Unspecified,
        )];
        let pendiente = captura
            .actualizar(&mut renderer, region, &cambio)?
            .expect("interruptor experimental activo en la prueba");
        assert!(pendiente.actualizado);
        pendiente.sincronizacion.wait()?;
        // Un consumidor puede saltarse una versión y recibir después un frame
        // sin daño nuevo: el booleano actualizado por sí solo perdería el cambio.
        let fuente = captura
            .actualizar(&mut renderer, region, &cambio)?
            .expect("interruptor experimental activo en la prueba");
        assert!(!fuente.actualizado);
        let tercero = filtro.filtrar(&mut renderer, &fuente)?;
        assert!(tercero.actualizado);
        assert_eq!(primero.textura.tex_id(), tercero.textura.tex_id());
        tercero.sincronizacion.wait()?;
        salida.change_current_state(
            None,
            Some(Transform::_90),
            Some(Escala::Fractional(1.25)),
            None,
        );
        let borde = Rectangle::from_size((384, 512).into());
        let fuente = captura
            .actualizar(&mut renderer, borde, &cambio)?
            .expect("interruptor experimental activo en la prueba");
        fuente.sincronizacion.wait()?;
        let rotado = filtro.filtrar(&mut renderer, &fuente)?;
        assert_eq!(rotado.interior, borde);
        assert_eq!(rotado.textura.size(), (192, 256).into());
        rotado.sincronizacion.wait()?;
        Ok(())
    }
}

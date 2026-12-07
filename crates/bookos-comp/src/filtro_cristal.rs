//! Filtro regional aislado: cuatro reducciones 2× y dos iteraciones H/V.
#![allow(dead_code)]

use super::FuenteGpu;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::gles::{
    GlesRenderer, GlesTexProgram, GlesTexture, Uniform, UniformName, UniformType,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, ContextId, Frame, Offscreen, Renderer, Texture};
use smithay::utils::{Physical, Rectangle, Size, Transform};

const FRAGMENTO: &str = r#"#version 100
//_DEFINES_
precision mediump float;
uniform sampler2D tex;
uniform float alpha;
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
        c = (muestra(v_coords + paso) + muestra(v_coords - paso)
          + muestra(v_coords + vec2(paso.x, -paso.y))
          + muestra(v_coords + vec2(-paso.x, paso.y))) * 0.25;
    } else {
        c = (muestra(v_coords - paso) + 2.0 * muestra(v_coords)
          + muestra(v_coords + paso)) * 0.25;
    }
    gl_FragColor = c * alpha;
}
"#;

/// Una instancia por fuente regional; el resultado se sobrescribe al actualizar.
pub struct FiltroRegional {
    recursos: Option<Recursos>,
}

struct Recursos {
    contexto: ContextId<GlesTexture>,
    tamano: Size<i32, smithay::utils::Buffer>,
    programa: GlesTexProgram,
    niveles: Vec<GlesTexture>,
    temporal: GlesTexture,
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

// Las muestras a ±1,5 texels reparten el peso entre los vecinos 1 y 2.
// Dos iteraciones alcanzan cuatro texels (64 px), más 7,5 de reducción
// y 16 de reconstrucción: el halo se redondea hacia fuera a 88 físicos.
pub const MARGEN_FILTRO: i32 = 88;
const SEPARACION_FILTRO: f32 = 1.5;

impl FiltroRegional {
    pub fn nuevo() -> Self {
        Self { recursos: None }
    }

    /// `FuenteRegional` debe capturar el área visible ampliada por MARGEN_FILTRO.
    /// El resultado aún no incluye tinte, saturación ni la mezcla del material.
    pub fn filtrar(
        &mut self,
        renderer: &mut GlesRenderer,
        fuente: &FuenteGpu,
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
        if self
            .recursos
            .as_ref()
            .is_none_or(|r| r.contexto != fuente.contexto || r.tamano != tamano)
        {
            // El programa no depende del tamaño: recompilarlo costaba ~3 ms
            // (medido en la iGPU) en cada fotograma de un deslizamiento que
            // cambia el tamaño de la región.
            let programa = match self.recursos.take() {
                Some(r) if r.contexto == fuente.contexto => r.programa,
                _ => renderer.compile_custom_texture_shader(
                    FRAGMENTO,
                    &[
                        UniformName::new("paso", UniformType::_2f),
                        UniformName::new("limite", UniformType::_2f),
                        UniformName::new("reducir", UniformType::_1f),
                    ],
                )?,
            };
            let mut niveles = Vec::with_capacity(4);
            let mut t = tamano;
            for _ in 0..4 {
                t = ((t.w + 1) / 2, (t.h + 1) / 2).into();
                niveles.push(renderer.create_buffer(Fourcc::Abgr8888, t)?);
            }
            let temporal = renderer.create_buffer(Fourcc::Abgr8888, t)?;
            self.recursos = Some(Recursos {
                contexto: fuente.contexto.clone(),
                tamano,
                programa,
                niveles,
                temporal,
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
            // La captura y estas pasadas usan el mismo contexto: GLES ordena
            // los comandos sin espera CPU ni exportación de buffers.
            let mut entrada = fuente.textura.clone();
            for salida in &mut r.niveles {
                let t = entrada.size();
                r.sincronizacion = pasada(
                    renderer,
                    &r.programa,
                    &entrada,
                    salida,
                    (0.5 / t.w as f32, 0.5 / t.h as f32),
                    true,
                )?;
                entrada = salida.clone();
            }
            let salida = r.niveles.last_mut().expect("cuatro niveles reducidos");
            let t = salida.size();
            for _ in 0..2 {
                r.sincronizacion = pasada(
                    renderer,
                    &r.programa,
                    salida,
                    &mut r.temporal,
                    (SEPARACION_FILTRO / t.w as f32, 0.0),
                    false,
                )?;
                r.sincronizacion = pasada(
                    renderer,
                    &r.programa,
                    &r.temporal,
                    salida,
                    (0.0, SEPARACION_FILTRO / t.h as f32),
                    false,
                )?;
            }
            r.fuente = fuente.textura.tex_id();
            r.version = fuente.version;
            r.region = fuente.region;
            r.valido = true;
        }
        Ok(CristalFiltrado {
            textura: r.niveles.last().expect("cuatro niveles reducidos").clone(),
            interior: interior_valido(fuente.region, fuente.limites),
            region: fuente.region,
            sincronizacion: r.sincronizacion.clone(),
            actualizado: actualizar,
        })
    }
}

// En el borde real de salida el clamp del shader extiende el último texel;
// solo los límites artificiales del recorte necesitan el halo completo.
fn interior_valido(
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

fn pasada(
    renderer: &mut GlesRenderer,
    programa: &GlesTexProgram,
    entrada: &GlesTexture,
    salida: &mut GlesTexture,
    paso: (f32, f32),
    reducir: bool,
) -> anyhow::Result<SyncPoint> {
    let t = entrada.size();
    let destino = Rectangle::from_size((salida.size().w, salida.size().h).into());
    let mut fb = renderer.bind(salida)?;
    let mut frame = renderer.render(&mut fb, destino.size, Transform::Normal)?;
    frame.clear([0.0, 0.0, 0.0, 0.0].into(), &[destino])?;
    frame.render_texture_from_to(
        entrada,
        Rectangle::from_size((t.w as f64, t.h as f64).into()),
        destino,
        &[destino],
        &[],
        Transform::Normal,
        1.0,
        Some(programa),
        &[
            Uniform::new("paso", paso),
            Uniform::new("limite", (0.5 / t.w as f32, 0.5 / t.h as f32)),
            Uniform::new("reducir", if reducir { 1.0f32 } else { 0.0f32 }),
        ],
    )?;
    Ok(frame.finish()?)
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
                size: (256, 192).into(),
                refresh: 60000,
            }),
            Some(Transform::Normal),
            Some(Escala::Fractional(1.75)),
            Some((0, 0).into()),
        );
        let elementos = [SolidColorRenderElement::new(
            Id::new(),
            Rectangle::from_size((256, 192).into()),
            CommitCounter::default(),
            [0.4, 0.6, 0.8, 1.0],
            Kind::Unspecified,
        )];
        let region = Rectangle::new((8, 8).into(), (200, 180).into());
        let mut captura = FuenteRegional::nueva(&salida);
        let mut filtro = FiltroRegional::nuevo();
        let fuente = captura
            .actualizar(&mut renderer, region, &elementos)?
            .expect("interruptor experimental activo en la prueba");
        assert!(fuente.actualizado);
        let primero = filtro.filtrar(&mut renderer, &fuente)?;
        primero.sincronizacion.wait()?;
        assert_eq!(primero.textura.size(), (13, 12).into());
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
            Rectangle::from_size((256, 192).into()),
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
        let borde = Rectangle::from_size((192, 256).into());
        let fuente = captura
            .actualizar(&mut renderer, borde, &cambio)?
            .expect("interruptor experimental activo en la prueba");
        fuente.sincronizacion.wait()?;
        let rotado = filtro.filtrar(&mut renderer, &fuente)?;
        assert_eq!(rotado.interior, borde);
        assert_eq!(rotado.textura.size(), (12, 16).into());
        rotado.sincronizacion.wait()?;
        Ok(())
    }
}

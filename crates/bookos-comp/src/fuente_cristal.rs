//! Infraestructura regional experimental; todavía no participa en la presentación.
//! El llamante debe entregar solo el prefijo detrás del cristal, en orden frontal.

#[path = "filtro_cristal.rs"]
mod filtro;
#[allow(unused_imports)]
pub use filtro::{CristalFiltrado, FiltroRegional, MARGEN_FILTRO};

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
use smithay::backend::renderer::element::{RenderElement, RenderElementStates};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, ContextId, Offscreen, Renderer};
use smithay::output::Output;
use smithay::utils::{Physical, Rectangle, Transform};

/// Una instancia por salida y región consumidora; no utiliza la edad de KMS.
#[allow(dead_code)]
pub struct FuenteRegional {
    salida: Output,
    destino: Option<Destino>,
    version: u64,
}

struct Destino {
    textura: GlesTexture,
    contexto: ContextId<GlesTexture>,
    region: Rectangle<i32, Physical>,
    escala: f64,
    transformacion: Transform,
    tracker: OutputDamageTracker,
    valido: bool,
    sincronizacion: SyncPoint,
}

/// La textura solo debe consumirse en el mismo contexto, después de esta operación.
/// Los estados son de la copia: nunca sustituyen los estados del render DRM.
#[allow(dead_code)]
pub struct FuenteGpu {
    contexto: ContextId<GlesTexture>,
    version: u64,
    limites: Rectangle<i32, Physical>,
    pub textura: GlesTexture,
    pub region: Rectangle<i32, Physical>,
    pub sincronizacion: SyncPoint,
    pub estados: RenderElementStates,
    pub actualizado: bool,
}

#[allow(dead_code)]
impl FuenteRegional {
    pub fn nueva(salida: &Output) -> Self {
        Self {
            salida: salida.clone(),
            destino: None,
            version: 0,
        }
    }

    /// `region` incluye el halo del futuro filtro y usa coordenadas físicas
    /// locales a la salida, antes de su transformación de presentación.
    /// Mantener vivos los elementos/buffers hasta completar `sincronizacion`;
    /// los originales deben continuar en la escena enviada a DRM.
    pub fn actualizar<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        region: Rectangle<i32, Physical>,
        detras: &[E],
    ) -> anyhow::Result<Option<FuenteGpu>> {
        let Some(modo) = self.salida.current_mode() else {
            return Ok(None);
        };
        let transformacion = self.salida.current_transform();
        let limites = Rectangle::from_size(transformacion.transform_size(modo.size));
        let Some(region) = region.intersection(limites) else {
            return Ok(None);
        };
        let escala = self.salida.current_scale().fractional_scale();
        let contexto = renderer.context_id();
        let recrear = self.destino.as_ref().is_none_or(|d| {
            d.region != region
                || d.escala != escala
                || d.contexto != contexto
                || d.transformacion != transformacion
        });
        if recrear {
            let textura =
                renderer.create_buffer(Fourcc::Abgr8888, (region.size.w, region.size.h).into())?;
            self.destino = Some(Destino {
                textura,
                contexto,
                region,
                escala,
                transformacion,
                tracker: OutputDamageTracker::new(region.size, escala, Transform::Normal),
                valido: false,
                sincronizacion: SyncPoint::signaled(),
            });
        }
        let destino = self
            .destino
            .as_mut()
            .expect("destino creado para la región");
        // Trasladar todos los elementos conserva sus IDs y commits y permite
        // al tracker detectar también movimientos, desapariciones y orden Z.
        let elementos: Vec<_> = detras
            .iter()
            .map(|e| {
                RelocateRenderElement::from_element(
                    e,
                    (-region.loc.x, -region.loc.y),
                    Relocate::Relative,
                )
            })
            .collect();
        let edad = usize::from(destino.valido);
        // Si falla el dibujo, la siguiente llamada reconstruye todo el destino.
        destino.valido = false;
        let mut fb = renderer.bind(&mut destino.textura)?;
        let resultado = destino
            .tracker
            .render_output(renderer, &mut fb, edad, &elementos, [0.0, 0.0, 0.0, 1.0])
            .map_err(|e| anyhow::anyhow!("no se pudo componer la fuente regional: {e:?}"))?;
        let actualizado = resultado.damage.is_some();
        if actualizado {
            self.version = self.version.wrapping_add(1);
            destino.sincronizacion = resultado.sync;
        }
        let sincronizacion = destino.sincronizacion.clone();
        let estados = resultado.states;
        drop(fb);
        destino.valido = true;
        Ok(Some(FuenteGpu {
            contexto: destino.contexto.clone(),
            version: self.version,
            limites,
            textura: destino.textura.clone(),
            region,
            sincronizacion,
            estados,
            actualizado,
        }))
    }
}

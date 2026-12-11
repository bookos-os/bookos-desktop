//! Captura regional de lo que queda detrás de cada cristal. Activa de serie;
//! `BOOKOS_CRISTAL_CONTEXTUAL=0` la apaga y deja el cristal sobre el fondo.
//! El llamante debe entregar solo el prefijo detrás del cristal, en orden frontal.

#[path = "filtro_cristal.rs"]
mod filtro;
#[allow(unused_imports)]
pub use filtro::{ContextoFiltro, CristalFiltrado, FiltroRegional, MARGEN_FILTRO};
pub(crate) use filtro::interior_valido;

use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
use smithay::backend::renderer::element::{Id, RenderElement, RenderElementStates};
use smithay::backend::renderer::gles::{GlesRenderer, GlesTexture, ffi};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Bind, ContextId, Offscreen, Renderer};
use smithay::output::Output;
use smithay::utils::{Physical, Point, Rectangle, Scale, Transform};

#[derive(Clone, PartialEq, Eq)]
struct HuellaElemento {
    id: Id,
    commit: CommitCounter,
    src: [u64; 4],
    geo: Rectangle<i32, Physical>,
    transform: Transform,
    alfa: u32,
}

/// Una instancia por salida y región consumidora; no utiliza la edad de KMS.
#[allow(dead_code)]
pub struct FuenteRegional {
    salida: Output,
    destino: Option<Destino>,
    version: u64,
    huella_tmp: Vec<HuellaElemento>,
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
    huella: Vec<HuellaElemento>,
    estados: RenderElementStates,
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
            huella_tmp: Vec::new(),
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
        self.actualizar_en(renderer, region, (0, 0).into(), detras)
    }

    /// Variante que traslada los elementos de `detras` en una sola pasada desde
    /// coordenadas globales de salida (`origen`) a coordenadas locales de la
    /// región, y omite `renderer.bind` cuando la huella visible no ha cambiado.
    pub fn actualizar_en<E: RenderElement<GlesRenderer>>(
        &mut self,
        renderer: &mut GlesRenderer,
        region: Rectangle<i32, Physical>,
        origen: Point<i32, Physical>,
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
            let textura: GlesTexture =
                renderer.create_buffer(Fourcc::Abgr8888, (region.size.w, region.size.h).into())?;
            let tex_id = textura.tex_id();
            let _ = renderer.with_context(|gl| unsafe {
                gl.BindTexture(ffi::TEXTURE_2D, tex_id);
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
                gl.BindTexture(ffi::TEXTURE_2D, 0);
            });
            self.destino = Some(Destino {
                textura,
                contexto,
                region,
                escala,
                transformacion,
                tracker: OutputDamageTracker::new(region.size, escala, Transform::Normal),
                valido: false,
                sincronizacion: SyncPoint::signaled(),
                huella: Vec::new(),
                estados: RenderElementStates::default(),
            });
        }
        let destino = self
            .destino
            .as_mut()
            .expect("destino creado para la región");
        let region_global = Rectangle::new(region.loc + origen, region.size);
        let escala_s = Scale::from(escala);
        self.huella_tmp.clear();
        for e in detras {
            let geo = e.geometry(escala_s);
            if geo.intersection(region_global).is_none() {
                continue;
            }
            let src = e.src();
            self.huella_tmp.push(HuellaElemento {
                id: e.id().clone(),
                commit: e.current_commit(),
                src: [
                    src.loc.x.to_bits(),
                    src.loc.y.to_bits(),
                    src.size.w.to_bits(),
                    src.size.h.to_bits(),
                ],
                // Relativa a la salida para no re-renderizar al trasladar salida+escena.
                geo: Rectangle::new(geo.loc - origen, geo.size),
                transform: e.transform(),
                alfa: e.alpha().to_bits(),
            });
        }
        if !recrear && destino.valido && self.huella_tmp == destino.huella {
            return Ok(Some(FuenteGpu {
                contexto: destino.contexto.clone(),
                version: self.version,
                limites,
                textura: destino.textura.clone(),
                region,
                sincronizacion: SyncPoint::signaled(),
                estados: destino.estados.clone(),
                actualizado: false,
            }));
        }

        // Trasladar solo los elementos que intersectan la región conserva sus
        // IDs y commits y permite al tracker detectar movimientos y orden Z.
        let desplazamiento = (-region_global.loc.x, -region_global.loc.y);
        let elementos: Vec<_> = detras
            .iter()
            .filter(|e| e.geometry(escala_s).intersection(region_global).is_some())
            .map(|e| RelocateRenderElement::from_element(e, desplazamiento, Relocate::Relative))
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
        destino.estados = resultado.states.clone();
        std::mem::swap(&mut self.huella_tmp, &mut destino.huella);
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

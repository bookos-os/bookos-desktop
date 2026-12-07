//! Fuentes contextuales por zona, compartidas por Winit y DRM/KMS.

use std::collections::HashMap;

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::{Element, RenderElementStates};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::Output;
use smithay::utils::{Rectangle, Scale, Point, Physical};
use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};

use crate::cursor::OverlayElement;
use crate::fuente_cristal::{CristalFiltrado, FiltroRegional, FuenteRegional, MARGEN_FILTRO};

pub(super) struct PruebaContextual {
    zonas: HashMap<Id, ZonaContextual>,
    salida: Output,
}

struct ZonaContextual {
    captura: FuenteRegional,
    filtro: FiltroRegional,
    resultado: Option<CristalFiltrado>,
    version: CommitCounter,
}

impl PruebaContextual {
    pub fn nueva(salida: &Output) -> Option<Self> {
        (std::env::var_os("BOOKOS_CRISTAL_CONTEXTUAL").as_deref()
            != Some(std::ffi::OsStr::new("0")))
        .then(|| Self {
            zonas: HashMap::new(),
            salida: salida.clone(),
        })
    }

    pub fn actualizar(
        &mut self,
        renderer: &mut GlesRenderer,
        salida: &Output,
        escena: &mut [OverlayElement],
    ) -> anyhow::Result<Option<RenderElementStates>> {
        self.actualizar_en(renderer, salida, escena, (0, 0).into())
    }

    pub fn actualizar_en(
        &mut self,
        renderer: &mut GlesRenderer,
        salida: &Output,
        escena: &mut [OverlayElement],
        origen: Point<i32, Physical>,
    ) -> anyhow::Result<Option<RenderElementStates>> {
        let indices: Vec<_> = escena
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                matches!(e, OverlayElement::Cristal(d) if d.admite_contextual())
                    .then(|| (i, e.id().clone()))
            })
            .collect();
        self.zonas
            .retain(|id, _| indices.iter().any(|(_, vivo)| vivo == id));
        // Solo se duplican referencias a texturas: un fallo en una región no debe
        // dejar medio fotograma contextual y la otra mitad con el wallpaper.
        let originales: Vec<_> = indices.iter().filter_map(|(i, _)| {
            if let OverlayElement::Cristal(cristal) = &escena[*i] { Some((*i, cristal.clone())) } else { None }
        }).collect();
        let mut estados = RenderElementStates::default();
        // Cada región solo lee el sufijo ya resuelto. Ninguna captura contiene
        // su propio destino ni depende de una superficie superior.
        for (indice, id) in indices.into_iter().rev() {
            let zona = self.zonas.entry(id).or_insert_with(|| ZonaContextual {
                captura: FuenteRegional::nueva(&self.salida),
                filtro: FiltroRegional::nuevo(),
                resultado: None,
                version: CommitCounter::default(),
            });
            let fuente = match zona.actualizar(renderer, salida, escena, indice, origen) {
                Ok(fuente) => fuente,
                Err(err) => {
                    for (i, original) in originales { escena[i] = OverlayElement::Cristal(original); }
                    return Err(err);
                }
            };
            if let Some(fuente) = fuente {
                for (id, estado) in fuente.states {
                    if estado.presentation_state != smithay::backend::renderer::element::RenderElementPresentationState::Skipped {
                        estados.states.insert(id, estado);
                    }
                }
            }
        }
        Ok(Some(estados))
    }
}

impl ZonaContextual {
    pub fn actualizar(
        &mut self,
        renderer: &mut GlesRenderer,
        salida: &Output,
        escena: &mut [OverlayElement],
        indice: usize,
        origen: Point<i32, Physical>,
    ) -> anyhow::Result<Option<RenderElementStates>> {
        let detras = &escena[indice + 1..];
        let visible =
            escena[indice].geometry(Scale::from(salida.current_scale().fractional_scale()));
        // El dock también: con «esquivar» casi nunca tiene ventanas debajo y
        // capturaba y filtraba el fondo (~1 ms/fotograma medido) para un
        // resultado igual al del cristal sobre el fondo.
        let id = escena[indice].id();
        if id == &super::id_cristal(crate::shell::CanalCristal::Panel as usize)
            || id == &super::id_cristal(crate::shell::CanalCristal::Dock as usize)
        {
            let escala = Scale::from(salida.current_scale().fractional_scale());
            // El halo no debe encender una franja clara en la barra cuando
            // la ventana solo se acerca por debajo, sin entrar en ella.
            let ventana_debajo = detras.iter().any(|e| {
                matches!(
                    e,
                    OverlayElement::Surface(_)
                        | OverlayElement::Escalada(_)
                        | OverlayElement::Genio(_)
                        | OverlayElement::Textura(_)
                        | OverlayElement::Miniatura(_)
                        | OverlayElement::Redondeada(_)
                ) && e.geometry(escala).intersection(visible).is_some()
            });
            if !ventana_debajo {
                self.resultado = None;
                return Ok(None);
            }
        }
        // El shader de material conserva sus muestras bilineales en ±0,75
        // texels. Ocho píxeles extra cubren su soporte sobre el halo del filtro.
        let visible = Rectangle::new((visible.loc.x - origen.x, visible.loc.y - origen.y).into(), visible.size);
        let margen = MARGEN_FILTRO + 8;
        let region = Rectangle::new(
            (visible.loc.x - margen, visible.loc.y - margen).into(),
            (visible.size.w + 2 * margen, visible.size.h + 2 * margen).into(),
        );
        let locales: Vec<_> = detras.iter().map(|e| RelocateRenderElement::from_element(e, (-origen.x, -origen.y), Relocate::Relative)).collect();
        let Some(fuente) = self.captura.actualizar(renderer, region, &locales)? else {
            return Ok(None);
        };
        // Los elementos originales siguen vivos en `escena`. Esta espera evita
        // que el compositor libere un buffer ocluido antes de terminar su copia.
        fuente.sincronizacion.wait()?;
        let resultado = self.filtro.filtrar(renderer, &fuente)?;
        resultado.sincronizacion.wait()?;
        if resultado.actualizado {
            tracing::debug!(
                salida = salida.name(),
                ?visible,
                "fuente contextual regional actualizada"
            );
        }
        if !resultado.interior.contains_rect(visible) {
            tracing::debug!(?visible, interior = ?resultado.interior, "región contextual fuera del interior válido");
            return Ok(None);
        }
        if resultado.actualizado {
            self.version.increment();
        }
        if let OverlayElement::Cristal(superficie) = &mut escena[indice] {
            let commit = super::combinar_commits_cristal(superficie.current_commit(), self.version);
            let region_global = Rectangle::new((resultado.region.loc.x + origen.x, resultado.region.loc.y + origen.y).into(), resultado.region.size);
            superficie.usar_contextual(resultado.textura.clone(), region_global, commit);
        }
        self.resultado = Some(resultado);
        Ok(Some(fuente.estados))
    }
}

// Dar ritmo al cliente muestreado no lo declara presentado ni modifica su
// primary_scanout_output. Los estados visibles siguen siendo los del render final.
pub(super) fn enviar_muestreados(
    state: &crate::state::BookosComp,
    output: &Output,
    estados: Option<&RenderElementStates>,
    periodo: std::time::Duration,
) {
    let Some(estados) = estados else { return };
    for ventana in state.space.elements() {
        let mut muestreada = false;
        ventana.with_surfaces(|surface, _| {
            muestreada |= estados.element_was_presented(Id::from_wayland_resource(surface));
        });
        if muestreada {
            ventana.send_frame(output, state.start_time.elapsed(), Some(periodo), |_, _| {
                Some(output.clone())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desenfoque::{Cristal, Desenfoque, PerfilCristal};
    use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
    use smithay::backend::renderer::element::{Kind, solid::SolidColorRenderElement};
    use smithay::output::{Mode, PhysicalProperties, Subpixel};

    #[test]
    #[ignore = "requiere EGL y BOOKOS_CRISTAL_CONTEXTUAL=1"]
    fn regiones_solapadas_reutilizan_cache_y_propagan_cambios() -> anyhow::Result<()> {
        let dispositivo = EGLDevice::enumerate()?
            .next()
            .ok_or_else(|| anyhow::anyhow!("no hay dispositivo EGL"))?;
        // El contexto se crea y utiliza solo en este hilo.
        let display = unsafe { EGLDisplay::new(dispositivo)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let salida = Output::new(
            "prueba-multizona".into(),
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
            Some(smithay::utils::Transform::Normal),
            Some(smithay::output::Scale::Fractional(1.75)),
            None,
        );
        let cristal = Cristal::new(&mut renderer).expect("shader de cristal disponible");
        cristal
            .borrow_mut()
            .preparar(&mut renderer, &vec![255; 32 * 32 * 4], (32, 32));
        let (textura, _, _) = cristal
            .borrow()
            .textura_para(2.0)
            .expect("wallpaper preparado");
        let ids = [Id::new(), Id::new()];
        let id_fondo = Id::new();
        let escena = |commit: CommitCounter, origen_x: i32| {
            let mut elementos: Vec<_> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| {
                    OverlayElement::Cristal(Desenfoque::new(
                        id.clone(),
                        CommitCounter::default(),
                        Rectangle::new((origen_x + 20 + i as i32 * 30, 20).into(), (120, 120).into()),
                        12.0,
                        (32, 32),
                        (256, 192),
                        crate::fondo::Encuadre::calcular(
                            bookos_shell::EncajeFondo::Estirar,
                            (32, 32),
                            (256, 192),
                        ),
                        textura.clone(),
                        cristal.clone(),
                        1.0,
                        1.0,
                        PerfilCristal::Superficie { escala: 1.75 },
                    ))
                })
                .collect();
            elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
                id_fondo.clone(),
                Rectangle::new((origen_x, 0).into(), (256, 192).into()),
                commit,
                [0.8, 0.4, 0.2, 1.0],
                Kind::Unspecified,
            )));
            elementos
        };
        let mut gestor = PruebaContextual::nueva(&salida).expect("cristal contextual habilitado");
        let mut commit = CommitCounter::default();
        gestor.actualizar(&mut renderer, &salida, &mut escena(commit, 0))?;
        assert_eq!(gestor.zonas.len(), 2);
        let versiones: Vec<_> = ids.iter().map(|id| gestor.zonas[id].version).collect();
        gestor.actualizar(&mut renderer, &salida, &mut escena(commit, 0))?;
        for (id, version) in ids.iter().zip(&versiones) {
            assert_eq!(
                gestor.zonas[id].version, *version,
                "sin refiltrar la escena quieta"
            );
        }
        commit.increment();
        gestor.actualizar(&mut renderer, &salida, &mut escena(commit, 0))?;
        for (id, version) in ids.iter().zip(&versiones) {
            assert_ne!(
                gestor.zonas[id].version, *version,
                "el cambio inferior llega a ambas regiones"
            );
        }
        let versiones: Vec<_> = ids.iter().map(|id| gestor.zonas[id].version).collect();
        let origen = Point::from((448, 0));
        gestor.actualizar_en(&mut renderer, &salida, &mut escena(commit, origen.x), origen)?;
        for (id, version) in ids.iter().zip(&versiones) {
            assert_eq!(gestor.zonas[id].version, *version, "trasladar la salida conserva las fuentes locales");
            assert!(gestor.zonas[id].resultado.as_ref().expect("fuente contextual válida").region.loc.x < 256);
        }
        let mut unica = escena(commit, 0);
        unica.remove(0);
        gestor.actualizar(&mut renderer, &salida, &mut unica)?;
        assert_eq!(
            gestor.zonas.len(),
            1,
            "se libera la caché de la superficie desaparecida"
        );
        Ok(())
    }
}

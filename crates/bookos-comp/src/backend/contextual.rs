//! Fuentes contextuales por zona, compartidas por Winit y DRM/KMS.

use std::collections::HashMap;

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::element::{Element, RenderElementStates};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::Output;
use smithay::utils::{Physical, Point, Rectangle, Scale};

use crate::cursor::OverlayElement;
use crate::fuente_cristal::{
    ContextoFiltro, CristalFiltrado, FiltroRegional, FuenteRegional, MARGEN_FILTRO,
    interior_valido,
};

/// Holgura en píxeles físicos alrededor de una región contextual para absorber
/// animaciones de apertura/cierre (zoom y deslizamiento) sin reasignar texturas
/// ni recomputar el desenfoque en cada fotograma.
const HOLGURA_ANIMACION: i32 = 64;

pub(super) struct PruebaContextual {
    zonas: HashMap<Id, ZonaContextual>,
    salida: Output,
    filtro_compartido: ContextoFiltro,
}

struct ZonaContextual {
    captura: FuenteRegional,
    filtro: FiltroRegional,
    resultado: Option<CristalFiltrado>,
    version: CommitCounter,
    region_fija: Option<Rectangle<i32, Physical>>,
}

impl PruebaContextual {
    pub fn nueva(salida: &Output) -> Option<Self> {
        (std::env::var_os("BOOKOS_CRISTAL_CONTEXTUAL").as_deref()
            != Some(std::ffi::OsStr::new("0")))
        .then(|| Self {
            zonas: HashMap::new(),
            salida: salida.clone(),
            filtro_compartido: ContextoFiltro::nuevo(),
        })
    }

    pub fn limpiar(&mut self, renderer: &mut GlesRenderer) {
        for zona in self.zonas.values_mut() {
            zona.filtro.limpiar(renderer);
        }
        self.zonas.clear();
        self.filtro_compartido.limpiar(renderer);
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
                region_fija: None,
            });
            let fuente = match zona.actualizar(
                renderer,
                salida,
                escena,
                indice,
                origen,
                &mut self.filtro_compartido,
            ) {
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
        filtro_compartido: &mut ContextoFiltro,
    ) -> anyhow::Result<Option<RenderElementStates>> {
        let Some(modo) = salida.current_mode() else {
            return Ok(None);
        };
        let limites = Rectangle::from_size(salida.current_transform().transform_size(modo.size));
        let detras = &escena[indice + 1..];
        let escala = Scale::from(salida.current_scale().fractional_scale());
        let visible_global = escena[indice].geometry(escala);
        // El dock también: con «esquivar» casi nunca tiene ventanas debajo y
        // capturaba y filtraba el fondo (~1 ms/fotograma medido) para un
        // resultado igual al del cristal sobre el fondo.
        let id = escena[indice].id();
        let es_barra = id == &super::id_cristal(crate::shell::CanalCristal::Panel as usize)
            || id == &super::id_cristal(crate::shell::CanalCristal::Dock as usize);
        if es_barra {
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
                ) && e.geometry(escala).intersection(visible_global).is_some()
            });
            if !ventana_debajo {
                self.resultado = None;
                self.region_fija = None;
                return Ok(None);
            }
        }
        let visible_sin_recorte = Rectangle::new(
            (visible_global.loc.x - origen.x, visible_global.loc.y - origen.y).into(),
            visible_global.size,
        );
        let Some(visible) = visible_sin_recorte.intersection(limites) else {
            self.resultado = None;
            return Ok(None);
        };
        if visible.size.w <= 0 || visible.size.h <= 0 {
            self.resultado = None;
            return Ok(None);
        }
        // El shader de material conserva sus muestras bilineales en ±0,75
        // texels. Ocho píxeles extra cubren su soporte sobre el halo del filtro.
        let margen = MARGEN_FILTRO + 8;
        let necesaria = Rectangle::new(
            (visible.loc.x - margen, visible.loc.y - margen).into(),
            (visible.size.w + 2 * margen, visible.size.h + 2 * margen).into(),
        );
        let Some(necesaria_clip) = necesaria.intersection(limites) else {
            self.resultado = None;
            return Ok(None);
        };
        if !es_barra {
            let necesaria_global = Rectangle::new(necesaria_clip.loc + origen, necesaria_clip.size);
            let solo_wallpaper = detras.split_last().is_some_and(|(ultimo, resto)| {
                let geo = ultimo.geometry(escala);
                matches!(ultimo, OverlayElement::Memory(_))
                    && geo.loc == origen
                    && geo.size == limites.size
                    && (ultimo.alpha() - 1.0).abs() < 1e-3
                    && resto
                        .iter()
                        .all(|e| e.geometry(escala).intersection(necesaria_global).is_none())
            });
            if solo_wallpaper {
                self.resultado = None;
                self.region_fija = None;
                return Ok(None);
            }
        }
        let necesaria_area = i64::from(necesaria_clip.size.w) * i64::from(necesaria_clip.size.h);
        let region = match self.region_fija {
            Some(r)
                if limites.contains_rect(r)
                    && interior_valido(r, limites).contains_rect(visible)
                    && i64::from(r.size.w) * i64::from(r.size.h) <= necesaria_area * 3 =>
            {
                r
            }
            _ => {
                let padded = Rectangle::new(
                    (
                        necesaria.loc.x - HOLGURA_ANIMACION,
                        necesaria.loc.y - HOLGURA_ANIMACION,
                    )
                        .into(),
                    (
                        necesaria.size.w + 2 * HOLGURA_ANIMACION,
                        necesaria.size.h + 2 * HOLGURA_ANIMACION,
                    )
                        .into(),
                );
                let Some(r) = padded.intersection(limites) else {
                    return Ok(None);
                };
                self.region_fija = Some(r);
                r
            }
        };
        if !interior_valido(region, limites).contains_rect(visible) {
            tracing::debug!(?visible, ?region, "región contextual fuera del interior válido");
            self.resultado = None;
            return Ok(None);
        }
        let Some(fuente) = self
            .captura
            .actualizar_en(renderer, region, origen, detras)?
        else {
            return Ok(None);
        };
        let resultado = self
            .filtro
            .filtrar_con(renderer, &fuente, filtro_compartido)?;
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
            let region_global = Rectangle::new(
                (resultado.region.loc.x + origen.x, resultado.region.loc.y + origen.y).into(),
                resultado.region.size,
            );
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
    let Some(estados) = estados.filter(|estados| !estados.states.is_empty()) else {
        return;
    };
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

    /// Mide el material entero sobre contenido de mucho contraste: cuánto se
    /// aparta el resultado de moverse con lo de detrás (el parpadeo al hacer
    /// scroll bajo el dock) y cuánto ensancha un borde (la fuerza del
    /// desenfoque). Sirve para comparar cambios del filtro con números.
    // 0.2.4
    #[test]
    #[ignore = "requiere EGL; con BOOKOS_CRISTAL_MUESTRAS=<carpeta> vuelca PPM"]
    fn medir_parpadeo_y_anchura_del_cristal() -> anyhow::Result<()> {
        use smithay::backend::allocator::Fourcc;
        use smithay::backend::renderer::element::RenderElement;
        use smithay::backend::renderer::gles::GlesTexture;
        use smithay::backend::renderer::{Bind, ExportMem, Frame, Offscreen, Renderer};
        use smithay::utils::Transform;

        let dispositivo = EGLDevice::enumerate()?
            .next()
            .ok_or_else(|| anyhow::anyhow!("no hay dispositivo EGL"))?;
        // El contexto se crea y utiliza solo en este hilo.
        let display = unsafe { EGLDisplay::new(dispositivo)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let (ancho, alto) = (512, 384);
        let salida = Output::new(
            "prueba-medida".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BookOS".into(),
                model: "Prueba GLES".into(),
            },
        );
        salida.change_current_state(
            Some(Mode {
                size: (ancho, alto).into(),
                refresh: 60000,
            }),
            Some(smithay::utils::Transform::Normal),
            Some(smithay::output::Scale::Fractional(1.0)),
            None,
        );
        let cristal = Cristal::new(&mut renderer).expect("shader de cristal disponible");
        cristal
            .borrow_mut()
            .preparar(&mut renderer, &vec![0; 32 * 32 * 4], (32, 32));
        let (textura, _, _) = cristal
            .borrow()
            .textura_para(2.0)
            .expect("wallpaper preparado");
        let vidrio = Rectangle::new((96, 96).into(), (320, 160).into());
        let id_vidrio = Id::new();
        let mut destino: GlesTexture =
            renderer.create_buffer(Fourcc::Abgr8888, (ancho, alto).into())?;

        let mut pintar =
            |renderer: &mut GlesRenderer, detras: Vec<OverlayElement>| -> anyhow::Result<Vec<u8>> {
                let mut escena = vec![OverlayElement::Cristal(Desenfoque::new(
                    id_vidrio.clone(),
                    CommitCounter::default(),
                    vidrio,
                    0.0,
                    (32, 32),
                    (ancho, alto),
                    crate::fondo::Encuadre::calcular(
                        bookos_shell::EncajeFondo::Estirar,
                        (32, 32),
                        (ancho, alto),
                    ),
                    textura.clone(),
                    cristal.clone(),
                    1.0,
                    1.0,
                    PerfilCristal::Superficie { escala: 0.0 },
                ))];
                escena.extend(detras);
                let mut gestor =
                    PruebaContextual::nueva(&salida).expect("cristal contextual habilitado");
                gestor.actualizar(renderer, &salida, &mut escena)?;
                let OverlayElement::Cristal(superficie) = &escena[0] else {
                    anyhow::bail!("el cristal va primero en la escena");
                };
                {
                    let mut fb = renderer.bind(&mut destino)?;
                    let mut frame =
                        renderer.render(&mut fb, (ancho, alto).into(), Transform::Normal)?;
                    frame.clear(
                        [0.0, 0.0, 0.0, 1.0].into(),
                        &[Rectangle::from_size((ancho, alto).into())],
                    )?;
                    superficie.draw(
                        &mut frame,
                        Rectangle::from_size((320.0, 160.0).into()),
                        vidrio,
                        // El daño va relativo a `dst`, no a la salida.
                        &[Rectangle::from_size(vidrio.size)],
                        &[],
                    )?;
                    frame.finish()?.wait()?;
                }
                let copia = renderer.copy_texture(
                    &destino,
                    Rectangle::new(
                        (vidrio.loc.x, vidrio.loc.y).into(),
                        (vidrio.size.w, vidrio.size.h).into(),
                    ),
                    Fourcc::Abgr8888,
                )?;
                Ok(renderer
                    .map_texture(&copia)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2]])
                    .collect())
            };
        let solido = |x: i32, y: i32, w: i32, h: i32, color: [f32; 4]| {
            OverlayElement::Color(SolidColorRenderElement::new(
                Id::new(),
                Rectangle::new((x, y).into(), (w, h).into()),
                CommitCounter::default(),
                color,
                Kind::Unspecified,
            ))
        };
        // Barras de 3 px cada 9, como renglones de texto en vertical: es lo
        // que más delata un filtro que no acompaña al contenido al moverse.
        let barras = |s: i32| {
            let mut v = vec![
                solido(60 + s, 150, 120, 60, [0.95, 0.55, 0.15, 1.0]),
                solido(300 + s, 200, 90, 90, [0.20, 0.45, 0.95, 1.0]),
            ];
            v.extend((0..72).map(|k| solido(-72 + s + k * 9, 40, 3, 300, [1.0, 1.0, 1.0, 1.0])));
            v.push(solido(0, 0, ancho, alto, [0.08, 0.08, 0.10, 1.0]));
            v
        };
        let luma = |rgb: &[u8]| -> Vec<f32> {
            rgb.as_chunks::<3>()
                .0
                .iter()
                .map(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32)
                .collect()
        };
        let carpeta = std::env::var_os("BOOKOS_CRISTAL_MUESTRAS").map(std::path::PathBuf::from);
        let volcar = |nombre: &str, rgb: &[u8]| -> anyhow::Result<()> {
            if let Some(carpeta) = &carpeta {
                let mut ppm =
                    format!("P6\n{} {}\n255\n", vidrio.size.w, vidrio.size.h).into_bytes();
                ppm.extend_from_slice(rgb);
                std::fs::write(carpeta.join(nombre), ppm)?;
            }
            Ok(())
        };

        let (w, h) = (vidrio.size.w as usize, vidrio.size.h as usize);
        let mut anterior = luma(&pintar(&mut renderer, barras(0))?);
        let mut errores = Vec::new();
        let mut picos = Vec::new();
        for s in 1..=24 {
            let rgb = pintar(&mut renderer, barras(s))?;
            if s == 4 {
                volcar("barras.ppm", &rgb)?;
            }
            let actual = luma(&rgb);
            // Un desenfoque que acompaña al contenido cumple
            // actual(x) = anterior(x - 1): lo que sobra es parpadeo.
            let diferencias: Vec<f32> = (0..h)
                .flat_map(|y| (1..w).map(move |x| (y, x)))
                .map(|(y, x)| (actual[y * w + x] - anterior[y * w + x - 1]).abs())
                .collect();
            errores.push(diferencias.iter().sum::<f32>() / diferencias.len() as f32);
            picos.extend(diferencias);
            anterior = actual;
        }
        let media = errores.iter().sum::<f32>() / errores.len() as f32;
        // El grano del material va fijo a la pantalla y no se mueve con el
        // contenido: por sí solo aporta ~0,33 niveles a la media.
        picos.sort_by(f32::total_cmp);
        let p999 = picos[picos.len() * 999 / 1000];

        let borde = vec![
            solido(0, 0, 256, alto, [1.0, 1.0, 1.0, 1.0]),
            solido(0, 0, ancho, alto, [0.0, 0.0, 0.0, 1.0]),
        ];
        let rgb = pintar(&mut renderer, borde)?;
        volcar("borde.ppm", &rgb)?;
        let fila = &luma(&rgb)[(h / 2) * w..(h / 2 + 1) * w];
        let (min, max) = fila
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        anyhow::ensure!(max - min > 20.0, "el cristal no tomó la escena de detrás");
        let cruce = |umbral: f32| fila.iter().position(|v| *v < min + (max - min) * umbral);
        let anchura = cruce(0.1).zip(cruce(0.9)).map(|(a, b)| a as i32 - b as i32);
        eprintln!(
            "parpadeo medio {media:.2} niveles, p99,9 {p999:.2}; borde 90→10 %: {anchura:?} px (rango {min:.0}–{max:.0})"
        );
        Ok(())
    }

    #[test]
    #[ignore = "requiere EGL y BOOKOS_CRISTAL_CONTEXTUAL=1"]
    fn animacion_de_entrada_reutiliza_captura_y_filtro_sin_recalcular() -> anyhow::Result<()> {
        let dispositivo = EGLDevice::enumerate()?
            .next()
            .ok_or_else(|| anyhow::anyhow!("no hay dispositivo EGL"))?;
        let display = unsafe { EGLDisplay::new(dispositivo)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let (ancho, alto) = (1280, 800);
        let salida = Output::new(
            "prueba-animacion".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "BookOS".into(),
                model: "Prueba GLES".into(),
            },
        );
        salida.change_current_state(
            Some(Mode {
                size: (ancho, alto).into(),
                refresh: 120_000,
            }),
            Some(smithay::utils::Transform::Normal),
            Some(smithay::output::Scale::Fractional(1.0)),
            None,
        );
        let cristal = Cristal::new(&mut renderer).expect("shader de cristal disponible");
        cristal
            .borrow_mut()
            .preparar(&mut renderer, &vec![64; 32 * 32 * 4], (32, 32));
        let (textura, _, _) = cristal
            .borrow()
            .textura_para(2.0)
            .expect("wallpaper preparado");
        let id_widget = Id::new();
        let id_fondo = Id::new();
        let commit_fondo = CommitCounter::default();
        let mut gestor = PruebaContextual::nueva(&salida).expect("cristal contextual habilitado");

        // Simula 30 fotogramas de apertura de una tarjeta con zoom (0,97→1,0)
        // y deslizamiento vertical (-28→0 px) sobre una ventana fija.
        let mut version_inicial = None;
        for f in 0..30 {
            let t = f as f32 / 29.0;
            let zoom = 0.97 + 0.03 * t;
            let dy = (-28.0 * (1.0 - t)).round() as i32;
            let w = (352.0 * zoom).round() as i32;
            let h = (410.0 * zoom).round() as i32;
            let rect = Rectangle::new((720 + (352 - w) / 2, 120 + dy).into(), (w, h).into());
            let mut escena = vec![
                OverlayElement::Cristal(Desenfoque::new(
                    id_widget.clone(),
                    CommitCounter::default(),
                    rect,
                    18.0,
                    (32, 32),
                    (ancho, alto),
                    crate::fondo::Encuadre::calcular(
                        bookos_shell::EncajeFondo::Estirar,
                        (32, 32),
                        (ancho, alto),
                    ),
                    textura.clone(),
                    cristal.clone(),
                    1.0,
                    1.0,
                    PerfilCristal::Superficie { escala: 1.0 },
                )),
                OverlayElement::Color(SolidColorRenderElement::new(
                    id_fondo.clone(),
                    Rectangle::new((0, 0).into(), (ancho, alto).into()),
                    commit_fondo,
                    [0.2, 0.35, 0.55, 1.0],
                    Kind::Unspecified,
                )),
            ];
            gestor.actualizar(&mut renderer, &salida, &mut escena)?;
            let version = gestor.zonas[&id_widget].version;
            if let Some(v0) = version_inicial {
                assert_eq!(
                    version, v0,
                    "fotograma {f}: no debe recalcular ni capturar de nuevo al animar"
                );
            } else {
                assert_ne!(version, CommitCounter::default());
                version_inicial = Some(version);
            }
        }
        Ok(())
    }
}

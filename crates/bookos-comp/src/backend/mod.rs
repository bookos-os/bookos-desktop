//! Backends de salida y entrada.
//!
//! - `winit`: anidado dentro de otra sesión, para desarrollo.
//! - `udev`:  DRM/KMS atómico + libinput + libseat. El de producción.
//!
//! Aquí vive lo que comparten: cómo se arma la escena y cada cuánto despierta
//! el panel. Que la escena se construya en un solo sitio importa — es lo que
//! garantiza que lo que ves anidado es exactamente lo que verás en la sesión
//! real.

#[cfg(feature = "udev")]
pub mod udev;
#[cfg(feature = "winit")]
pub mod winit;
mod contextual;

use smithay::backend::renderer::element::AsRenderElements;
use smithay::backend::renderer::element::memory::MemoryRenderBufferRenderElement;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
use smithay::backend::renderer::element::utils::{
    ConstrainAlign, ConstrainScaleBehavior, RescaleRenderElement,
};
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::desktop::layer_map_for_output;
use smithay::desktop::space::{ConstrainBehavior, ConstrainReference, constrain_space_element};
use smithay::output::Output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale, Size};
use smithay::wayland::shell::wlr_layer::Layer;

use crate::cursor::OverlayElement;
use crate::state::BookosComp;

/// Devuelve si el perfilado detallado (`BOOKOS_PERFIL`) está activo, leyendo la
/// variable de entorno una única vez.
pub fn perfil_activo() -> bool {
    static ACTIVO: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ACTIVO.get_or_init(|| std::env::var_os("BOOKOS_PERFIL").is_some())
}

/// Arma la lista de elementos de un frame, de arriba abajo: cursor, shell y
/// ventanas.
/// Ya no es genérica sobre el renderer: los dos backends componen con GLES y
/// el cristal necesita copiar el framebuffer, que es GL crudo. La genericidad
/// solo servía para un segundo renderer que no existe.
/// Avanza todo lo que se mueve solo: las animaciones del shell, el
/// deslizamiento entre escritorios y las ventanas que van o vuelven del dock.
///
/// Vive aparte de [`escena`] porque **`escena` se llama una vez por salida**, y
/// esto no es idempotente: `escritorios::animar` mueve ventanas dentro del
/// `Space` y varias de las `animar_*` del shell rasterizan un buffer con
/// tiny-skia. Con dos monitores eso avanzaba y repintaba dos veces por
/// fotograma, y además la segunda salida leía posiciones ya adelantadas: las
/// dos pantallas deslizaban desfasadas entre sí. Se llama una sola vez por
/// vuelta, antes de componer ninguna salida.
// 0.1.0
// modified 0.1.1 -- anima el teclado en pantalla y suelta la captura del genio al acabar (~20 MB de GPU)
pub fn avanzar_animaciones(state: &mut BookosComp) {
    avanzar_animaciones_en(state, std::time::Instant::now());
}

/// Versión parametrizada por instante objetivo (`ahora`, próximo vblank en KMS)
/// de [`avanzar_animaciones`].
pub fn avanzar_animaciones_en(state: &mut BookosComp, ahora: std::time::Instant) {
    // Con el fondo tapado se para aquí y no solo en el temporizador: otra cosa
    // que se mueva —un vídeo a pantalla completa pide redibujo a 60 Hz— pasaría
    // por esta función, y el fondo avanzaría con ella.
    let fondo_visible = fondo_visible(state);
    if fondo_visible
        && state
            .fondo
            .as_mut()
            .is_some_and(crate::fondo::Fondo::avanzar)
    {
        state.fondo_cristal_pendiente = true;
        state.needs_redraw = true;
    }
    // La reanudación. Lo que destapa el fondo —salir de pantalla completa,
    // encender la pantalla— siempre pide un redibujo, y el redibujo pasa por
    // aquí: no hace falta un temporizador vigilando mientras está en pausa.
    if fondo_visible && state.tick_fondo.is_none() {
        programar_fondo_animado(state);
    }
    if state.tick_fondo_horario.is_none()
        && state
            .fondo
            .as_ref()
            .is_some_and(crate::fondo::Fondo::tiene_horario)
    {
        programar_fondo_horario(state);
    }
    if !state.brillo_poll_activo && tarjeta_brillo_abierta(state) {
        state.brillo_poll_activo = true;
        let result = state.loop_handle.insert_source(
            Timer::from_duration(std::time::Duration::from_millis(500)),
            |_, _, state| {
                if !tarjeta_brillo_abierta(state) {
                    state.brillo_poll_activo = false;
                    return TimeoutAction::Drop;
                }
                if state.shell.as_mut().is_some_and(|s| s.refresh_emergente()) {
                    state.needs_redraw = true;
                }
                TimeoutAction::ToDuration(std::time::Duration::from_millis(2000))
            },
        );
        if result.is_err() {
            state.brillo_poll_activo = false;
        }
    }
    let app_en_foco = state
        .seat
        .get_keyboard()
        .and_then(|k| k.current_focus())
        .and_then(|surface| state.window_for_surface(&surface))
        .and_then(|window| crate::handlers::app_id(&window));
    // Retirar el aviso caducado antes de componer: su superficie vive en el
    // compositor y nadie más la suelta. Sin esto el OSD se quedaba en pantalla
    // para siempre —el alfa llegaba a cero, pero el buffer seguía puesto y
    // volvía a verse en cuanto algo cambiaba la escena.
    let mut reprogramar_panel = false;
    if let Some(shell) = state.shell.as_mut() {
        let visible = shell.actividad_app_id().is_some_and(|actividad| {
            shell.actividad_clase() != Some(bookos_shell::actividad::Clase::Player)
                || !app_en_foco
                    .as_deref()
                    .is_some_and(|foco| ventana_de_actividad(actividad, foco))
        });
        if shell.actividad_visible(visible) {
            state.needs_redraw = true;
        }
        if shell.osd_vivo().1 {
            state.needs_redraw = true;
        }
        if shell.teclado_tick() {
            state.needs_redraw = true;
        }
        // Y lo mismo con el aviso de una notificación: su superficie vive aquí
        // y nadie más la suelta cuando se le acaba el tiempo.
        if shell.toasts_vivos().1 {
            state.needs_redraw = true;
        }
        shell.animar_toast();
        reprogramar_panel |= shell.animar_emergente_en(ahora);
        shell.animar_panel();
        shell.animar_conmutador();
        shell.animar_osd();
        reprogramar_panel |= shell.animar_actividad();
        if shell.animar_bloqueo_en(ahora) {
            state.needs_redraw = true;
        }
        if shell.hay_grabacion_pill() && shell.repintar_grabacion_pill() {
            state.needs_redraw = true;
        }
    }
    if reprogramar_panel {
        schedule_panel_tick(state);
    }
    // añadido en la 0.2.4 -- muelle del cursor agitado y miniatura de captura.
    if state.agitar_cursor.activo() {
        state.agitar_cursor.avanzar(ahora);
    }
    if let Some(espera) = state.agitar_cursor.tomar_despertar_pendiente(ahora) {
        let _ = state.loop_handle.insert_source(
            Timer::from_duration(espera),
            |_, _, state| {
                state.needs_redraw = true;
                TimeoutAction::Drop
            },
        );
    }
    if let Some(mini) = state.miniatura_captura.as_mut()
        && mini.avanzar(ahora)
    {
        state.miniatura_captura = None;
        state.needs_redraw = true;
    }
    crate::luz_nocturna::avanzar(state);
    crate::accesibilidad::actualizar(state);
    // añadido en la 0.2.0 -- la salida resuelve su acción al reposar, sin temporizador de duración fija.
    if state.exposicion_gesto.is_none() {
        if let Some(muelle) = state.conmutador_entrada.as_mut() {
            muelle.avanzar(ahora);
        }
        if state
            .conmutador_entrada
            .as_ref()
            .is_some_and(|m| m.quieto())
            && let Some(accion) = state.conmutador_salida.take()
        {
            state.conmutador_pegado = false;
            state.conmutador_entrada = None;
            state.exposicion_salida_escritorio = None;
            state.exposicion_escritorio_sujeto = false;
            state.arrastre_exposicion = None;
            state.exposicion_desplazamiento_x.fijar(0.0);
            crate::keybinds::ejecutar(state, accion);
            state.needs_redraw = true;
        }
    }
    crate::multitarea_tactil::avanzar(state, ahora);
    state.exposicion_desplazamiento_x.avanzar(ahora);
    if !state.exposicion_escritorio_sujeto
        && let Some(muelle) = state.exposicion_salida_escritorio.as_mut()
    {
        muelle.avanzar(ahora);
    }
    if !state.exposicion_escritorio_sujeto
        && state
            .exposicion_salida_escritorio
            .as_ref()
            .is_some_and(|m| m.quieto())
        && let Some(muelle) = state.exposicion_salida_escritorio.take()
    {
        if muelle.destino() >= 0.5 {
            state.conmutador_pegado = false;
            state.conmutador_salida = None;
            state.conmutador_entrada = None;
            state.exposicion_gesto = None;
            state.arrastre_exposicion = None;
            state.exposicion_desplazamiento_x.fijar(0.0);
            state.conmutador_destinos.clear();
            state.conmutador_modo = None;
            if let Some(shell) = state.shell.as_mut() {
                shell.cancelar_conmutador();
            }
            crate::escritorios::despejar_inmediato(state);
        }
        state.needs_redraw = true;
    }
    // El deslizamiento entre escritorios mueve ventanas de verdad dentro del
    // `Space`, así que tiene que correr **antes** de recoger los elementos de
    // la escena: hacerlo después dejaría cada frame un paso por detrás.
    crate::escritorios::animar_en(state, ahora);
    crate::ventanas::avanzar_movimientos(state, ahora);
    // Y las que se están yendo al dock: cuando llegan, salen del `Space`.
    let minimizando = crate::ventanas::animar_minimizados(state);
    // El commit del shader tiene que cambiar tanto de ida como de vuelta. Antes
    // solo se incrementaba por `minimizando`; una restaurada ya no estaba en
    // esa lista y el damage tracker congelaba su primer fotograma junto al
    // icono, para saltar después directamente a la ventana abierta.
    let restaurando = state
        .space
        .elements()
        .any(|window| crate::ventanas::encogido(window).is_some());
    // La captura congelada del genio solo hace falta mientras la ventana está
    // recorriendo el embudo. Al terminar la apertura o la restauración,
    // `encogido` pasa a `None` y había que soltar esos ~20 MB de textura GPU
    // (además de evitar que un minimizado posterior reutilizara la foto vieja).
    if !state.capturas.is_empty() {
        use smithay::utils::IsAlive;
        state
            .capturas
            .retain(|(w, _)| w.alive() && crate::ventanas::encogido(w).is_some());
    }
    if minimizando || restaurando {
        state.genio_commit.increment();
    }
    if state.fundido.as_ref().is_some_and(|f| f.terminado()) {
        state.fundido = None;
        state.needs_redraw = true;
    }
    if state
        .pantalla_carga
        .as_ref()
        .is_some_and(|p| p.terminado_en(ahora))
    {
        state.pantalla_carga = None;
        state.needs_redraw = true;
    }
    if let Some(motivo) = state
        .pantalla_salida
        .as_mut()
        .and_then(|s| s.tomar_accion_en(ahora))
    {
        crate::arranque::ejecutar_salida(state, motivo);
    }
    // modificado en la 0.2.0 -- terminar un escritorio o una minimización cambia el dock en esta misma vuelta.
    if let Some(shell) = state.shell.as_mut() {
        shell.animar_dock();
    }
    crate::raya::avanzar(state, ahora);
    // Con la escena ya resuelta: agrupar, separar y cambiar de foco acaban aquí.
    let companera = crate::multitarea::companera(state).and_then(|w| crate::handlers::app_id(&w));
    if let Some(shell) = state.shell.as_mut() {
        shell.dock_companera(companera.as_deref());
    }
    crate::shell::recoger_medidas(&mut state.metricas);
}

// 0.1.0
// modified 0.1.1 -- con el salvapantallas puesto solo se dibuja él
// modificado en la 0.2.0 -- la lupa del cuentagotas, delante de todo
/// Dónde queda la ventana dentro de `destino` con `Fit` centrado: lo mismo que
/// hace `constrain_space_element`, para recortar justo su contorno.
// añadido en la 0.2.3
fn encajada(
    window: &smithay::desktop::Window,
    destino: Rectangle<i32, Logical>,
) -> Rectangle<i32, Logical> {
    let geo = window.geometry().size;
    let f = (destino.size.w as f64 / geo.w.max(1) as f64)
        .min(destino.size.h as f64 / geo.h.max(1) as f64);
    let (w, h) = (
        (geo.w as f64 * f).round() as i32,
        (geo.h as f64 * f).round() as i32,
    );
    Rectangle::new(
        (
            destino.loc.x + (destino.size.w - w) / 2,
            destino.loc.y + (destino.size.h - h) / 2,
        )
            .into(),
        (w, h).into(),
    )
}

/// Añade una ventana escalada a `destino`, recortando sus esquinas a `radio`
/// físicos cuando el shader está disponible y `radio > 0.5`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emitir_miniatura(
    elementos: &mut Vec<OverlayElement>,
    renderer: &mut GlesRenderer,
    esquinas: Option<&crate::esquinas::Esquinas>,
    window: &smithay::desktop::Window,
    destino: Rectangle<i32, Logical>,
    recorte_logico: Rectangle<i32, Logical>,
    alfa: f32,
    scale: f64,
    radio: f32,
) {
    let ajustadas = constrain_space_element::<GlesRenderer, _, crate::esquinas::Ajustada>(
        renderer,
        window,
        destino.loc,
        alfa,
        Scale::from(scale),
        destino,
        ConstrainBehavior {
            reference: ConstrainReference::Geometry,
            behavior: ConstrainScaleBehavior::Fit,
            align: ConstrainAlign::CENTER,
        },
    );
    match esquinas.filter(|_| radio > 0.5) {
        Some(esquinas) => {
            let recorte = recorte_logico.to_f64().to_physical_precise_round(scale);
            elementos.extend(ajustadas.into_iter().map(|e| {
                OverlayElement::Redondeada(crate::esquinas::Redondeada::new(
                    e, esquinas, recorte, radio, scale,
                ))
            }));
        }
        None => elementos.extend(ajustadas.into_iter().map(OverlayElement::Miniatura)),
    }
}

/// Dibuja la zona translúcida de split-screen (izquierda/derecha) mientras se
/// arrastra una tarjeta hacia un borde en la exposición.
pub(crate) fn emitir_previa_split(
    elementos: &mut Vec<OverlayElement>,
    area: Rectangle<i32, Logical>,
    zona: crate::ventanas::Zona,
    scale: f64,
) {
    emitir_previa_zona(elementos, zona.rect(area), scale);
}

pub(crate) fn emitir_previa_zona(
    elementos: &mut Vec<OverlayElement>,
    rect: Rectangle<i32, Logical>,
    scale: f64,
) {
    static IDS_SPLIT: std::sync::OnceLock<[Id; 5]> = std::sync::OnceLock::new();
    let ids = IDS_SPLIT.get_or_init(|| std::array::from_fn(|_| Id::new()));
    let acento = bookos_shell::tema::acento();
    let color = |a: f32| [acento.r * a, acento.g * a, acento.b * a, a];
    let fisico = |r: Rectangle<i32, Logical>| {
        Rectangle::new(
            r.loc.to_f64().to_physical_precise_round(scale),
            r.size.to_f64().to_physical_precise_round(scale),
        )
    };
    let marco = 3;
    let (x, y, w, h) = (rect.loc.x, rect.loc.y, rect.size.w, rect.size.h);
    let lados = [
        Rectangle::new((x, y).into(), (w, marco).into()),
        Rectangle::new((x, y + h - marco).into(), (w, marco).into()),
        Rectangle::new((x, y).into(), (marco, h).into()),
        Rectangle::new((x + w - marco, y).into(), (marco, h).into()),
    ];
    for ((r, c), id) in std::iter::once((rect, color(0.24)))
        .chain(lados.into_iter().map(|l| (l, color(0.92))))
        .zip(ids)
    {
        elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
            id.clone(),
            fisico(r),
            0,
            c,
            Kind::Unspecified,
        )));
    }
}

pub fn escena(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    output: &Output,
) -> Vec<OverlayElement> {
    if !state.space.outputs().any(|o| o == output) {
        let origen = state
            .space
            .outputs()
            .find(|o| o.current_location() == output.current_location())
            .cloned();
        if let Some(origen) = origen {
            let elementos = escena(state, renderer, &origen);
            return elemento_proyeccion(renderer, &elementos, &origen, output)
                .into_iter()
                .collect();
        }
    }
    if state.salvapantallas.activo() {
        return state.salvapantallas.elementos(renderer, output);
    }
    // Si se acaba de pasar de claro a oscuro, las superficies de panel, dock y
    // escritorio conservan todavía el dibujo del tema viejo: basta reponer un
    // instante los atómicos para fotografiarlas tal como están (sin repintar el
    // shell cuatro veces) y pintar después una sola vez el tema nuevo.
    // modified 0.2.3 -- foto directa sobre los buffers previos, sin ping-pong de 4 repintados
    let es_principal_escena = output.current_location() == (0, 0).into();
    if es_principal_escena
        && let Some((tema, acento)) = state.shell.as_mut().and_then(|s| s.tema_anterior.take())
    {
        let nuevo = (
            bookos_shell::tema::actual(),
            bookos_shell::tema::acento_actual(),
        );
        state.fundido = None;
        bookos_shell::tema::aplicar(tema);
        bookos_shell::tema::aplicar_acento(acento);
        if let Some(shell) = state.shell.as_mut() {
            shell.foto_sin_emergente = true;
        }
        let viejos = componer(state, renderer, output);
        if let Some(shell) = state.shell.as_mut() {
            shell.foto_sin_emergente = false;
        }
        state.fundido = crate::fundido::Fundido::fotografiar(renderer, &viejos, output);
        bookos_shell::tema::aplicar(nuevo.0);
        bookos_shell::tema::aplicar_acento(nuevo.1);
        if let Some(shell) = state.shell.as_mut() {
            shell.pintar_apariencia_diferida();
            shell.animar_dock();
        }
    }
    if state.fundido.as_ref().is_some_and(|f| f.terminado()) {
        state.fundido = None;
    }
    let con_fundido =
        es_principal_escena && state.fundido.is_some() && state.contexto_gl.is_some();
    if con_fundido && let Some(shell) = state.shell.as_mut() {
        shell.foto_sin_emergente = true;
    }
    let mut elementos = componer(state, renderer, output);
    if con_fundido && let Some(shell) = state.shell.as_mut() {
        shell.foto_sin_emergente = false;
    }
    // Delante de todo, cursor incluido. Solo en la principal, de donde sale la
    // muestra: ver `servir_captura_propia`.
    if output.current_location() == (0, 0).into()
        && let Some(lupa) =
            crate::cuentagotas::elemento(state, renderer, output.current_scale().fractional_scale())
    {
        elementos.insert(0, OverlayElement::Memory(lupa));
    }
    if let Some(carga) = state.pantalla_carga.as_mut() {
        let tamano_fisico = output
            .current_mode()
            .map(|m| output.current_transform().transform_size(m.size))
            .unwrap_or_else(|| (1, 1).into());
        let splash = carga.elementos(
            renderer,
            output.current_location(),
            (tamano_fisico.w, tamano_fisico.h),
            output.current_scale().fractional_scale(),
            std::time::Instant::now(),
        );
        if !splash.is_empty() {
            elementos.splice(0..0, splash);
        } else if carga.terminado() {
            state.pantalla_carga = None;
        }
    }
    if let Some(salida) = state.pantalla_salida.as_ref() {
        let tamano_fisico = output
            .current_mode()
            .map(|m| output.current_transform().transform_size(m.size))
            .unwrap_or_else(|| (1, 1).into());
        let fundido_salida = salida.elementos(
            renderer,
            output.current_location(),
            (tamano_fisico.w, tamano_fisico.h),
            output.current_scale().fractional_scale(),
            std::time::Instant::now(),
        );
        if !fundido_salida.is_empty() {
            elementos.splice(0..0, fundido_salida);
        }
    }
    elementos
}

pub(crate) fn textura_de_escena<
    E: smithay::backend::renderer::element::RenderElement<GlesRenderer>,
>(
    renderer: &mut GlesRenderer,
    elementos: &[E],
    tamano: Size<i32, Physical>,
    origen: Point<i32, Physical>,
    escala: f64,
) -> Result<
    smithay::backend::renderer::gles::GlesTexture,
    smithay::backend::renderer::gles::GlesError,
> {
    use smithay::backend::allocator::Fourcc;
    use smithay::backend::renderer::{Bind, Color32F, Frame, Offscreen, Renderer};
    use smithay::utils::Transform;

    let mut textura = renderer.create_buffer(Fourcc::Abgr8888, (tamano.w, tamano.h).into())?;
    {
        let mut fb = renderer.bind(&mut textura)?;
        let mut frame = renderer.render(&mut fb, tamano, Transform::Normal)?;
        frame.clear(Color32F::BLACK, &[Rectangle::from_size(tamano)])?;
        // El renderer recorta al framebuffer las ventanas que cruzan el borde.
        for elemento in elementos.iter().rev() {
            let mut dst = elemento.geometry(Scale::from(escala));
            dst.loc -= origen;
            let dano = [Rectangle::from_size(dst.size)];
            if let Err(err) = elemento.draw(&mut frame, elemento.src(), dst, &dano, &[]) {
                tracing::debug!("un elemento no entró en la textura de la escena: {err}");
            }
        }
        let _ = frame.finish()?;
    }
    Ok(textura)
}

fn encuadre_proyeccion(
    fuente: Size<i32, Physical>,
    destino: Size<i32, Physical>,
) -> (f64, Point<i32, Physical>) {
    let proporcion = destino.to_f64() / fuente.to_f64();
    let escala = proporcion.x.min(proporcion.y);
    let ajustado = fuente.to_f64().upscale(escala).to_i32_round::<i32>();
    (
        escala,
        ((destino.w - ajustado.w) / 2, (destino.h - ajustado.h) / 2).into(),
    )
}

fn elemento_proyeccion(
    renderer: &mut GlesRenderer,
    elementos: &[OverlayElement],
    fuente: &Output,
    destino: &Output,
) -> Option<OverlayElement> {
    use smithay::backend::renderer::Renderer;
    use smithay::backend::renderer::element::texture::TextureRenderElement;
    use smithay::utils::Transform;

    let tamano_fuente = fuente
        .current_transform()
        .transform_size(fuente.current_mode()?.size);
    let tamano_destino = destino
        .current_transform()
        .transform_size(destino.current_mode()?.size);
    let escala_fuente = fuente.current_scale().fractional_scale();
    let escala_destino = destino.current_scale().fractional_scale();
    let origen_fuente = fuente
        .current_location()
        .to_f64()
        .to_physical_precise_round(escala_fuente);
    let (escala, margen) = encuadre_proyeccion(tamano_fuente, tamano_destino);
    let posicion = destino
        .current_location()
        .to_f64()
        .to_physical_precise_round(escala_destino)
        + margen;
    // Componer primero recorta al escritorio de origen y conserva su escala
    // para las superficies Wayland, el cursor y el shell.
    let textura = textura_de_escena(
        renderer,
        elementos,
        tamano_fuente,
        origen_fuente,
        escala_fuente,
    )
    .inspect_err(
        |err| tracing::warn!(salida = %destino.name(), "no se pudo componer la proyección: {err}"),
    )
    .ok()?;
    let elemento = TextureRenderElement::from_static_texture(
        Id::new(),
        renderer.context_id(),
        posicion.to_f64(),
        textura,
        1,
        Transform::Normal,
        None,
        None,
        None,
        Some(vec![Rectangle::from_size(
            (tamano_fuente.w, tamano_fuente.h).into(),
        )]),
        Kind::Unspecified,
    );
    Some(OverlayElement::Proyeccion(
        RescaleRenderElement::from_element(elemento, posicion, escala / escala_destino),
    ))
}

// No borrar la marca cuando no se usa el cristal: si el usuario lo muestra
// después, el primer fotograma tiene que muestrear el fondo actual.
fn consumir_fondo_cristal_pendiente(pendiente: &mut bool, usa_cristal: bool) -> bool {
    usa_cristal && std::mem::take(pendiente)
}

fn preparar_fondo_cristal_pendiente(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    usa_cristal: bool,
) {
    if consumir_fondo_cristal_pendiente(&mut state.fondo_cristal_pendiente, usa_cristal)
        && let (Some(fondo), Some(cristal)) = (state.fondo.as_ref(), state.cristal.as_ref())
    {
        let (rgba, tam) = fondo.rgba();
        cristal.borrow_mut().preparar(renderer, rgba, tam);
        state.cristal_commit.increment();
    }
}

/// La escena de un fotograma, de delante hacia atrás.
// 0.1.0
// modified 0.1.1 -- exposición que sale de las ventanas, separador del grupo, ventanas asomadas, banda en GPU y cristal sobre pantalla completa
// modificado en la 0.2.0 -- exposición sin copia debajo, sobre el fondo menos velado
fn componer(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    output: &Output,
) -> Vec<OverlayElement> {
    let scale = output.current_scale().fractional_scale();
    let es_principal = output.current_location() == (0, 0).into();
    let origen_fisico: Point<i32, smithay::utils::Physical> = output
        .current_location()
        .to_f64()
        .to_physical_precise_round(scale);
    let pantalla_tam_fisico = output
        .current_mode()
        .map(|m| output.current_transform().transform_size(m.size))
        .unwrap_or_else(|| (1, 1).into());
    let pantalla_tam = (pantalla_tam_fisico.w, pantalla_tam_fisico.h);
    // Con una ventana a pantalla completa no se dibujan el panel, el dock ni la
    // isla: un vídeo con el panel encima no está a pantalla completa, está
    // maximizado. Lo que se abre a propósito —captura, launchpad, emergentes,
    // OSD— sí sale encima, y el cursor también, que es lo que hace todo el
    // mundo.
    //
    // Salvo con el bloqueo echado: el bloqueo es parte del shell, y las
    // ventanas no se pintan mientras está puesto. Con un vídeo a pantalla
    // completa no quedaba nada que dibujar y el bloqueo salía en negro.
    let bloqueado = state.shell.as_ref().is_some_and(|s| s.esta_bloqueado());
    let vista_tactil = !bloqueado
        && state
            .vista_tactil
            .as_ref()
            .is_some_and(|vista| vista.en_salida(output) && vista.visible());
    let completa = !bloqueado && state.hay_pantalla_completa_en(output);
    let ocultar_barras = completa
        || (vista_tactil
            && state
                .vista_tactil
                .as_ref()
                .is_some_and(|v| v.ocultar_barras()));
    let vista_escritorios = state
        .shell
        .as_ref()
        .is_some_and(|s| s.vista_escritorios_visible())
        && !bloqueado;

    let cristal_activo = bookos_shell::tema::cristal();
    let zonas_cristal = if es_principal && !bookos_shell::tema::efectos_reducidos() {
        state
            .shell
            .as_ref()
            .map(|s| s.zonas_cristal(completa && !vista_escritorios))
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    // En Opaco aún pueden desenfocar el Launchpad y diálogos a pantalla
    // completa. Las zonas del shell ya contemplan esas excepciones. En el
    // resto de cuadros sin cristal basta recordar que el fondo ha avanzado.
    let hay_zona_visible = zonas_cristal.iter().any(|zona| {
        zona.alfa > 0.001 && zona.rect.size.w > 0 && zona.rect.size.h > 0
    });
    preparar_fondo_cristal_pendiente(state, renderer, cristal_activo || hay_zona_visible);

    let cursor_en = (
        state.pointer_location.x * scale,
        state.pointer_location.y * scale,
    )
        .into();

    // El cursor va delante: los elementos se apilan de delante hacia atrás, así
    // que el primero de la lista queda arriba del todo. Cuando se usa la
    // pantalla táctil, el puntero del ratón se oculta.
    let _t = std::time::Instant::now();
    let mut elementos = if state.cursor_oculto_por_toque {
        Vec::new()
    } else {
        crate::cursor::elements(
            renderer,
            &state.cursor_status,
            state.cursor_theme.as_ref(),
            cursor_en,
            scale,
            state.agitar_cursor.escala(),
        )
    };
    // añadido en la 0.2.4 -- miniatura flotante de la última captura en la
    // esquina inferior derecha de la salida principal, justo debajo del cursor.
    if !state.shell.as_ref().is_some_and(|s| s.esta_bloqueado())
        && state
            .space
            .output_geometry(output)
            .is_some_and(|g| g.loc == (0, 0).into())
        && let Some(mini) = state.miniatura_captura.as_ref()
    {
        let pantalla = state.pantalla();
        let ahora = std::time::Instant::now();
        if let Some(el) = mini.elemento(state, renderer, pantalla, scale, ahora) {
            elementos.push(el);
        }
        if let Some(destello) = mini.elemento_destello(pantalla, scale, ahora) {
            elementos.push(destello);
        }
    }
    // El icono de arrastre, justo debajo del cursor. Su origen es el punto del
    // ratón más lo que el cliente lo haya desplazado.
    if let Some((icono, desfase)) = state.icono_arrastre.as_ref() {
        let origen = smithay::utils::Point::<f64, smithay::utils::Physical>::from((
            cursor_en.x + desfase.x as f64 * scale,
            cursor_en.y + desfase.y as f64 * scale,
        ));
        let icono: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
            smithay::backend::renderer::element::surface::render_elements_from_surface_tree(
                renderer,
                icono,
                origen.to_i32_round(),
                scale,
                1.0,
                smithay::backend::renderer::element::Kind::Unspecified,
            );
        elementos.extend(icono.into_iter().map(OverlayElement::Surface));
    }
    // Durante el fundido de tema, la emergente activa (con el tema nuevo) y la
    // foto saliente van justo detrás del cursor: así el puntero nunca queda
    // oculto por la tarjeta ni la tarjeta se compone dos veces detrás de la foto.
    // modified 0.2.3 -- detrás del cursor y sin copia duplicada detrás del fundido
    if es_principal
        && let (Some(fundido), Some(contexto)) =
            (state.fundido.as_ref(), state.contexto_gl.as_ref())
    {
        if let Some(shell) = state.shell.as_ref() {
            let delante = shell.elements(
                renderer,
                false,
                crate::shell::CapaShell::SoloEmergente,
                scale,
            );
            emitir_texturas_shell(&mut elementos, delante, state, pantalla_tam);
        }
        elementos.push(OverlayElement::Textura(fundido.elemento(contexto)));
    }

    let t_cursor = _t.elapsed();
    let _t = std::time::Instant::now();

    // Capas externas por encima de las ventanas. El bloqueo siempre manda:
    // ninguna superficie de cliente puede cubrirlo.
    //
    // Con el conmutador abierto se añaden tras él (primero = delante): es modal
    // y una barra o un teclado de terceros quedaba encima del selector.
    let capas_tras_conmutador = state.conmutador_modo.is_some();
    let capas_arriba = if bloqueado {
        Vec::new()
    } else {
        elementos_capas(renderer, output, &[Layer::Overlay, Layer::Top])
    };
    let mut capas_arriba = Some(capas_arriba);
    if !capas_tras_conmutador {
        elementos.extend(capas_arriba.take().into_iter().flatten());
    }

    let mostrando_ventanas =
        state.conmutador_modo == Some(bookos_shell::conmutador::Modo::Ventanas);
    let entrada = state
        .conmutador_entrada
        .as_ref()
        .map_or(1.0, |m| m.valor().clamp(0.0, 1.0) as f64);
    let desplazamiento_x = state.exposicion_desplazamiento_x.valor() as f64;
    let salida_esc = state
        .exposicion_salida_escritorio
        .as_ref()
        .map_or(0.0, |m| m.valor().clamp(0.0, 1.0) as f64);
    let alfa_mini = (1.0 - salida_esc as f32).clamp(0.0, 1.0);
    let alfa_tarjeta = (((entrada as f32 - 0.15) / 0.70).clamp(0.0, 1.0)) * alfa_mini;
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
            z.radio.to_bits().hash(&mut h);
            z.fuerza.to_bits().hash(&mut h);
            ((z.alfa * 1000.0).round() as u32).hash(&mut h);
        }
        let firma = h.finish();
        let nombre_salida = output.name();
        if state.ultimo_cristal_firma.get(&nombre_salida).copied() != Some(firma) {
            state.ultimo_cristal_firma.insert(nombre_salida, firma);
            state.cristal_commit.increment();
        }
    }

    if vista_tactil {
        crate::multitarea_tactil::dibujar(state, renderer, output, &mut elementos);
    }

    // Meta+Tab reutiliza directamente las superficies de los clientes. No se
    // captura ningún bitmap ni se abre un temporizador: Smithay las escala con
    // la GPU y su damage normal mantiene vivas las miniaturas.
    //
    // Van **delante** de la tarjeta del conmutador, no detrás: con las celdas
    // detrás no podían tener fondo propio —cualquier relleno tapaba la ventana
    // viva— y una celda sin fondo es un marco vacío flotando.
    // Lo andado de la entrada de tres dedos, de 0 a 1. Las ventanas salen de
    // donde estaban y la tarjeta aparece con ellas: sin viaje, la exposición
    // brotaba de golpe y no se veía qué miniatura era qué ventana.
    // modificado en la 0.2.0 -- componer no avanza la física: dos monitores leen el mismo estado.
    if mostrando_ventanas {
        let huecos = state
            .shell
            .as_ref()
            .map(|s| s.conmutador_miniaturas())
            .unwrap_or_default();
        let origen_salida = state
            .space
            .output_geometry(output)
            .map(|g| g.loc)
            .unwrap_or_default();
        let arrastre_exp = state
            .arrastre_exposicion
            .as_ref()
            .filter(|a| a.moviendo)
            .cloned();
        let mut celdas: Vec<_> = state
            .conmutador_destinos
            .iter()
            .zip(huecos)
            .enumerate()
            .collect();
        // añadido en la 0.2.0 -- de vuelta, con el apilado real (el primero se
        // pinta delante): así el último fotograma coincide con el escritorio y
        // la ventana elegida llega ya encima.
        if state.conmutador_salida.is_some() {
            let apilado =
                |w: &smithay::desktop::Window| state.space.elements().position(|e| e == w);
            celdas.sort_by_key(|(_, (w, _))| std::cmp::Reverse(apilado(w)));
        } else if let Some(ref arr) = arrastre_exp {
            celdas.sort_by_key(|(idx, _)| std::cmp::Reverse(*idx == arr.indice));
        }
        let mut previa_split_emitida = false;
        for (idx, (window, hueco)) in celdas {
            if !previa_split_emitida
                && let Some(ref arr) = arrastre_exp
                && idx != arr.indice
                && let Some(zona) = arr.zona_split
            {
                previa_split_emitida = true;
                emitir_previa_split(&mut elementos, state.work_area(), zona, scale);
            }
            let mut hueco = crate::conmutador::hueco_pintado_vivo(
                state.space.element_geometry(window),
                hueco,
                origen_salida,
                entrada,
                desplazamiento_x,
                salida_esc,
            );
            if let Some(ref arr) = arrastre_exp
                && idx == arr.indice
            {
                hueco.loc.x += (arr.actual.x - arr.origen.x).round() as i32;
                hueco.loc.y += (arr.actual.y - arr.origen.y).round() as i32;
            }
            let radio = (bookos_shell::tema::R_BOTON as f64 * scale * entrada) as f32;
            emitir_miniatura(
                &mut elementos,
                renderer,
                state.esquinas.as_ref(),
                window,
                hueco,
                encajada(window, hueco),
                alfa_mini,
                scale,
                radio,
            );
        }
        if !previa_split_emitida
            && let Some(ref arr) = arrastre_exp
            && let Some(zona) = arr.zona_split
        {
            emitir_previa_split(&mut elementos, state.work_area(), zona, scale);
        }
    }

    // El recuadro de la elegida y su rótulo: detrás de las miniaturas —la
    // ventana viva tapa el relleno y deja ver el marco— y delante de la tarjeta.
    if let Some(shell) = state.shell.as_ref() {
        elementos.extend(
            shell
                .conmutador_extras(renderer, alfa_tarjeta)
                .into_iter()
                .map(OverlayElement::Memory),
        );
    }

    // El selector es modal y se mantiene incluso sobre pantalla completa. Va
    // separado del panel/dock, que sí se ocultan en ese caso.
    //
    // modificado en la 0.2.0 -- la exposición vuelve a llevar tarjeta: sin su
    // borde no se veía dónde acababa la vista y las miniaturas flotaban sueltas.
    if let Some(elemento) = state
        .shell
        .as_ref()
        .and_then(|shell| shell.conmutador_element(renderer, alfa_tarjeta))
    {
        elementos.push(OverlayElement::Memory(elemento));
        if cristal_activo
            && !bookos_shell::tema::efectos_reducidos()
            && alfa_tarjeta > 0.001
            && let (Some(cristal), Some((rect, radio))) = (
                state.cristal.as_ref(),
                state
                    .shell
                    .as_ref()
                    .and_then(|s| s.conmutador_cristal_rect()),
            )
        {
            emitir_desenfoque(
                &mut elementos,
                id_cristal(5),
                state.cristal_commit,
                cristal,
                state.fondo.as_ref(),
                origen_fisico,
                pantalla_tam,
                rect,
                radio,
                crate::desenfoque::FUERZA_CRISTAL,
                alfa_tarjeta,
                crate::desenfoque::PerfilCristal::Superficie {
                    escala: scale as f32,
                },
            );
        }
    }
    elementos.extend(capas_arriba.take().into_iter().flatten());

    // La capa de captura, y detrás su velo: delante del resto del shell, que
    // queda atenuado por debajo igual que el escritorio.
    //
    // Y delante de la vista de escritorios: sus miniaturas y su rejilla se
    // componen aquí debajo, por delante de todo lo del shell, y con la captura
    // en su sitio de antes la barra de modos y el «guardar / copiar» quedaban
    // tapados por las ventanas.
    if let Some(shell) = state.shell.as_ref() {
        // El anillo de foco del teclado, delante de todo lo del shell: nada
        // puede taparlo (HIG §11, foco).
        elementos.extend(shell.anillo_foco().into_iter().map(OverlayElement::Color));
        if !state.ocultar_pill_grabacion
            && let Some(pill) = shell.grabacion_pill_element(renderer, scale)
        {
            emitir_texturas_shell(&mut elementos, [pill], state, pantalla_tam);
        }
        emitir_texturas_shell(
            &mut elementos,
            shell.captura_elements(renderer, scale),
            state,
            pantalla_tam,
        );
        match (state.velo_captura.as_mut(), shell.datos_velo_captura()) {
            (Some(velo), Some((pantalla, escala, marcado))) => {
                elementos.push(OverlayElement::Velo(
                    velo.elemento(pantalla, escala, marcado),
                ));
            }
            (None, Some(_)) => {
                elementos.extend(shell.velo_captura().into_iter().map(OverlayElement::Color));
            }
            (_, None) => {}
        }
    }

    // modificado en la 0.2.3 -- la isla ya no se pinta sobre la vista de
    // escritorios: desplegada tapaba las miniaturas, y la capa de debajo ya
    // va `SinIsla`, así que se va en cuanto arranca el gesto.

    // La vista de escritorios compone las mismas superficies Wayland, no
    // capturas. También las apartadas conservan su buffer vivo, de modo que una
    // terminal que siga imprimiendo se actualiza dentro de su miniatura sin un
    // temporizador ni una copia por frame.
    //
    // Delante de la franja de la vista por lo mismo que el conmutador: es lo
    // que permite que cada previa enseñe el fondo de pantalla en vez de ser un
    // marco transparente.
    if vista_escritorios {
        let alfa = state
            .shell
            .as_ref()
            .expect("la vista visible pertenece al shell")
            .avance_emergente();
        let huecos = state
            .shell
            .as_ref()
            .map(|s| s.escritorios_miniaturas())
            .unwrap_or_default();
        // La vista general enseña los escritorios de **una** salida: la que
        // tiene el puntero, que es sobre la que van a actuar el clic y el
        // gesto. Mezclar las ventanas de los dos monitores en las mismas
        // miniaturas no describiría ningún estado que exista.
        let colocadas = crate::escritorios::ventanas_en_vista(state);
        let arrastrada = state
            .arrastre_vista
            .as_ref()
            .filter(|a| a.moviendo)
            .map(|a| (a.window.clone(), a.rect(state.pointer_location)));
        // La que se lleva el puntero va delante de todo lo de la vista, y sale
        // de su miniatura mientras tanto: verla en los dos sitios diría que se
        // está copiando, no moviendo.
        if let Some((window, destino)) = arrastrada.as_ref() {
            let radio = (bookos_shell::tema::R_CONTROL as f64 * scale) as f32;
            emitir_miniatura(
                &mut elementos,
                renderer,
                state.esquinas.as_ref(),
                window,
                *destino,
                encajada(window, *destino),
                1.0,
                scale,
                radio,
            );
        }
        for (i, hueco) in huecos.into_iter().enumerate() {
            // El orden original se conserva: la última ventana del Space es
            // la que está arriba, y los elementos se entregan de delante atrás.
            for (_, window, destino) in colocadas.iter().rev().filter(|(e, _, _)| *e == i) {
                if arrastrada.as_ref().is_some_and(|(w, _)| w == window) {
                    continue;
                }
                // añadido en la 0.2.3 -- con el radio de la miniatura: una
                // ventana maximizada no trae esquinas propias y asomaba en
                // pico. Sin shader, como antes.
                let radio = (bookos_shell::RADIO_MINIATURA_ESCRITORIO as f64 * scale) as f32;
                emitir_miniatura(
                    &mut elementos,
                    renderer,
                    state.esquinas.as_ref(),
                    window,
                    *destino,
                    encajada(window, *destino),
                    alfa,
                    scale,
                    radio,
                );
            }
            // Y detrás de sus ventanas, el fondo de pantalla: es lo que hace
            // que un escritorio vacío se vea como un escritorio y no como un
            // agujero negro en la franja.
            if let Some(fondo) = state.fondo.as_ref()
                && let Some(elemento) = fondo.miniatura(
                    renderer,
                    i,
                    (hueco.loc.x as f64 * scale, hueco.loc.y as f64 * scale),
                    (hueco.size.w, hueco.size.h),
                    output
                        .current_mode()
                        .map_or((1, 1), |m| (m.size.w, m.size.h)),
                    scale,
                    alfa,
                )
            {
                elementos.push(OverlayElement::Memory(elemento));
            }
        }
    }

    // Las del escritorio actual, repartidas bajo la franja. Van fuera del
    // `if` de la vista porque también se pintan mientras se cierra, volviendo
    // a su sitio.
    let vista_abierta = state
        .shell
        .as_ref()
        .is_some_and(|s| s.vista_escritorios_abierta());
    let expuestas = crate::escritorios::expuestas_ahora(state, vista_abierta);
    let arrastrada_vista = state
        .arrastre_vista
        .as_ref()
        .filter(|a| a.moviendo)
        .map(|a| a.window.clone());
    // El ✕ de la ventana bajo el puntero, delante de todo lo de la rejilla:
    // los elementos van de delante a atrás, así que entra el primero.
    if vista_escritorios
        && arrastrada_vista.is_none()
        && let Some((_, boton)) =
            crate::escritorios::con_cierre_visible(&expuestas, state.pointer_location)
    {
        let lado = (crate::escritorios::LADO_CERRAR as f64 * scale).round() as i32;
        let tema = bookos_shell::tema::actual();
        let señalado = boton.to_f64().contains(state.pointer_location);
        if state
            .boton_cerrar_vista
            .as_ref()
            .is_none_or(|(l, t, s, _)| (*l, *t, *s) != (lado, tema, señalado))
        {
            state.boton_cerrar_vista = crate::escritorios::imagen_cerrar(lado, señalado)
                .map(|b| (lado, tema, señalado, b));
        }
        if let Some((lado, _, _, buffer)) = state.boton_cerrar_vista.as_ref()
            && let Ok(elemento) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                boton.loc.to_f64().to_physical_precise_round(scale),
                buffer,
                None,
                Some(Rectangle::from_size((*lado as f64, *lado as f64).into())),
                Some(boton.size),
                Kind::Unspecified,
            )
        {
            elementos.push(OverlayElement::Memory(elemento));
        }
    }
    let peso_radio = if bookos_shell::tema::efectos_reducidos() {
        if vista_abierta { 1.0 } else { 0.0 }
    } else {
        state
            .shell
            .as_ref()
            .map_or(0.0, |s| s.avance_emergente() as f64)
    };
    let radio_expuesta = (bookos_shell::tema::R_CONTROL as f64 * scale * peso_radio) as f32;
    for (window, destino) in expuestas.iter().rev() {
        if arrastrada_vista.as_ref() == Some(window) {
            continue;
        }
        let mut recorte_logico = encajada(window, *destino);
        // Con su barra de título, a la misma escala: sin ella, una ventana
        // decorada por BookOS se veía sin nombre y no se sabía cuál era.
        if crate::decoracion::decorada(window)
            && let Some(id) = crate::decoracion::id(window)
        {
            let geo = window.geometry().size;
            let factor = destino.size.w as f64 / geo.w.max(1) as f64;
            let alto = (crate::decoracion::ALTO as f64 * factor).round() as i32;
            recorte_logico.loc.y -= alto;
            recorte_logico.size.h += alto;
            let esquina = Point::<i32, Logical>::from((destino.loc.x, destino.loc.y - alto))
                .to_f64()
                .to_physical_precise_round(scale);
            let estado = crate::decoracion::estado_de(state, window);
            if let Some(shell) = state.shell.as_mut()
                && let Some(barra) = shell.barra_ventana(renderer, id, geo.w, estado, esquina, 1.0)
            {
                let escalada = RescaleRenderElement::from_element(
                    barra,
                    esquina.to_i32_round(),
                    Scale::from(factor),
                );
                match state.esquinas.as_ref().filter(|_| radio_expuesta > 0.5) {
                    Some(esquinas) => {
                        let recorte = recorte_logico.to_f64().to_physical_precise_round(scale);
                        elementos.push(OverlayElement::Redondeada(
                            crate::esquinas::Redondeada::barra(
                                escalada,
                                esquinas,
                                recorte,
                                radio_expuesta,
                                scale,
                            ),
                        ));
                    }
                    None => elementos.push(OverlayElement::MemoriaEscalada(escalada)),
                }
            }
        }
        emitir_miniatura(
            &mut elementos,
            renderer,
            state.esquinas.as_ref(),
            window,
            *destino,
            recorte_logico,
            1.0,
            scale,
            radio_expuesta,
        );
    }

    // añadido en la 0.2.0 -- el brillo de Zenith.
    // modificado en la 0.2.0 -- entre la isla y el panel: detrás, la barra opaca se comía todo el
    // borde de arriba; delante de la isla, el halo le lavaba el negro y tapaba el texto.
    let brillo = if completa || bloqueado {
        state.brillo.clear();
        Vec::new()
    } else {
        crate::brillo::elementos(state, renderer, output)
    };
    let capas: &[crate::shell::CapaShell] = if vista_escritorios {
        &[crate::shell::CapaShell::SinIsla]
    } else if brillo.is_empty() {
        &[crate::shell::CapaShell::Todo]
    } else {
        &[
            crate::shell::CapaShell::SoloIsla,
            crate::shell::CapaShell::SinIsla,
        ]
    };
    if es_principal && !bloqueado {
        elementos.extend(
            state
                .space
                .output_geometry(output)
                .and_then(|pantalla| crate::raya::elemento(state, pantalla, scale))
                .map(OverlayElement::Color),
        );
    }
    if es_principal {
        for (i, &capa) in capas.iter().enumerate() {
            if i + 1 == capas.len() {
                elementos.extend(brillo.iter().cloned().map(OverlayElement::Velo));
            }
            if let Some(shell) = state.shell.as_ref() {
                emitir_texturas_shell(
                    &mut elementos,
                    shell.elements(renderer, ocultar_barras && !vista_escritorios, capa, scale),
                    state,
                    pantalla_tam,
                );
            }
        }
    } else {
        elementos.extend(brillo.iter().cloned().map(OverlayElement::Velo));
    }

    // El bloqueo interactivo vive en la salida principal. Las demás deben
    // quedar cubiertas también: nunca se deja una ventana visible porque el
    // monitor se conectó después de bloquear. Al desbloquear desaparece en el
    // mismo frame que la superficie principal.
    if bloqueado
        && (!es_principal || state.shell.as_ref().is_some_and(|s| s.esta_muerto()))
    {
        static BLOQUEO_SECUNDARIO: std::sync::OnceLock<Id> = std::sync::OnceLock::new();
        elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
            BLOQUEO_SECUNDARIO.get_or_init(Id::new).clone(),
            Rectangle::new(origen_fisico, pantalla_tam_fisico),
            0,
            [0.015, 0.02, 0.03, 1.0],
            Kind::Unspecified,
        )));
    }

    // El velo del conmutador va detrás del panel y del dock —que siguen
    // legibles— y delante de las ventanas del escritorio.
    if mostrando_ventanas {
        static VELO_CONMUTADOR: std::sync::OnceLock<Id> = std::sync::OnceLock::new();
        let base_velo = if cristal_activo {
            if bookos_shell::tema::es_claro() {
                0.14
            } else {
                0.26
            }
        } else {
            0.32
        };
        let velo_alfa = base_velo * (entrada as f32) * alfa_mini;
        elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
            VELO_CONMUTADOR.get_or_init(Id::new).clone(),
            Rectangle::new(origen_fisico, pantalla_tam_fisico),
            0,
            // Lo justo para que las ventanas se despeguen del fondo: con 0,56
            // el fondo casi desaparecía y no se sabía dónde estaba uno.
            [0.0, 0.0, 0.0, velo_alfa],
            Kind::Unspecified,
        )));
    }
    let t_shell = _t.elapsed();
    let _t = std::time::Instant::now();

    // La vista previa del encaje va delante de las ventanas —tiene que verse
    // sobre la que estás arrastrando— pero detrás del panel y del dock, que
    // mandan siempre.
    let area = state.work_area();
    elementos.extend(
        state
            .arrastre
            .as_ref()
            .map(|a| a.previa(area, scale))
            .unwrap_or_default()
            .into_iter()
            .map(OverlayElement::Color),
    );
    // Un icono del dock sobre un borde enseña la misma zona que una ventana.
    // añadido en la 0.2.4
    if es_principal && let Some(sitio) = state.shell.as_ref().and_then(|s| s.dock_sitio()) {
        let zona = crate::multitarea::zona_de_sitio(sitio);
        emitir_previa_zona(&mut elementos, zona.rect(area), scale);
    }

    // El velo de la emergente va detrás del shell y delante de las ventanas: es
    // lo que hace que el escritorio se vea apagado por debajo sin que el shell
    // tenga que rasterizar la pantalla entera en CPU.
    if es_principal {
        elementos.extend(
            state
                .shell
                .as_ref()
                .and_then(|shell| shell.velo())
                .map(OverlayElement::Color),
        );
    }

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
                origen_fisico,
                pantalla_tam,
                z.rect,
                z.radio,
                z.fuerza,
                z.alfa,
                if z.canal == crate::shell::CanalCristal::Pantalla {
                    crate::desenfoque::PerfilCristal::Fondo
                } else if z.canal == crate::shell::CanalCristal::Panel {
                    // Sin contorno: la luz de arriba encendía una franja clara
                    // en la fila 2 de una barra pegada al borde de la pantalla,
                    // que se leía como un brillo. Escala 0 y no `Fondo` para
                    // conservar el cristal contextual sobre ventanas.
                    crate::desenfoque::PerfilCristal::Superficie { escala: 0.0 }
                } else {
                    crate::desenfoque::PerfilCristal::Superficie {
                        escala: scale as f32,
                    }
                },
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
                origen_fisico,
                pantalla_tam,
                Rectangle::new(origen_fisico, pantalla_tam_fisico),
                0.0,
                3.0,
                alfa_exp,
                crate::desenfoque::PerfilCristal::Fondo,
            );
        }
    }

    // Con el bloqueo echado no se dibuja ninguna ventana. No es cosmética: si
    // se dibujan, el escritorio se ve por debajo de la pantalla de bloqueo y
    // esta deja de proteger nada. Se comprobó en pantalla — konsole se veía
    // entera detrás del reloj.

    // Las ventanas que se están cerrando, encima de las demás: es la última
    // imagen de algo que ya no está, y lo que tapaba se ve a través mientras se
    // desvanece.
    state.cierres.retain(|c| !c.terminado());
    if let Some(contexto) = state
        .contexto_gl
        .clone()
        .filter(|_| !bloqueado && !vista_tactil)
    {
        for cierre in &state.cierres {
            if let (Some(barra), Some(ahora), Some(shell)) = (
                cierre.barra.as_ref(),
                cierre.barra_ahora(scale),
                state.shell.as_mut(),
            ) && let Some(elemento) = shell.barra_ventana(
                renderer,
                barra.id,
                barra.ancho,
                barra.estado.clone(),
                ahora.origen,
                ahora.alfa,
            ) {
                elementos.push(OverlayElement::MemoriaEscalada(
                    RescaleRenderElement::from_element(
                        elemento,
                        ahora.centro,
                        Scale::from(ahora.zoom),
                    ),
                ));
            }
            elementos.extend(
                cierre
                    .elementos(&contexto, scale)
                    .into_iter()
                    .map(OverlayElement::Textura),
            );
        }
    }

    // Y por último las ventanas, que quedan debajo de todo lo anterior.
    //
    // Se generan a mano en vez de con `space_render_elements` para no arrastrar
    // el tipo envuelto `SpaceRenderElements` al enum: aquí solo queremos
    // superficies. `elements()` va de abajo arriba, así que se recorre al revés.
    let ventanas: Vec<_> = if bloqueado || vista_tactil {
        Vec::new()
    } else {
        state
            .space
            .elements()
            .rev()
            .filter(|w| crate::multitarea::visible(state, w))
            .filter_map(|w| state.space.element_location(w).map(|loc| (w.clone(), loc)))
            .collect()
    };
    // Al desbloquear, las ventanas entran a la vez que el bloqueo se va: antes
    // aparecían enteras en el primer fotograma y solo el reloj y el campo se
    // desvanecían encima, así que el escritorio saltaba a la vista de golpe.
    // Crecen un 4 % desde su centro, lo justo para que parezca que el
    // escritorio se acerca en vez de encenderse.
    let desbloqueo = state.shell.as_ref().and_then(|s| s.progreso_desbloqueo());
    let foco_tactil = state
        .cursor_oculto_por_toque
        .then(|| state.ventana_con_foco())
        .flatten();
    for (window, loc) in ventanas {
        // Las que están en la rejilla de la vista general, o volviendo de
        // ella, ya se han pintado allí. Pintarlas también aquí las duplicaba;
        // con la vista abierta no se notaba solo porque comparten id con su
        // copia y el damage tracker no volvía a pintar su sitio, que es
        // casualidad y no garantía.
        if expuestas.iter().any(|(w, _)| *w == window) {
            continue;
        }
        // Y las de la exposición de tres dedos, por lo mismo: la miniatura es
        // la ventana que viaja a su hueco. Pintada también aquí se veía la
        // original quieta y oscurecida debajo de su copia.
        if mostrando_ventanas && state.conmutador_destinos.iter().any(|w| *w == window) {
            continue;
        }
        // Una ventana que se va al dock —o que vuelve— manda sobre las demás
        // animaciones: su recorrido, su tamaño y su desvanecido salen de un
        // solo sitio, y mezclarlo con el zoom de entrada daría dos escalas
        // multiplicándose.
        let encogido = crate::ventanas::encogido(&window);
        // Con shader, el minimizar es el «magic lamp»: la ventana se congela en
        // una textura la primera vez y a partir de ahí la dibuja el genio, no
        // sus superficies. Sin shader se sigue por el camino de abajo, que la
        // encoge sin deformarla.
        if let (Some(e), Some(genio), true) = (encogido, state.genio.as_ref(), state.genio_activo) {
            if !state.capturas.iter().any(|(w, _)| *w == window)
                && let Some(captura) = crate::genio::capturar(renderer, &window, scale)
            {
                state.capturas.push((window.clone(), captura));
            }
            if let Some((_, captura)) = state.capturas.iter().find(|(w, _)| *w == window) {
                elementos.push(OverlayElement::Genio(crate::genio::Elemento::new(
                    captura,
                    genio,
                    state.genio_commit,
                    e.origen,
                    e.destino,
                    crate::ventanas::progreso_encogido(e),
                    scale,
                )));
                continue;
            }
        }
        let (alfa, escala_ventana, zoom_entrada, redimensionando) = match encogido {
            Some(e) => {
                let (_, escala, alfa) = crate::ventanas::encogido_ahora(e);
                (alfa, Scale::from(escala), escala, false)
            }
            None => {
                let (alfa, zoom) = crate::ventanas::animacion(&window);
                let (alfa, zoom) = match desbloqueo {
                    Some(p) => (alfa * p, zoom * (0.94 + 0.06 * f64::from(p))),
                    None => (alfa, zoom),
                };
                let zoom = zoom * crate::ventanas::escala_foco(&window);
                // Al maximizar o encajar, el buffer nuevo entra escalado desde
                // el tamaño viejo: es la parte de la animación que faltaba,
                // porque `posicion` solo movía la esquina y el tamaño cambiaba
                // de golpe.
                let resize = crate::ventanas::escala_resize(&window, window.geometry().size);
                let redimensionando = resize.x != 1.0 || resize.y != 1.0;
                (
                    alfa,
                    Scale::from((zoom * resize.x, zoom * resize.y)),
                    zoom,
                    redimensionando,
                )
            }
        };
        // Una ventana que aún no tiene sitio no se dibuja. Enseñarla mientras
        // tanto significa un fotograma con el cliente pegado a la esquina
        // superior izquierda antes de saltar al centro, y ese salto se ve.
        if alfa <= 0.0 {
            continue;
        }
        // La posición de dibujo descuenta el marco del cliente: `geometry().loc`
        // es el hueco entre el borde del buffer y la ventana visible (sombras).
        let mut animada = match encogido {
            Some(e) => crate::ventanas::encogido_ahora(e).0,
            None => crate::ventanas::posicion(&window, loc),
        };
        animada += crate::escritorios::desfase_subpixel(state, &window);
        let origen = (animada - window.geometry().loc.to_f64()).to_physical_precise_round(scale);
        let superficies = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
            renderer,
            origen,
            Scale::from(scale),
            alfa,
        );

        // El centro de la ventana, que es desde donde crece el zoom de entrada.
        // Se calcula antes que nada porque la barra de título comparte esa
        // animación: escalarla desde su propio centro la separaría de la
        // ventana a la que va pegada.
        let geo = window.geometry().size;
        let centro = Point::<f64, Logical>::from((
            animada.x + geo.w as f64 / 2.0,
            animada.y + geo.h as f64 / 2.0,
        ))
        .to_physical_precise_round(scale);
        // Un resize y el encogido por escala se anclan en la esquina
        // interpolada (`animada` ya viene desplazada respecto al centro del
        // icono): si usáramos `centro`, el zoom desplazaría la ventana hacia
        // abajo y a la derecha respecto al dock. La entrada normal sí nace desde
        // el centro, que es un gesto distinto.
        let ancla_esquina =
            Point::<f64, Logical>::from((animada.x, animada.y)).to_physical_precise_round(scale);
        let ancla_ventana = if redimensionando || encogido.is_some() {
            ancla_esquina
        } else {
            centro
        };

        if foco_tactil.as_ref() == Some(&window)
            && encogido.is_none()
            && escala_ventana.x == 1.0
            && escala_ventana.y == 1.0
            && !crate::ventanas::encajada(&window)
            && !crate::ventanas::completa(&window)
            && !crate::multitarea::agrupada(state, &window)
        {
            // El tirador señala el blanco táctil de la esquina, sin añadir
            // otro control a la ventana cuando se usa el ratón.
            static ASA_TACTIL: std::sync::OnceLock<[Id; 3]> = std::sync::OnceLock::new();
            let ids = ASA_TACTIL.get_or_init(|| std::array::from_fn(|_| Id::new()));
            let fondo = bookos_shell::tema::card();
            let tinta = bookos_shell::tema::texto();
            let vertice = animada + geo.to_f64();
            for (id, (x, y, w, h, color)) in ids.iter().zip([
                (-4.0, -12.0, 2.0, 10.0, tinta),
                (-12.0, -4.0, 8.0, 2.0, tinta),
                (-14.0, -14.0, 14.0, 14.0, fondo),
            ]) {
                let rect = Rectangle::new(vertice + Point::from((x, y)), (w, h).into());
                elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
                    id.clone(),
                    rect.to_physical_precise_round(scale),
                    0,
                    [color.r, color.g, color.b, 1.0],
                    Kind::Unspecified,
                )));
            }
        }

        if encogido.is_none()
            && let Some((id, eje, rect)) = crate::multitarea::separador_de(state, &window)
        {
            static TIRADOR_SEPARADOR: std::sync::OnceLock<Id> = std::sync::OnceLock::new();
            let tirador = bookos_shell::tema::texto();
            let a = 0.55f32;
            // modificado en la 0.2.4 -- tumbado si van una encima de la otra
            let (w, h) = match eje {
                crate::multitarea::Eje::Columnas => (4, 48),
                crate::multitarea::Eje::Filas => (48, 4),
            };
            let tirador_rect = Rectangle::new(
                (
                    rect.loc.x + (rect.size.w - w).max(0) / 2,
                    rect.loc.y + (rect.size.h - h).max(0) / 2,
                )
                    .into(),
                (w.min(rect.size.w.max(1)), h.min(rect.size.h.max(1))).into(),
            );
            elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
                TIRADOR_SEPARADOR.get_or_init(Id::new).clone(),
                Rectangle::new(
                    tirador_rect.loc.to_f64().to_physical_precise_round(scale),
                    tirador_rect.size.to_f64().to_physical_precise_round(scale),
                ),
                0,
                [tirador.r * a, tirador.g * a, tirador.b * a, a],
                Kind::Unspecified,
            )));
            let color = bookos_shell::tema::card();
            elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
                id,
                Rectangle::new(
                    rect.loc.to_f64().to_physical_precise_round(scale),
                    rect.size.to_f64().to_physical_precise_round(scale),
                ),
                0,
                [color.r, color.g, color.b, 1.0],
                Kind::Unspecified,
            )));
        }

        // La barra va **delante de su ventana y detrás de las de encima**, así
        // que se emite aquí dentro y no con el resto del shell: en
        // `custom_elements` la barra de una ventana tapada se dibujaría sobre la
        // que tiene delante.
        if crate::decoracion::decorada(&window) {
            let barra = crate::decoracion::estado_de(state, &window);
            let id = crate::decoracion::id(&window);
            let origen_barra = Point::<f64, Logical>::from((
                animada.x,
                animada.y - crate::decoracion::ALTO as f64,
            ))
            .to_physical_precise_round(scale);
            if let (Some(id), Some(shell)) = (id, state.shell.as_mut())
                && let Some(elemento) =
                    shell.barra_ventana(renderer, id, geo.w, barra, origen_barra, alfa)
            {
                // La barra acompaña el ancho, pero mantiene sus 32 px de
                // alto durante el resize; escalarla en Y haría que los
                // botones engordasen y se separasen del cliente.
                let escala_barra = if redimensionando {
                    Scale::from((escala_ventana.x, zoom_entrada))
                } else {
                    escala_ventana
                };
                let ancla_barra = if encogido.is_some() {
                    ancla_esquina
                } else if redimensionando {
                    origen_barra.to_i32_round()
                } else {
                    centro
                };
                elementos.push(if escala_barra.x == 1.0 && escala_barra.y == 1.0 {
                    OverlayElement::Memory(elemento)
                } else {
                    OverlayElement::MemoriaEscalada(RescaleRenderElement::from_element(
                        elemento,
                        ancla_barra,
                        escala_barra,
                    ))
                });
            }
        }

        if escala_ventana.x == 1.0 && escala_ventana.y == 1.0 {
            elementos.extend(superficies.into_iter().map(OverlayElement::Surface));
            continue;
        }
        if perfil_activo() {
            // La animación de una ventana no se puede capturar con las
            // herramientas del sistema —en Wayland puro no hay `import -window
            // root`—, así que la forma de comprobar que de verdad se dibujan
            // fotogramas intermedios es verlos pasar aquí.
            tracing::info!(
                alfa = format_args!("{alfa:.2}"),
                escala_x = format_args!("{:.3}", escala_ventana.x),
                escala_y = format_args!("{:.3}", escala_ventana.y),
                "fotograma de entrada"
            );
        }
        // La entrada crece desde el centro; el resize, desde su esquina visible
        // interpolada. `ancla_ventana` elige uno u otro sin cambiar el tipo de
        // elemento que compone la GPU.
        elementos.extend(superficies.into_iter().map(|elemento| {
            OverlayElement::Escalada(RescaleRenderElement::from_element(
                elemento,
                ancla_ventana,
                escala_ventana,
            ))
        }));
    }

    // Las apartadas por «mostrar escritorio», asomando por el borde y detrás
    // de todo lo que se abra mientras tanto. Su superficie sigue viva aunque
    // no estén en el `Space`, igual que en la vista de escritorios.
    if !bloqueado && !completa && !vista_escritorios {
        for (window, loc) in crate::escritorios::asomadas(state, &output.name()) {
            let origen =
                (loc.to_f64() - window.geometry().loc.to_f64()).to_physical_precise_round(scale);
            if crate::decoracion::decorada(&window) {
                let barra = crate::decoracion::estado_de(state, &window);
                let origen_barra = Point::<f64, Logical>::from((
                    loc.x as f64,
                    (loc.y - crate::decoracion::ALTO) as f64,
                ))
                .to_physical_precise_round(scale);
                if let (Some(id), Some(shell)) =
                    (crate::decoracion::id(&window), state.shell.as_mut())
                    && let Some(elemento) = shell.barra_ventana(
                        renderer,
                        id,
                        window.geometry().size.w,
                        barra,
                        origen_barra,
                        1.0,
                    )
                {
                    elementos.push(OverlayElement::Memory(elemento));
                }
            }
            elementos.extend(
                window
                    .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                        renderer,
                        origen,
                        Scale::from(scale),
                        1.0,
                    )
                    .into_iter()
                    .map(OverlayElement::Surface),
            );
        }
    }

    if !bloqueado {
        elementos.extend(elementos_capas(renderer, output, &[Layer::Bottom]));
    }

    // Los iconos del escritorio, entre el fondo y las ventanas: son parte del
    // escritorio, no de lo que va por encima. Con el bloqueo echado no se
    // dibujan por lo mismo que las ventanas — enseñarían qué hay en la carpeta
    // de quien no ha desbloqueado todavía.
    //
    // La banda elástica va delante de ellos: al barrer se ve el filo cruzando
    // por encima de los nombres, no por debajo.
    if es_principal && !bloqueado && (!completa || vista_tactil) {
        if let Some(shell) = state.shell.as_ref() {
            match (state.banda.as_mut(), shell.banda()) {
                (Some(banda), Some((rect, escala))) => {
                    elementos.push(OverlayElement::Velo(banda.elemento(rect, escala)));
                }
                (None, Some(_)) => elementos.extend(
                    shell
                        .banda_elementos()
                        .into_iter()
                        .map(OverlayElement::Color),
                ),
                (_, None) => {}
            }
        }
        let iconos = state
            .shell
            .as_ref()
            .map(|shell| shell.elementos_escritorio(renderer))
            .unwrap_or_default();
        elementos.extend(iconos.into_iter().map(OverlayElement::Memory));
    }

    if !bloqueado {
        elementos.extend(elementos_capas(renderer, output, &[Layer::Background]));
    }

    // Continuidad de fondo al bloquear y desbloquear: atenúa suavemente el
    // wallpaper detrás del bloqueo (y debajo de las ventanas que entran) y
    // resuelve un leve zoom de profundidad al volver al escritorio.
    let peso_bloqueo = if bloqueado {
        state
            .shell
            .as_ref()
            .map_or(1.0, |s| s.bloqueo_entradas()[0])
    } else if let Some(t) = state
        .shell
        .as_ref()
        .and_then(|s| s.progreso_fondo_desbloqueo())
    {
        (1.0 - t).clamp(0.0, 1.0)
    } else {
        0.0
    };
    if peso_bloqueo > 0.002 && es_principal {
        static VELO_BLOQUEO: std::sync::OnceLock<Id> = std::sync::OnceLock::new();
        let alfa_velo = 0.22 * peso_bloqueo;
        elementos.push(OverlayElement::Color(SolidColorRenderElement::new(
            VELO_BLOQUEO.get_or_init(Id::new).clone(),
            Rectangle::new(origen_fisico, pantalla_tam_fisico),
            0,
            [0.0, 0.0, 0.0, alfa_velo],
            Kind::Unspecified,
        )));
    }

    // El fondo va el último de la lista, o sea el más atrás de todo: detrás de
    // las ventanas, del shell y del cristal.
    // El avance del fundido se pide **antes** del `if`: es también quien suelta
    // el fondo saliente al terminar, y dentro del `if` no correría en el caso en
    // que no hay fondo nuevo.
    let fundido = avance_fundido(state);
    if let Some(fondo) = state.fondo.as_ref() {
        let geo = state
            .space
            .output_geometry(output)
            .unwrap_or_else(|| Rectangle::new((0, 0).into(), (1, 1).into()));
        let (lw, lh) = (geo.size.w, geo.size.h);
        // Mientras se cambia de escritorio el fondo no se queda quieto: se
        // agranda un poco y se corre en sentido contrario a la vista. Fuera de
        // la transición esto devuelve la posición y el tamaño de siempre.
        // Al cambiar de escritorio el fondo se desliza con las ventanas, a la
        // misma velocidad: la pantalla entera es una tira que se corre de lado.
        // Son dos porque el que se va deja el borde al descubierto y detrás
        // está el del escritorio al que se llega, pegado a él.
        // La tira es la de **esta** salida: con un cambio en marcha en un solo
        // monitor, el fondo del otro no se mueve.
        // `from_buffer` toma la posición en físicos y la tira va en lógicos:
        // sin escalar, a escala 2 el fondo corría a la mitad que las ventanas
        // y el entrante asomaba con la costura a media pantalla.
        // modificado en la 0.2.0
        let fisico = |x: i32| (x as f64 * scale).round() as i32;
        let (saliente, entrante) = match state.escritorios.tira_fondo(&output.name()) {
            Some((s, e)) => (fisico(s), Some(fisico(e))),
            None => (0, None),
        };
        if let Some(x) = entrante
            && let Some(elemento) = fondo.elemento_gemelo_en(
                renderer,
                (origen_fisico.x + x, origen_fisico.y),
                (lw, lh),
                scale,
            )
        {
            elementos.push(OverlayElement::Memory(elemento));
        }
        if let Some(elemento) = fondo.elemento_con_alfa(
            renderer,
            (origen_fisico.x + saliente, origen_fisico.y),
            (lw, lh),
            scale,
            // Mientras dura el cambio de imagen, el fondo nuevo entra
            // apareciendo por encima del que se va. Fuera de la transición
            // esto es 1,0 y no cuesta nada.
            fundido.unwrap_or(1.0),
        ) {
            if !bookos_shell::tema::efectos_reducidos()
                && saliente == 0
                && entrante.is_none()
                && peso_bloqueo > 0.001
            {
                let centro_fondo: Point<i32, smithay::utils::Physical> = (
                    origen_fisico.x + (lw as f64 * 0.5 * scale).round() as i32,
                    origen_fisico.y + (lh as f64 * 0.5 * scale).round() as i32,
                )
                    .into();
                let zoom = 1.0 + 0.03 * f64::from(peso_bloqueo);
                elementos.push(OverlayElement::MemoriaEscalada(
                    RescaleRenderElement::from_element(elemento, centro_fondo, Scale::from(zoom)),
                ));
            } else {
                elementos.push(OverlayElement::Memory(elemento));
            }
        }
    }

    // Y debajo de todo, el fondo que se está yendo. Va el último de la lista
    // —los elementos se apilan de delante hacia atrás— para que el nuevo se
    // mezcle **sobre** él y no al revés.
    if fundido.is_some()
        && let Some((saliente, _)) = state.fondo_saliente.as_ref()
    {
        let geo = state
            .space
            .output_geometry(output)
            .unwrap_or_else(|| Rectangle::new((0, 0).into(), (1, 1).into()));
        // Su buffer propio, no el gemelo: son dos `Fondo` distintos, así
        // que los identificadores ya son distintos y el seguimiento de daño
        // los ve como dos rectángulos. Pedir el gemelo aquí sería una
        // segunda copia de veinte megas para nada.
        if let Some(elemento) = saliente.elemento_en(
            renderer,
            (origen_fisico.x, origen_fisico.y),
            (geo.size.w, geo.size.h),
            scale,
        ) {
            elementos.push(OverlayElement::Memory(elemento));
        }
    }

    if perfil_activo() {
        let t_ventanas = _t.elapsed();
        if t_cursor.as_millis() > 1 || t_shell.as_millis() > 1 || t_ventanas.as_millis() > 1 {
            tracing::info!(
                cursor_ms = format_args!("{:.2}", t_cursor.as_secs_f64() * 1000.0),
                shell_ms = format_args!("{:.2}", t_shell.as_secs_f64() * 1000.0),
                ventanas_ms = format_args!("{:.2}", t_ventanas.as_secs_f64() * 1000.0),
                "escena lenta"
            );
        }
    }
    elementos
}

/// Convierte las layer-surfaces de una salida en elementos GLES. La posición
/// se expresa en el escritorio global; KMS traslada luego toda la escena al
/// origen local del CRTC correspondiente.
// 0.1.0
fn elementos_capas(
    renderer: &mut GlesRenderer,
    output: &Output,
    capas: &[Layer],
) -> Vec<OverlayElement> {
    let scale = output.current_scale().fractional_scale();
    let origen_salida = output.current_location();
    let map = layer_map_for_output(output);
    capas
        .iter()
        .flat_map(|capa| map.layers_on(*capa).rev())
        .filter_map(|surface| map.layer_geometry(surface).map(|geo| (surface, geo.loc)))
        .flat_map(|(surface, loc)| {
            surface.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                (loc + origen_salida)
                    .to_f64()
                    .to_physical_precise_round(scale),
                Scale::from(scale),
                1.0,
            )
        })
        .map(OverlayElement::Surface)
        .collect()
}

/// Entrega el reloj de frame también a paneles y fondos layer-shell. Sin este
/// callback la primera imagen aparece, pero el cliente queda esperando para
/// siempre antes de producir la siguiente.
// 0.1.0
pub fn enviar_frames_capas(
    output: &Output,
    tiempo: std::time::Duration,
    periodo: std::time::Duration,
) {
    let map = layer_map_for_output(output);
    for layer in map.layers() {
        layer.send_frame(
            output,
            tiempo,
            Some(periodo),
            smithay::desktop::utils::surface_primary_scanout_output,
        );
    }
}

/// «App Nap» desde el compositor: envía `wl_surface.frame` a las ventanas
/// visibles y reduce a 1 Hz las ventanas 100 % cubiertas por una ventana
/// superior en pantalla completa o maximizada (y las pausa con el bloqueo).
///
/// Las ventanas minimizadas o en otro escritorio ya no están en `Space`, así
/// que no reciben frames; esto cubre además las tapadas en el escritorio actual.
// añadido en la 0.2.4
pub fn enviar_frames_ventanas(
    state: &mut BookosComp,
    output: &Output,
    tiempo: std::time::Duration,
    periodo: std::time::Duration,
) {
    use smithay::desktop::utils::surface_primary_scanout_output;

    // Con el bloqueo echado las ventanas no son visibles.
    if state.shell.as_ref().is_some_and(|s| s.esta_bloqueado()) {
        return;
    }
    let vista_abierta = state.emisiones.hay()
        || state.conmutador_pegado
        || state.conmutador_entrada.is_some()
        || state
            .shell
            .as_ref()
            .is_some_and(|s| s.vista_escritorios_abierta());
    let ahora = std::time::Instant::now();
    let latido_nap = ahora.duration_since(state.ultimo_app_nap) >= std::time::Duration::from_secs(1);
    if latido_nap {
        state.ultimo_app_nap = ahora;
    }

    // Recorremos de delante hacia atrás (arriba a abajo en el Z-order).
    let mut oclusores: Vec<smithay::utils::Rectangle<i32, smithay::utils::Logical>> = Vec::new();
    let ventanas: Vec<smithay::desktop::Window> = state.space.elements().rev().cloned().collect();
    for window in ventanas {
        let geo = state.space.element_geometry(&window);
        let oculta = !vista_abierta
            && geo.is_some_and(|g| {
                oclusores.iter().any(|oc| {
                    oc.loc.x <= g.loc.x
                        && oc.loc.y <= g.loc.y
                        && oc.loc.x + oc.size.w >= g.loc.x + g.size.w
                        && oc.loc.y + oc.size.h >= g.loc.y + g.size.h
                })
            });
        if !oculta || latido_nap {
            let p = if oculta {
                std::time::Duration::from_secs(1)
            } else {
                periodo
            };
            window.send_frame(output, tiempo, Some(p), surface_primary_scanout_output);
        }
        if !vista_abierta
            && (crate::ventanas::completa(&window) || crate::ventanas::maximizada(&window))
            && let Some(g) = geo
        {
            oclusores.push(g);
        }
    }

    // Ventanas compartidas que no están en `Space` (p. ej. minimizadas o en otro
    // escritorio) también necesitan frame callbacks para seguir produciendo vídeo.
    for window in state.emisiones.ventanas_activas() {
        if state.space.element_geometry(&window).is_none() {
            window.send_frame(output, tiempo, Some(periodo), surface_primary_scanout_output);
        }
    }
}

/// Una aplicación o proceso que usa activamente cámara, micrófono o pantalla.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppSensor {
    pub nombre: String,
    pub app_id: String,
    pub icono: String,
    pub binario: String,
    pub pid: Option<u32>,
}

/// Estado agregado y detalle por aplicación de los sensores de privacidad.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EstadoSensores {
    pub camara: bool,
    pub microfono: bool,
    pub apps_camara: Vec<AppSensor>,
    pub apps_microfono: Vec<AppSensor>,
    pub apps_pantalla_pw: Vec<AppSensor>,
}

/// Handle RAII para el monitor en segundo plano de cámara y micrófono.
///
/// Escucha eventos de PipeWire en tiempo real (`Video/Source`, `Audio/Source`,
/// flujos de entrada, enlaces y clientes) y usa como respaldo el escaneo de
/// `/proc` y `/proc/asound` cuando PipeWire no está disponible o para clientes
/// directos.
pub struct MonitorPrivacidad {
    pw: pipewire::channel::Sender<OrdenPrivacidad>,
    revision_pw_pendiente: std::sync::Arc<std::sync::atomic::AtomicBool>,
    cadencia_panel: CadenciaSensores,
    sondeo: std::sync::mpsc::SyncSender<()>,
    usar_pw: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

// Los cambios del grafo PipeWire y las peticiones explícitas no pasan por este
// reloj. Solo agrupa el respaldo V4L2/ALSA que antes se pedía en cada tick de
// animación. Sin peticiones no se arma ningún temporizador periódico.
#[derive(Default)]
struct CadenciaSensores {
    ultimo: Option<std::time::Instant>,
    armado: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum PasoSensores {
    Revisar,
    Programar(std::time::Instant),
    Esperar,
}

impl CadenciaSensores {
    const INTERVALO: std::time::Duration = std::time::Duration::from_millis(250);

    fn pedir(&mut self, ahora: std::time::Instant) -> PasoSensores {
        if self.armado {
            return PasoSensores::Esperar;
        }
        if let Some(ultimo) = self.ultimo {
            let plazo = ultimo + Self::INTERVALO;
            if ahora < plazo {
                self.armado = true;
                return PasoSensores::Programar(plazo);
            }
        }
        self.registrar(ahora);
        PasoSensores::Revisar
    }

    fn registrar(&mut self, ahora: std::time::Instant) {
        self.armado = false;
        self.ultimo = Some(ahora);
    }
}

enum OrdenPrivacidad {
    Revisar,
    Parar,
}

impl MonitorPrivacidad {
    pub fn solicitar(&self) {
        if self.usar_pw.load(std::sync::atomic::Ordering::Relaxed) {
            use std::sync::atomic::Ordering;
            // Solo una orden sin procesar. El receptor libera la marca *antes*
            // de escanear, para admitir una revisión posterior si hay cambios.
            if !self.revision_pw_pendiente.swap(true, Ordering::Relaxed)
                && self.pw.send(OrdenPrivacidad::Revisar).is_err()
            {
                self.revision_pw_pendiente.store(false, Ordering::Relaxed);
            }
        } else {
            let _ = self.sondeo.try_send(());
        }
    }
}

impl Drop for MonitorPrivacidad {
    fn drop(&mut self) {
        let _ = self.pw.send(OrdenPrivacidad::Parar);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TipoSensor {
    Camara,
    Microfono,
}

fn clasificar_nodo_pw(
    media_class: Option<&str>,
    media_role: Option<&str>,
    node_name: Option<&str>,
) -> Option<TipoSensor> {
    match media_class? {
        "Video/Source" => {
            if media_role == Some("Screen")
                || node_name
                    .is_some_and(|n| n == "bookos-screencast" || n.starts_with("xdg-desktop-portal"))
            {
                None
            } else {
                Some(TipoSensor::Camara)
            }
        }
        "Audio/Source" => Some(TipoSensor::Microfono),
        "Audio/Source/Virtual" => {
            if node_name.is_some_and(|n| n.starts_with("bookos-audio-compartido")) {
                None
            } else {
                Some(TipoSensor::Microfono)
            }
        }
        _ => None,
    }
}

fn es_fuente_pantalla_pw(
    media_class: Option<&str>,
    media_role: Option<&str>,
    node_name: Option<&str>,
) -> bool {
    media_class == Some("Video/Source")
        && (media_role == Some("Screen")
            || node_name
                .is_some_and(|n| n == "bookos-screencast" || n.starts_with("xdg-desktop-portal")))
}

#[derive(Default)]
struct InfoClientePw {
    _cliente: Option<pipewire::client::Client>,
    _oyente: Option<pipewire::client::ClientListener>,
    app_name: String,
    app_id: String,
    icon_name: String,
    process_binary: String,
    pid: Option<u32>,
}

#[derive(Default)]
struct NodoPw {
    _nodo: Option<pipewire::node::Node>,
    _oyente: Option<pipewire::node::NodeListener>,
    tipo: Option<TipoSensor>,
    es_fuente_pantalla: bool,
    media_class: String,
    media_role: String,
    node_name: String,
    node_desc: String,
    client_id: Option<u32>,
    app_name: String,
    app_id: String,
    icon_name: String,
    process_binary: String,
    pid: Option<u32>,
    stream_monitor: bool,
    capture_sink: bool,
    activo: bool,
}

#[derive(Default)]
struct GrafoPrivacidad {
    clientes: std::collections::HashMap<u32, InfoClientePw>,
    nodos: std::collections::HashMap<u32, NodoPw>,
    enlaces: std::collections::HashMap<u32, (u32, u32)>,
    sinks: std::collections::HashSet<u32>,
    respaldo_camara: Vec<AppSensor>,
    respaldo_micro: bool,
}

fn es_nombre_generico(s: &str) -> bool {
    let low = s.trim().to_ascii_lowercase();
    low.is_empty()
        || matches!(
            low.as_str(),
            "webrtc voiceengine"
                | "alsa plug-in"
                | "pipewire"
                | "xdg-desktop-portal"
                | "bookos-comp"
                | "bookos-screencast"
                | "chrome_crashpad_handler"
                | "xdg-dbus-proxy"
                | "bwrap"
        )
        || low.starts_with("alsa plug-in [")
        || low.starts_with("bookos-audio-compartido")
        || low.starts_with("xdg-desktop-portal")
}

fn capitalizar(s: &str) -> String {
    let mut chars = s.trim().chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn app_id_desde_cgroup(cgroup: &str) -> Option<String> {
    let limpio = cgroup.trim();
    if let Some(rest) = limpio.strip_prefix("app-flatpak-") {
        let sin_ext = rest
            .strip_suffix(".scope")
            .or_else(|| rest.strip_suffix(".service"))
            .unwrap_or(rest);
        let id = sin_ext.rsplit_once('-').map_or(sin_ext, |(a, _)| a);
        return (!id.is_empty()).then(|| id.to_string());
    }
    if let Some(rest) = limpio.strip_prefix("flatpak-") {
        let sin_ext = rest
            .strip_suffix(".scope")
            .or_else(|| rest.strip_suffix(".service"))
            .unwrap_or(rest);
        let id = sin_ext.rsplit_once('-').map_or(sin_ext, |(a, _)| a);
        return (!id.is_empty()).then(|| id.to_string());
    }
    if let Some(rest) = limpio.strip_prefix("app-") {
        let sin_ext = rest
            .strip_suffix(".scope")
            .or_else(|| rest.strip_suffix(".service"))
            .unwrap_or(rest);
        // En systemd `app-<launch>-<nombre>-<pid>.scope` o `app-<id>-<uuid>.scope`
        let sin_cola = sin_ext.rsplit_once('-').map_or(sin_ext, |(a, _)| a);
        let sin_prefijo = sin_cola
            .strip_prefix("gnome-")
            .or_else(|| sin_cola.strip_prefix("kde-"))
            .unwrap_or(sin_cola);
        if !sin_prefijo.is_empty() && sin_prefijo != "bookos" {
            return Some(sin_prefijo.to_string());
        }
    }
    None
}

fn extraer_entre_corchetes(s: &str) -> Option<&str> {
    let ini = s.find('[')?;
    let fin = s[ini + 1..].find(']')?;
    let dentro = s[ini + 1..ini + 1 + fin].trim();
    (!dentro.is_empty()).then_some(dentro)
}

fn limpiar_app_id(raw: &str) -> String {
    raw.trim().strip_suffix(".desktop").unwrap_or(raw.trim()).to_string()
}

fn resolver_app_pw(nodo: &NodoPw, cliente: Option<&InfoClientePw>) -> Option<AppSensor> {
    if nodo.node_name.starts_with("bookos-audio-compartido")
        || nodo.node_name == "bookos-screencast"
        || nodo.node_name.starts_with("xdg-desktop-portal")
    {
        return None;
    }

    let pid = nodo.pid.or_else(|| cliente.and_then(|c| c.pid));
    let mut binario = [
        nodo.process_binary.as_str(),
        cliente.map_or("", |c| c.process_binary.as_str()),
    ]
    .into_iter()
    .find(|s| !es_nombre_generico(s))
    .unwrap_or("")
    .to_ascii_lowercase();

    let mut cgroup_id = None;
    if let Some(pid) = pid {
        if binario.is_empty()
            && let Some(bin) = crate::audio_compartir::binario_de_pid(pid)
            && !es_nombre_generico(&bin)
        {
            binario = bin;
        }
        if let Some(cg) = crate::audio_compartir::cgroup_app_de_pid(pid) {
            cgroup_id = app_id_desde_cgroup(&cg);
        }
    }
    if binario.is_empty()
        && let Some(dentro) = extraer_entre_corchetes(&nodo.app_name)
        && !es_nombre_generico(dentro)
    {
        binario = dentro.to_ascii_lowercase();
    }

    let raw_app_id = [
        nodo.app_id.as_str(),
        cliente.map_or("", |c| c.app_id.as_str()),
        cgroup_id.as_deref().unwrap_or(""),
        binario.as_str(),
    ]
    .into_iter()
    .map(limpiar_app_id)
    .find(|s| !es_nombre_generico(s))
    .unwrap_or_default();

    let icono = [
        nodo.icon_name.as_str(),
        cliente.map_or("", |c| c.icon_name.as_str()),
    ]
    .into_iter()
    .find(|s| !s.trim().is_empty())
    .unwrap_or("")
    .to_string();

    let nombre_desktop = (!raw_app_id.is_empty())
        .then(|| bookos_shell::nombre_de_app(&raw_app_id))
        .flatten()
        .or_else(|| {
            (!binario.is_empty())
                .then(|| bookos_shell::nombre_de_app(&binario))
                .flatten()
        });

    let nombre_crudo = [
        nodo.app_name.as_str(),
        cliente.map_or("", |c| c.app_name.as_str()),
        nodo.node_desc.as_str(),
    ]
    .into_iter()
    .find(|s| !es_nombre_generico(s))
    .unwrap_or("");

    let nombre = nombre_desktop
        .or_else(|| (!nombre_crudo.is_empty()).then(|| nombre_crudo.to_string()))
        .or_else(|| (!binario.is_empty()).then(|| capitalizar(&binario)))
        .or_else(|| (!raw_app_id.is_empty()).then(|| capitalizar(&raw_app_id)))?;

    Some(AppSensor {
        nombre,
        app_id: raw_app_id,
        icono,
        binario,
        pid,
    })
}

fn insertar_app_unica(lista: &mut Vec<AppSensor>, nueva: AppSensor) {
    let ya = lista.iter_mut().find(|a| {
        (!a.app_id.is_empty() && !nueva.app_id.is_empty() && a.app_id.eq_ignore_ascii_case(&nueva.app_id))
            || (!a.binario.is_empty() && !nueva.binario.is_empty() && a.binario == nueva.binario)
            || a.nombre.eq_ignore_ascii_case(&nueva.nombre)
    });
    if let Some(existente) = ya {
        if existente.app_id.is_empty() {
            existente.app_id = nueva.app_id;
        }
        if existente.icono.is_empty() {
            existente.icono = nueva.icono;
        }
        if existente.binario.is_empty() {
            existente.binario = nueva.binario;
        }
    } else {
        lista.push(nueva);
    }
}

fn alcanzables_desde(
    semillas: &[u32],
    enlaces: &std::collections::HashMap<u32, (u32, u32)>,
    sinks: &std::collections::HashSet<u32>,
    max_prof: usize,
) -> std::collections::HashSet<u32> {
    let mut visitados = std::collections::HashSet::new();
    let mut cola = std::collections::VecDeque::new();
    for &s in semillas {
        if visitados.insert(s) {
            cola.push_back((s, 0usize));
        }
    }
    let mut destino = std::collections::HashSet::new();
    while let Some((actual, prof)) = cola.pop_front() {
        if prof >= max_prof {
            continue;
        }
        for &(out_n, in_n) in enlaces.values() {
            if out_n != actual || sinks.contains(&in_n) {
                continue;
            }
            destino.insert(in_n);
            if visitados.insert(in_n) {
                cola.push_back((in_n, prof + 1));
            }
        }
    }
    destino
}

fn es_nodo_dsp_intermedio(
    id: u32,
    nodo: &NodoPw,
    enlaces: &std::collections::HashMap<u32, (u32, u32)>,
) -> bool {
    nodo.media_role == "DSP" && enlaces.values().any(|&(out_n, _)| out_n == id)
}

fn estado_sensores_pw(grafo: &GrafoPrivacidad) -> EstadoSensores {
    let semillas_camara: Vec<u32> = grafo
        .nodos
        .iter()
        .filter(|(_, n)| n.activo && n.tipo == Some(TipoSensor::Camara))
        .map(|(&id, _)| id)
        .collect();
    let semillas_micro: Vec<u32> = grafo
        .nodos
        .iter()
        .filter(|(_, n)| n.activo && n.tipo == Some(TipoSensor::Microfono))
        .map(|(&id, _)| id)
        .collect();
    let semillas_pantalla: Vec<u32> = grafo
        .nodos
        .iter()
        .filter(|(_, n)| n.es_fuente_pantalla)
        .map(|(&id, _)| id)
        .collect();

    let mut camara = !semillas_camara.is_empty();
    let mut microfono = !semillas_micro.is_empty();

    let mut apps_microfono = Vec::new();
    let alcanzados_micro = alcanzables_desde(&semillas_micro, &grafo.enlaces, &grafo.sinks, 4);
    for &id in &alcanzados_micro {
        if let Some(nodo) = grafo.nodos.get(&id)
            && nodo.activo
            && nodo.media_class == "Stream/Input/Audio"
            && !nodo.stream_monitor
            && !es_nodo_dsp_intermedio(id, nodo, &grafo.enlaces)
        {
            let cliente = nodo.client_id.and_then(|cid| grafo.clientes.get(&cid));
            if let Some(app) = resolver_app_pw(nodo, cliente) {
                insertar_app_unica(&mut apps_microfono, app);
            }
        }
    }
    if microfono && apps_microfono.is_empty() {
        for (&id, nodo) in &grafo.nodos {
            if nodo.activo
                && nodo.media_class == "Stream/Input/Audio"
                && !nodo.stream_monitor
                && !nodo.capture_sink
                && !es_nodo_dsp_intermedio(id, nodo, &grafo.enlaces)
            {
                let cliente = nodo.client_id.and_then(|cid| grafo.clientes.get(&cid));
                if let Some(app) = resolver_app_pw(nodo, cliente) {
                    insertar_app_unica(&mut apps_microfono, app);
                }
            }
        }
    }

    let alcanzados_pant = alcanzables_desde(&semillas_pantalla, &grafo.enlaces, &grafo.sinks, 2);

    let mut apps_camara = Vec::new();
    let alcanzados_cam = alcanzables_desde(&semillas_camara, &grafo.enlaces, &grafo.sinks, 4);
    for &id in &alcanzados_cam {
        if let Some(nodo) = grafo.nodos.get(&id)
            && nodo.activo
            && nodo.media_class == "Stream/Input/Video"
        {
            let cliente = nodo.client_id.and_then(|cid| grafo.clientes.get(&cid));
            if let Some(app) = resolver_app_pw(nodo, cliente) {
                insertar_app_unica(&mut apps_camara, app);
            }
        }
    }
    if camara && apps_camara.is_empty() {
        for (&id, nodo) in &grafo.nodos {
            if nodo.activo
                && nodo.media_class == "Stream/Input/Video"
                && !alcanzados_pant.contains(&id)
            {
                // Solo fallback cuando no podemos atribuir por enlaces.
                let cliente = nodo.client_id.and_then(|cid| grafo.clientes.get(&cid));
                if let Some(app) = resolver_app_pw(nodo, cliente) {
                    insertar_app_unica(&mut apps_camara, app);
                }
            }
        }
    }

    let mut apps_pantalla_pw = Vec::new();
    for &id in &alcanzados_pant {
        if let Some(nodo) = grafo.nodos.get(&id)
            && nodo.activo
            && nodo.media_class == "Stream/Input/Video"
        {
            let cliente = nodo.client_id.and_then(|cid| grafo.clientes.get(&cid));
            if let Some(app) = resolver_app_pw(nodo, cliente) {
                insertar_app_unica(&mut apps_pantalla_pw, app);
            }
        }
    }

    if !grafo.respaldo_camara.is_empty() {
        camara = true;
        for app in &grafo.respaldo_camara {
            insertar_app_unica(&mut apps_camara, app.clone());
        }
    }
    if !microfono && grafo.respaldo_micro {
        microfono = true;
    }

    EstadoSensores {
        camara,
        microfono,
        apps_camara,
        apps_microfono,
        apps_pantalla_pw,
    }
}

fn notificar_sensores(
    aviso: &smithay::reexports::calloop::channel::Sender<EstadoSensores>,
    ultimo: &mut Option<EstadoSensores>,
    estado: EstadoSensores,
) {
    let cambio = match ultimo {
        Some(prev) => *prev != estado,
        None => estado != EstadoSensores::default(),
    };
    if cambio {
        *ultimo = Some(estado.clone());
        let _ = aviso.send(estado);
    } else if ultimo.is_none() {
        *ultimo = Some(estado);
    }
}

fn actualizar_props_nodo(nodo: &mut NodoPw, props: &pipewire::spa::utils::dict::DictRef) {
    if let Some(v) = props.get("media.class") {
        nodo.media_class = v.to_string();
    }
    if let Some(v) = props.get("media.role") {
        nodo.media_role = v.to_string();
    }
    if let Some(v) = props.get("node.name") {
        nodo.node_name = v.to_string();
    }
    if let Some(v) = props.get("node.description") {
        nodo.node_desc = v.to_string();
    }
    if let Some(v) = props.get("client.id").and_then(|s| s.parse::<u32>().ok()) {
        nodo.client_id = Some(v);
    }
    if let Some(v) = props.get("application.name") {
        nodo.app_name = v.to_string();
    }
    if let Some(v) = props
        .get("application.id")
        .or_else(|| props.get("pipewire.access.portal.app_id"))
    {
        nodo.app_id = v.to_string();
    }
    if let Some(v) = props.get("application.icon-name") {
        nodo.icon_name = v.to_string();
    }
    if let Some(v) = props.get("application.process.binary") {
        nodo.process_binary = v.to_string();
    }
    if let Some(v) = props
        .get("application.process.id")
        .and_then(|s| s.parse::<u32>().ok())
    {
        nodo.pid = Some(v);
    }
    if let Some(v) = props.get("stream.monitor") {
        nodo.stream_monitor = v == "true";
    }
    if let Some(v) = props.get("stream.capture.sink") {
        nodo.capture_sink = v == "true";
    }
}

fn actualizar_props_cliente(
    cliente: &mut InfoClientePw,
    props: &pipewire::spa::utils::dict::DictRef,
) {
    if let Some(v) = props.get("application.name") {
        cliente.app_name = v.to_string();
    }
    if let Some(v) = props
        .get("application.id")
        .or_else(|| props.get("pipewire.access.portal.app_id"))
    {
        cliente.app_id = v.to_string();
    }
    if let Some(v) = props.get("application.icon-name") {
        cliente.icon_name = v.to_string();
    }
    if let Some(v) = props.get("application.process.binary") {
        cliente.process_binary = v.to_string();
    }
    if let Some(v) = props
        .get("application.process.id")
        .and_then(|s| s.parse::<u32>().ok())
    {
        cliente.pid = Some(v);
    }
}

fn bucle_privacidad_pw(
    aviso: smithay::reexports::calloop::channel::Sender<EstadoSensores>,
    receptor: pipewire::channel::Receiver<OrdenPrivacidad>,
    revision_pw_pendiente: std::sync::Arc<std::sync::atomic::AtomicBool>,
    usar_pw: std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> anyhow::Result<()> {
    use pipewire as pw;
    use std::cell::RefCell;
    use std::rc::Rc;

    pw::init();
    let bucle = pw::main_loop::MainLoopRc::new(None)?;
    let contexto = pw::context::ContextRc::new(&bucle, None)?;
    let core = contexto.connect_rc(None)?;
    let registry = core.get_registry_rc()?;

    let grafo: Rc<RefCell<GrafoPrivacidad>> = Rc::new(RefCell::new(GrafoPrivacidad::default()));
    let ultimo: Rc<RefCell<Option<EstadoSensores>>> = Rc::new(RefCell::new(None));

    let _reg_oyente = {
        let grafo_add = grafo.clone();
        let ultimo_add = ultimo.clone();
        let aviso_add = aviso.clone();
        let registry_bind = registry.clone();
        let grafo_rm = grafo.clone();
        let ultimo_rm = ultimo.clone();
        let aviso_rm = aviso.clone();
        registry
            .add_listener_local()
            .global(move |obj| {
                let Some(props) = obj.props else {
                    return;
                };
                match obj.type_ {
                    pw::types::ObjectType::Client => {
                        let mut entrada = InfoClientePw::default();
                        actualizar_props_cliente(&mut entrada, props);
                        let id = obj.id;
                        if let Ok(cli) = registry_bind.bind::<pw::client::Client, _>(obj) {
                            let grafo_cli = grafo_add.clone();
                            let ultimo_cli = ultimo_add.clone();
                            let aviso_cli = aviso_add.clone();
                            let oyente = cli
                                .add_listener_local()
                                .info(move |info| {
                                    let estado = {
                                        let mut g = grafo_cli.borrow_mut();
                                        if let (Some(c), Some(p)) =
                                            (g.clientes.get_mut(&id), info.props())
                                        {
                                            actualizar_props_cliente(c, p);
                                        }
                                        estado_sensores_pw(&g)
                                    };
                                    notificar_sensores(
                                        &aviso_cli,
                                        &mut ultimo_cli.borrow_mut(),
                                        estado,
                                    );
                                })
                                .register();
                            entrada._cliente = Some(cli);
                            entrada._oyente = Some(oyente);
                        }
                        grafo_add.borrow_mut().clientes.insert(id, entrada);
                    }
                    pw::types::ObjectType::Node => {
                        let media_class = props.get("media.class");
                        if media_class == Some("Audio/Sink") {
                            grafo_add.borrow_mut().sinks.insert(obj.id);
                            return;
                        }
                        let tipo = clasificar_nodo_pw(
                            media_class,
                            props.get("media.role"),
                            props.get("node.name"),
                        );
                        let es_fuente_pantalla = es_fuente_pantalla_pw(
                            media_class,
                            props.get("media.role"),
                            props.get("node.name"),
                        );
                        let es_stream_entrada = matches!(
                            media_class,
                            Some("Stream/Input/Audio" | "Stream/Input/Video")
                        );
                        if tipo.is_none() && !es_fuente_pantalla && !es_stream_entrada {
                            return;
                        }
                        let Ok(nodo) = registry_bind.bind::<pw::node::Node, _>(obj) else {
                            return;
                        };
                        let id = obj.id;
                        let mut entrada = NodoPw {
                            tipo,
                            es_fuente_pantalla,
                            ..Default::default()
                        };
                        actualizar_props_nodo(&mut entrada, props);

                        let grafo_info = grafo_add.clone();
                        let ultimo_info = ultimo_add.clone();
                        let aviso_info = aviso_add.clone();
                        let oyente = nodo
                            .add_listener_local()
                            .info(move |info| {
                                let activo = matches!(info.state(), pw::node::NodeState::Running);
                                let estado = {
                                    let mut g = grafo_info.borrow_mut();
                                    if let Some(e) = g.nodos.get_mut(&id) {
                                        e.activo = activo;
                                        if let Some(p) = info.props() {
                                            actualizar_props_nodo(e, p);
                                        }
                                    }
                                    estado_sensores_pw(&g)
                                };
                                notificar_sensores(
                                    &aviso_info,
                                    &mut ultimo_info.borrow_mut(),
                                    estado,
                                );
                            })
                            .register();
                        entrada._nodo = Some(nodo);
                        entrada._oyente = Some(oyente);
                        grafo_add.borrow_mut().nodos.insert(id, entrada);
                    }
                    pw::types::ObjectType::Link => {
                        if let (Some(out_n), Some(in_n)) = (
                            props.get("link.output.node").and_then(|s| s.parse::<u32>().ok()),
                            props.get("link.input.node").and_then(|s| s.parse::<u32>().ok()),
                        ) {
                            let estado = {
                                let mut g = grafo_add.borrow_mut();
                                g.enlaces.insert(obj.id, (out_n, in_n));
                                estado_sensores_pw(&g)
                            };
                            notificar_sensores(&aviso_add, &mut ultimo_add.borrow_mut(), estado);
                        }
                    }
                    _ => {}
                }
            })
            .global_remove(move |id| {
                let mut g = grafo_rm.borrow_mut();
                let cambio = g.nodos.remove(&id).is_some()
                    || g.clientes.remove(&id).is_some()
                    || g.enlaces.remove(&id).is_some()
                    || g.sinks.remove(&id);
                if cambio {
                    let estado = estado_sensores_pw(&g);
                    notificar_sensores(&aviso_rm, &mut ultimo_rm.borrow_mut(), estado);
                }
            })
            .register()
    };

    let _rx = {
        let bucle_rx = bucle.clone();
        let grafo_rx = grafo.clone();
        let ultimo_rx = ultimo.clone();
        let aviso_rx = aviso.clone();
        receptor.attach(bucle.loop_(), move |orden| match orden {
            OrdenPrivacidad::Parar => bucle_rx.quit(),
            OrdenPrivacidad::Revisar => {
                revision_pw_pendiente.store(false, std::sync::atomic::Ordering::Relaxed);
                let estado = {
                    let mut g = grafo_rx.borrow_mut();
                    g.respaldo_camara = apps_camara_proc(true);
                    g.respaldo_micro = microfono_en_uso();
                    estado_sensores_pw(&g)
                };
                notificar_sensores(&aviso_rx, &mut ultimo_rx.borrow_mut(), estado);
            }
        })
    };

    usar_pw.store(true, std::sync::atomic::Ordering::Relaxed);
    bucle.run();
    Ok(())
}

/// Arranca el monitor en segundo plano de cámara y micrófono.
pub fn arrancar_monitor_privacidad(
    aviso: smithay::reexports::calloop::channel::Sender<EstadoSensores>,
) -> Option<MonitorPrivacidad> {
    let (pw_tx, pw_rx) = pipewire::channel::channel::<OrdenPrivacidad>();
    let (sondeo_tx, sondeo_rx) = std::sync::mpsc::sync_channel::<()>(1);
    let usar_pw = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let usar_pw_hilo = usar_pw.clone();
    let revision_pw_pendiente = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let revision_hilo = revision_pw_pendiente.clone();

    match std::thread::Builder::new()
        .name("bookos-privacidad".into())
        .spawn(move || {
            if let Err(err) =
                bucle_privacidad_pw(aviso.clone(), pw_rx, revision_hilo, usar_pw_hilo.clone())
            {
                tracing::debug!("monitor de privacidad sin PipeWire, usando respaldo: {err}");
                usar_pw_hilo.store(false, std::sync::atomic::Ordering::Relaxed);
                let mut ultimo: Option<EstadoSensores> = None;
                while sondeo_rx.recv().is_ok() {
                    let apps_camara = apps_camara_proc(false);
                    let estado = EstadoSensores {
                        camara: !apps_camara.is_empty(),
                        microfono: microfono_en_uso(),
                        apps_camara,
                        apps_microfono: Vec::new(),
                        apps_pantalla_pw: Vec::new(),
                    };
                    notificar_sensores(&aviso, &mut ultimo, estado);
                }
            }
        }) {
        Ok(_) => Some(MonitorPrivacidad {
            pw: pw_tx,
            revision_pw_pendiente,
            cadencia_panel: CadenciaSensores::default(),
            sondeo: sondeo_tx,
            usar_pw,
        }),
        Err(err) => {
            tracing::warn!("no se pudo arrancar el monitor de privacidad: {err}");
            None
        }
    }
}

/// Resumen ligero de una emisión de pantalla/ventana para construir la tarjeta de privacidad.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmisionResumen {
    pub sesion: u32,
    pub app: String,
    pub app_id: String,
    pub es_ventana: bool,
}

fn clave_fusion(uso: &bookos_shell::UsoPrivacidad) -> String {
    if !uso.app_id.is_empty() {
        uso.app_id.to_ascii_lowercase()
    } else {
        uso.nombre.to_ascii_lowercase()
    }
}

fn fusionar_uso(lista: &mut Vec<bookos_shell::UsoPrivacidad>, nuevo: bookos_shell::UsoPrivacidad) {
    let clave = clave_fusion(&nuevo);
    if let Some(existente) = lista.iter_mut().find(|u| {
        clave_fusion(u) == clave
            && (u.sesion_pantalla.is_none() || nuevo.sesion_pantalla.is_none())
    }) {
        existente.microfono |= nuevo.microfono;
        existente.camara |= nuevo.camara;
        existente.pantalla |= nuevo.pantalla;
        if existente.detalle_pantalla.is_none() {
            existente.detalle_pantalla = nuevo.detalle_pantalla;
        }
        if existente.sesion_pantalla.is_none() {
            existente.sesion_pantalla = nuevo.sesion_pantalla;
        }
        existente.grabacion_local |= nuevo.grabacion_local;
        if existente.app_id.is_empty() {
            existente.app_id = nuevo.app_id;
        }
        if existente.icono.is_empty() {
            existente.icono = nuevo.icono;
        }
    } else {
        lista.push(nuevo);
    }
}

/// Construye la lista ordenada de aplicaciones activas que verá la tarjeta de privacidad.
pub fn componer_usos_privacidad(
    privacidad: bookos_shell::Privacidad,
    sensores: &EstadoSensores,
    emisiones: &[EmisionResumen],
    grabando_pantalla: bool,
) -> Vec<bookos_shell::UsoPrivacidad> {
    let mut salida: Vec<bookos_shell::UsoPrivacidad> = Vec::new();
    let mut mic_absorbido_por_grabacion = false;

    for e in emisiones {
        let mut app_id = limpiar_app_id(&e.app_id);
        let mut nombre = e.app.clone();
        let mut icono = String::new();
        let nombre_generico =
            es_nombre_generico(&nombre) || nombre == bookos_shell::t("Una aplicación", "An app");
        if (app_id.is_empty() || nombre_generico)
            && let Some(pw_app) = sensores.apps_pantalla_pw.first()
        {
            if app_id.is_empty() {
                app_id = pw_app.app_id.clone();
            }
            if nombre_generico {
                nombre = pw_app.nombre.clone();
            }
            icono = pw_app.icono.clone();
        }
        if !app_id.is_empty()
            && (es_nombre_generico(&nombre) || nombre == bookos_shell::t("Una aplicación", "An app"))
            && let Some(n) = bookos_shell::nombre_de_app(&app_id)
        {
            nombre = n;
        }
        if nombre.trim().is_empty() {
            nombre = bookos_shell::t("Una aplicación", "An app").into();
        }
        let detalle = if e.es_ventana {
            bookos_shell::t("Compartiendo ventana", "Sharing window")
        } else {
            bookos_shell::t("Compartiendo pantalla", "Sharing screen")
        };
        fusionar_uso(
            &mut salida,
            bookos_shell::UsoPrivacidad {
                nombre,
                app_id,
                icono,
                microfono: false,
                camara: false,
                pantalla: true,
                detalle_pantalla: Some(detalle.into()),
                sesion_pantalla: Some(e.sesion),
                grabacion_local: false,
            },
        );
    }

    if grabando_pantalla {
        let usa_mic = sensores.apps_microfono.iter().any(|a| {
            a.binario == "wf-recorder"
                || a.app_id.eq_ignore_ascii_case("wf-recorder")
                || a.nombre.eq_ignore_ascii_case("wf-recorder")
        });
        mic_absorbido_por_grabacion = usa_mic;
        fusionar_uso(
            &mut salida,
            bookos_shell::UsoPrivacidad {
                nombre: bookos_shell::t("Grabación de pantalla", "Screen recording").into(),
                app_id: String::new(),
                icono: String::new(),
                microfono: usa_mic,
                camara: false,
                pantalla: true,
                detalle_pantalla: Some(
                    bookos_shell::t("Grabando pantalla", "Recording screen").into(),
                ),
                sesion_pantalla: None,
                grabacion_local: true,
            },
        );
    }

    for a in &sensores.apps_camara {
        fusionar_uso(
            &mut salida,
            bookos_shell::UsoPrivacidad {
                nombre: a.nombre.clone(),
                app_id: if a.app_id.is_empty() {
                    a.binario.clone()
                } else {
                    a.app_id.clone()
                },
                icono: a.icono.clone(),
                microfono: false,
                camara: true,
                pantalla: false,
                detalle_pantalla: None,
                sesion_pantalla: None,
                grabacion_local: false,
            },
        );
    }

    for a in &sensores.apps_microfono {
        if mic_absorbido_por_grabacion
            && (a.binario == "wf-recorder"
                || a.app_id.eq_ignore_ascii_case("wf-recorder")
                || a.nombre.eq_ignore_ascii_case("wf-recorder"))
        {
            continue;
        }
        fusionar_uso(
            &mut salida,
            bookos_shell::UsoPrivacidad {
                nombre: a.nombre.clone(),
                app_id: if a.app_id.is_empty() {
                    a.binario.clone()
                } else {
                    a.app_id.clone()
                },
                icono: a.icono.clone(),
                microfono: true,
                camara: false,
                pantalla: false,
                detalle_pantalla: None,
                sesion_pantalla: None,
                grabacion_local: false,
            },
        );
    }

    let falta_mic = privacidad.microfono && !salida.iter().any(|u| u.microfono);
    let falta_cam = privacidad.camara && !salida.iter().any(|u| u.camara);
    let falta_pant = privacidad.pantalla && !salida.iter().any(|u| u.pantalla);
    if falta_mic || falta_cam || falta_pant {
        salida.push(bookos_shell::UsoPrivacidad {
            nombre: bookos_shell::t("Aplicación en segundo plano", "Background app").into(),
            app_id: String::new(),
            icono: String::new(),
            microfono: falta_mic,
            camara: falta_cam,
            pantalla: falta_pant,
            detalle_pantalla: None,
            sesion_pantalla: None,
            grabacion_local: false,
        });
    }

    salida.sort_by(|a, b| {
        (!a.pantalla)
            .cmp(&!b.pantalla)
            .then_with(|| (!a.camara).cmp(&!b.camara))
            .then_with(|| (!a.microfono).cmp(&!b.microfono))
            .then_with(|| a.nombre.to_lowercase().cmp(&b.nombre.to_lowercase()))
    });
    salida
}

fn resumen_emisiones(state: &BookosComp) -> Vec<EmisionResumen> {
    state
        .emisiones
        .activas()
        .iter()
        .map(|e| EmisionResumen {
            sesion: e.sesion,
            app: e.app.clone(),
            app_id: e.app_id.clone(),
            es_ventana: matches!(e.objetivo, crate::emision::ObjetivoEmision::Ventana { .. }),
        })
        .collect()
}

fn aplicar_privacidad(state: &mut BookosComp, nuevo: bookos_shell::Privacidad) {
    let emisiones = resumen_emisiones(state);
    let grabando = state.grabacion_activa.is_some();
    let usos = componer_usos_privacidad(nuevo, &state.privacidad_sensores, &emisiones, grabando);
    if nuevo != state.privacidad || usos != state.privacidad_usos {
        state.privacidad = nuevo;
        state.privacidad_usos = usos.clone();
        if let Some(shell) = state.shell.as_mut()
            && shell.poner_privacidad(nuevo, usos)
        {
            state.needs_redraw = true;
        }
    }
}

/// Recibe desde el hilo de privacidad el estado de cámara, micrófono y sus aplicaciones.
pub fn aplicar_privacidad_sensores(state: &mut BookosComp, sensores: EstadoSensores) {
    state.privacidad_sensores = sensores;
    let nuevo = bookos_shell::Privacidad {
        microfono: state.privacidad_sensores.microfono,
        camara: state.privacidad_sensores.camara,
        pantalla: state.emisiones.hay() || state.grabacion_activa.is_some(),
    };
    aplicar_privacidad(state, nuevo);
}

/// Actualiza los puntos de privacidad en el panel.
///
/// La compartición y grabación de pantalla se aplican al instante en memoria y
/// la comprobación de cámara y micrófono se delega al monitor en segundo plano
/// sin bloquear el bucle del compositor.
// añadido en la 0.2.4
pub fn actualizar_privacidad(state: &mut BookosComp) {
    actualizar_privacidad_en_memoria(state);
    if let Some(monitor) = state.privacidad_monitor.as_ref() {
        monitor.solicitar();
    }
}

fn actualizar_privacidad_en_memoria(state: &mut BookosComp) {
    let nuevo = bookos_shell::Privacidad {
        microfono: state.privacidad.microfono,
        camara: state.privacidad.camara,
        pantalla: state.emisiones.hay() || state.grabacion_activa.is_some(),
    };
    aplicar_privacidad(state, nuevo);
}

// No descarta el último tick de una ráfaga: el usuario puede haber abierto la
// cámara justo después de la última revisión aunque la animación ya termine.
fn revisar_sensores_del_panel(state: &mut BookosComp) {
    let Some(monitor) = state.privacidad_monitor.as_mut() else {
        return;
    };
    match monitor.cadencia_panel.pedir(std::time::Instant::now()) {
        PasoSensores::Revisar => monitor.solicitar(),
        PasoSensores::Esperar => {}
        PasoSensores::Programar(plazo) => {
            let resultado = state.loop_handle.insert_source(
                Timer::from_deadline(plazo),
                |_, _, state| {
                    if let Some(monitor) = state.privacidad_monitor.as_mut() {
                        monitor.cadencia_panel.registrar(std::time::Instant::now());
                        monitor.solicitar();
                    }
                    TimeoutAction::Drop
                },
            );
            if resultado.is_err() {
                // Si falla el temporizador, favorecer el aviso de privacidad.
                monitor.cadencia_panel.registrar(std::time::Instant::now());
                monitor.solicitar();
            }
        }
    }
}

fn app_camara_de_pid(pid: u32, comm: &str) -> AppSensor {
    let mut binario = crate::audio_compartir::binario_de_pid(pid).unwrap_or_default();
    if binario.is_empty() || es_nombre_generico(&binario) {
        binario = comm.trim().to_ascii_lowercase();
    }
    let cgroup_id = crate::audio_compartir::cgroup_app_de_pid(pid)
        .and_then(|cg| app_id_desde_cgroup(&cg));
    let app_id = cgroup_id
        .or_else(|| (!es_nombre_generico(&binario)).then(|| binario.clone()))
        .unwrap_or_default();
    let nombre = (!app_id.is_empty())
        .then(|| bookos_shell::nombre_de_app(&app_id))
        .flatten()
        .or_else(|| {
            (!binario.is_empty())
                .then(|| bookos_shell::nombre_de_app(&binario))
                .flatten()
        })
        .unwrap_or_else(|| {
            if !app_id.is_empty() {
                capitalizar(&app_id)
            } else {
                capitalizar(comm)
            }
        });
    AppSensor {
        nombre,
        app_id,
        icono: String::new(),
        binario,
        pid: Some(pid),
    }
}

// añadido en la 0.2.4
fn apps_camara_proc(ignorar_pipewire: bool) -> Vec<AppSensor> {
    let mut apps = Vec::new();
    let Ok(proc_dir) = std::fs::read_dir("/proc") else {
        return apps;
    };
    for entry in proc_dir.flatten() {
        let nombre = entry.file_name();
        let Some(pid) = nombre.to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        // Los gestores de sesión/dispositivos (WirePlumber, v4l2-relayd, udev)
        // mantienen abiertos nodos `/dev/video*` para vigilar eventos aunque
        // ninguna aplicación esté grabando.
        let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        let comm = comm.trim();
        if !comm.is_empty() && es_daemon_camara(comm, ignorar_pipewire) {
            continue;
        }
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            if let Ok(destino) = std::fs::read_link(fd.path())
                && destino
                    .to_str()
                    .is_some_and(|p| p.starts_with("/dev/video"))
                && fd_abre_para_captura(&entry.path(), &fd.file_name())
            {
                insertar_app_unica(&mut apps, app_camara_de_pid(pid, comm));
                break;
            }
        }
    }
    apps
}

fn es_daemon_camara(comm: &str, ignorar_pipewire: bool) -> bool {
    matches!(
        comm,
        "wireplumber" | "v4l2-relayd" | "systemd-udevd" | "udevd"
    ) || comm.starts_with("pipewire-media")
        || (ignorar_pipewire && comm == "pipewire")
}

/// Programa el precalentado de catálogos e iconos en segundo plano tras arrancar
/// la sesión para que la primera apertura de tarjetas pesadas entre en 1 frame.
pub fn programar_precalentado(state: &mut BookosComp) {
    if state.modo.kiosko() {
        return;
    }
    let _ = state.loop_handle.insert_source(
        Timer::from_duration(std::time::Duration::from_millis(400)),
        |_, _, _| {
            let _ = std::thread::Builder::new()
                .name("bookos-precalentar".into())
                .spawn(bookos_shell::precalentar);
            TimeoutAction::Drop
        },
    );
}

/// Comprueba si el descriptor está abierto con escritura (`O_WRONLY` o `O_RDWR`).
/// Consultar capacidades o suscribirse a eventos V4L2 solo requiere `O_RDONLY`,
/// mientras que la captura real (`VIDIOC_REQBUFS` / `VIDIOC_STREAMON`) abre en
/// lectura/escritura.
fn fd_abre_para_captura(proc_path: &std::path::Path, fd_name: &std::ffi::OsStr) -> bool {
    let Ok(info) = std::fs::read_to_string(proc_path.join("fdinfo").join(fd_name)) else {
        return false;
    };
    flags_son_captura(&info)
}

fn flags_son_captura(fdinfo: &str) -> bool {
    for linea in fdinfo.lines() {
        if let Some(valor) = linea.strip_prefix("flags:")
            && let Ok(flags) = u32::from_str_radix(valor.trim(), 8)
        {
            return (flags & 0o3) != 0;
        }
    }
    false
}

// añadido en la 0.2.4
fn microfono_en_uso() -> bool {
    let Ok(audio) = std::fs::read_dir("/proc/asound") else {
        return false;
    };
    for card in audio.flatten() {
        let nombre = card.file_name();
        if !nombre.to_str().is_some_and(|s| s.starts_with("card")) {
            continue;
        }
        let Ok(pcms) = std::fs::read_dir(card.path()) else {
            continue;
        };
        for pcm in pcms.flatten() {
            let pnombre = pcm.file_name();
            if !pnombre
                .to_str()
                .is_some_and(|s| s.starts_with("pcm") && s.ends_with('c'))
            {
                continue;
            }
            if let Ok(sub) = std::fs::read_to_string(pcm.path().join("sub0/status"))
                && sub.contains("RUNNING")
            {
                return true;
            }
        }
    }
    false
}

/// El identificador estable de cada zona de cristal.
///
/// Tiene que ser el mismo de un frame al siguiente o el damage tracker cree que
/// cada frame trae elementos nuevos y repinta la pantalla entera.
// 0.1.0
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
    use smithay::backend::renderer::element::Element;
    for textura in texturas {
        // modificado en la 0.2.4 -- lo del bloqueo se estira y se recorta en la GPU
        elementos.push(match textura.recorte {
            None => OverlayElement::Memory(textura.textura),
            Some(r) => {
                let geom = textura.textura.geometry(Scale::from(r.escala));
                let estirada = RescaleRenderElement::from_element(
                    textura.textura,
                    geom.loc,
                    Scale::from((
                        f64::from(r.destino.size.w) / f64::from(geom.size.w.max(1)),
                        f64::from(r.destino.size.h) / f64::from(geom.size.h.max(1)),
                    )),
                );
                match state.esquinas.as_ref() {
                    Some(esquinas) => {
                        OverlayElement::Redondeada(crate::esquinas::Redondeada::barra(
                            estirada, esquinas, r.rect, r.radio, r.escala,
                        ))
                    }
                    None => OverlayElement::MemoriaEscalada(estirada),
                }
            }
        });
        if let Some(cristal) = state.cristal.as_ref() {
            for zona in textura.cristal.into_iter().flatten() {
                emitir_desenfoque(
                    elementos,
                    zona.id,
                    combinar_commits_cristal(state.cristal_commit, zona.commit),
                    cristal,
                    state.fondo.as_ref(),
                    (0, 0).into(),
                    pantalla,
                    zona.rect,
                    zona.radio,
                    crate::desenfoque::FUERZA_CRISTAL,
                    zona.alfa,
                    zona.perfil,
                );
            }
        }
    }
}

fn combinar_commits_cristal(
    fondo: smithay::backend::renderer::utils::CommitCounter,
    forma: smithay::backend::renderer::utils::CommitCounter,
) -> smithay::backend::renderer::utils::CommitCounter {
    let cero = Some(smithay::backend::renderer::utils::CommitCounter::default());
    // Ambos contadores solo avanzan: la suma conserva los cambios de fondo y
    // contorno sin forzar daño cuando se vuelve a construir la misma escena.
    fondo
        .distance(cero)
        .expect("el contador parte de cero")
        .wrapping_add(forma.distance(cero).expect("el contador parte de cero"))
        .into()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emitir_desenfoque(
    elementos: &mut Vec<OverlayElement>,
    id: smithay::backend::renderer::element::Id,
    commit: smithay::backend::renderer::utils::CommitCounter,
    cristal: &std::rc::Rc<std::cell::RefCell<crate::desenfoque::Cristal>>,
    fondo: Option<&crate::fondo::Fondo>,
    origen_pantalla: Point<i32, smithay::utils::Physical>,
    pantalla: (i32, i32),
    rect: Rectangle<i32, smithay::utils::Physical>,
    radio: f32,
    fuerza: f32,
    alfa: f32,
    perfil: crate::desenfoque::PerfilCristal,
) {
    if alfa <= 0.001 || rect.size.w <= 0 || rect.size.h <= 0 {
        return;
    }
    let Some(fondo) = fondo else {
        return;
    };
    let encuadre = fondo.encuadre(pantalla);
    if !encuadre.tiene_imagen_detras(crate::fondo::Trozo {
        x: (rect.loc.x - origen_pantalla.x) as f64 / pantalla.0.max(1) as f64,
        y: (rect.loc.y - origen_pantalla.y) as f64 / pantalla.1.max(1) as f64,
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
            perfil,
        )
        .con_fundido(fuerza),
    ));
}

/// A cuántos puntos por pulgada se ve un escritorio del tamaño correcto.
///
/// No son los 96 de la convención de X11, y por eso hay una constante y no una
/// división directa: 96 sale de los monitores CRT de los noventa y en un panel
/// moderno da escalas disparatadas. Esta pantalla —2880×1800 en 300×190 mm, o
/// sea 242 DPI— pide un 175 %, que es lo que se acaba eligiendo a mano en
/// cualquier escritorio; 242/1,75 = 138, de ahí el número.
///
/// Comprobado contra los casos que importan, y sale lo que la gente elige:
/// 1080p en 15,6" → 1,0; 1440p en 27" → 1,0; 4K en 27" → 1,25; 4K en 15,6" → 2,0.
const DPI_OBJETIVO: f64 = 138.0;

/// La escala que le toca a una pantalla por su tamaño físico.
///
/// Devuelve 1,0 cuando el monitor no dice cuánto mide —muchos proyectores y
/// algunas KVM mandan 0×0— porque inventar una escala a partir de un dato que
/// no existe es peor que quedarse en la que siempre funciona.
/// Sirve las copias de pantalla pendientes de esta salida y, si hay alguna
/// sesión compartiendo esta pantalla, le manda su fotograma.
///
/// Los dos consumidores salen del **mismo** composite: `zwlr_screencopy` y el
/// portal de PipeWire piden lo mismo —la salida entera, ya compuesta— y hacerlo
/// dos veces era pagar dos veces por el mismo píxel.
///
/// ## Se compone aparte, no se lee del fotograma que se acaba de enseñar
///
/// Lo primero que probé fue leer directamente del framebuffer recién dibujado,
/// que es lo barato: la imagen ya está en la GPU. **No vale.** `copy_framebuffer`
/// deja el contexto donde quiere —Smithay lo avisa: «may change or invalidate
/// the current bind»—, y medido, cada captura tumbaba la superficie EGL del
/// backend anidado: `BAD_SURFACE` en `eglSwapBuffers` y el contexto perdido,
/// una vez por captura y de forma reproducible. El compositor se recuperaba,
/// pero perdiendo un fotograma cada vez.
///
/// Así que la captura compone la escena **otra vez**, en su propio buffer, y se
/// hace después de presentar. Cuesta un segundo composite por captura: para una
/// captura de pantalla no se nota, y para compartir pantalla es el doble de
/// trabajo de composición, que se podrá quitar cuando la copia salga por dmabuf
/// en vez de por memoria compartida. A cambio, el camino es **el mismo en los
/// dos backends** y no toca nada de lo que hay dibujando.
// 0.1.0
pub fn servir_capturas(state: &mut BookosComp, renderer: &mut GlesRenderer, output: &Output) {
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::{ExportMem, Offscreen};

    crate::portal::purgar_emisiones_muertas(state);
    // Las peticiones pueden haberse concedido antes del bloqueo. Comprobar
    // de nuevo al servir, antes de componer o exportar píxeles de la sesión.
    if !state.shell.as_ref().is_some_and(|shell| !shell.esta_bloqueado()) {
        for pendiente in state.capturas_pantalla.drain(..) {
            pendiente.frame.failed();
        }
        return;
    }

    // Solo las de esta salida; las de otra esperan a que le toque dibujar.
    let mias: Vec<usize> = state
        .capturas_pantalla
        .iter()
        .enumerate()
        .filter(|(_, p)| p.output == *output)
        .map(|(i, _)| i)
        .collect();
    let ahora = std::time::Instant::now();
    let es_principal = output.current_location() == (0, 0).into();
    let emisiones = state.emisiones.tocan(output, ahora);
    let emisiones_ventanas = state.emisiones.tocan_ventanas(
        output,
        es_principal,
        &state.space,
        state.pointer_location,
        ahora,
    );
    if mias.is_empty() && emisiones.is_empty() && emisiones_ventanas.is_empty() {
        return;
    }

    if !mias.is_empty() || !emisiones.is_empty() {
        let tamano = crate::captura::tamano_de(output);
        state.ocultar_pill_grabacion = true;
        let ocultar_cursor =
            emisiones.is_empty() && state.grabacion_activa.as_ref().is_some_and(|g| !g.con_cursor);
        let elementos = if ocultar_cursor {
            let cursor = std::mem::replace(
                &mut state.cursor_status,
                smithay::input::pointer::CursorImageStatus::Hidden,
            );
            let elementos = escena(state, renderer, output);
            state.cursor_status = cursor;
            elementos
        } else {
            escena(state, renderer, output)
        };
        state.ocultar_pill_grabacion = false;
        // La escena es global, pero el buffer que se entrega solo representa
        // esta salida. Aplicar el mismo traslado que la presentación en KMS.
        use smithay::backend::renderer::element::utils::{Relocate, RelocateRenderElement};
        let origen: Point<i32, smithay::utils::Physical> = output.current_location().to_f64()
            .to_physical_precise_round(output.current_scale().fractional_scale());
        let elementos: Vec<_> = elementos.into_iter().map(|el| {
            RelocateRenderElement::from_element(el, (-origen.x, -origen.y), Relocate::Relative)
        }).collect();

        // añadido en la 0.2.3 -- las copias por dmabuf se componen directamente en
        // el buffer del cliente: sin buffer intermedio y sin pasar por la CPU, que
        // era lo que dejaba el escritorio en 3–5 fps mientras alguien grababa.
        for i in mias.iter().rev().copied() {
            let Ok(dmabuf) =
                smithay::wayland::dmabuf::get_dmabuf(&state.capturas_pantalla[i].buffer)
            else {
                continue;
            };
            let mut dmabuf = dmabuf.clone();
            let pendiente = state.capturas_pantalla.remove(i);
            let compuesto = match smithay::backend::renderer::Bind::bind(renderer, &mut dmabuf) {
                // Con `Transform::Normal` y no la de la salida: en anidado la salida
                // va en `Flipped180` y la copia saldría cabeza abajo, y `YInvert`
                // con dmabuf lo rechaza wf-recorder («Y_INVERT not supported with
                // dmabuf»). Normal deja las filas de arriba abajo en los dos backends.
                Ok(mut fb) => OutputDamageTracker::new(
                    tamano
                        .to_logical(1, smithay::utils::Transform::Normal)
                        .to_physical(1),
                    output.current_scale().fractional_scale(),
                    smithay::utils::Transform::Normal,
                )
                .render_output(renderer, &mut fb, 0, &elementos, [0.05, 0.05, 0.06, 1.0])
                .map(|r| r.sync)
                .map_err(|err| format!("{err:?}")),
                Err(err) => Err(err.to_string()),
            };
            match compuesto {
                // Hay que esperar a la GPU antes de decir `ready`: el cliente lee el
                // buffer en cuanto llega el evento.
                Ok(sync) => match sync.wait() {
                    Ok(()) => crate::captura::contestar(&pendiente, pendiente.region.size),
                    Err(err) => {
                        tracing::warn!("la copia por dmabuf no terminó: {err:?}");
                        pendiente.frame.failed();
                    }
                },
                Err(err) => {
                    tracing::warn!("no se pudo componer en el dmabuf de la captura: {err}");
                    pendiente.frame.failed();
                }
            }
        }
        let mias: Vec<usize> = state
            .capturas_pantalla
            .iter()
            .enumerate()
            .filter(|(_, p)| p.output == *output)
            .map(|(i, _)| i)
            .collect();
        if !mias.is_empty() || !emisiones.is_empty() {
            let mut destino = match Offscreen::<
                smithay::backend::renderer::gles::GlesRenderbuffer,
            >::create_buffer(
                renderer,
                smithay::backend::allocator::Fourcc::Abgr8888,
                tamano,
            ) {
                Ok(b) => b,
                Err(err) => {
                    tracing::warn!("no se pudo crear el buffer de la captura: {err}");
                    fallar(state, &mias);
                    return;
                }
            };
            // El buffer donde se compone va en `Abgr8888` —es el formato natural del
            // renderizador—; la conversión al que espera el cliente la hace
            // `copy_framebuffer` al leerlo.

            let mut seguimiento = OutputDamageTracker::from_output(output);
            let mut framebuffer = match smithay::backend::renderer::Bind::bind(renderer, &mut destino)
            {
                Ok(fb) => fb,
                Err(err) => {
                    tracing::warn!("no se pudo apuntar a la captura: {err}");
                    fallar(state, &mias);
                    return;
                }
            };
            // `age = 0` es un redibujo completo, que es justo lo que hace falta: el
            // buffer es nuevo y no tiene nada de antes que reaprovechar.
            if let Err(err) = seguimiento.render_output(
                renderer,
                &mut framebuffer,
                0,
                &elementos,
                [0.05, 0.05, 0.06, 1.0],
            ) {
                tracing::warn!("no se pudo componer la captura: {err:?}");
                drop(framebuffer);
                fallar(state, &mias);
                return;
            }

            // De atrás hacia delante para que quitarlas no mueva los índices que
            // quedan por mirar.
            // Píxeles e inversión vertical, o `None` si la copia falló.
            type Resultado = (crate::captura::Pendiente, Option<(Vec<u8>, bool)>);
            let mut resultados: Vec<Resultado> = Vec::new();
            for i in mias.into_iter().rev() {
                let pendiente = state.capturas_pantalla.remove(i);
                let mapeo = match renderer.copy_framebuffer(
                    &framebuffer,
                    crate::captura::region_gl(
                        pendiente.region,
                        tamano.h,
                        crate::captura::hay_que_voltear(&pendiente.output),
                    ),
                    // **`Xrgb8888`, que es lo que se le anunció al cliente.** Los
                    // nombres de fourcc describen el entero de 32 bits, así que en
                    // little-endian `Xrgb8888` son los bytes B,G,R,X y `Abgr8888` son
                    // R,G,B,A. Pedir aquí el segundo mientras el protocolo anuncia el
                    // primero saca la captura con el rojo y el azul cambiados: medido,
                    // el fondo `Light/blue.png` es (61,172,200) y salía (200,172,61).
                    smithay::backend::allocator::Fourcc::Xrgb8888,
                ) {
                    Ok(m) => m,
                    Err(err) => {
                        tracing::warn!("no se pudo leer la captura: {err}");
                        resultados.push((pendiente, None));
                        continue;
                    }
                };
                // Del `Transform` de la salida y no de `TextureMapping::flipped`, que es
                // una constante: ver `crate::captura::hay_que_voltear`.
                let invertida = crate::captura::hay_que_voltear(&pendiente.output);
                match renderer.map_texture(&mapeo) {
                    // Se copia a un `Vec` en vez de usar el préstamo: el mapeo toma
                    // prestado el renderizador y `volcar` no lo necesita, pero
                    // mantenerlo vivo obligaría a soltar el framebuffer antes de tiempo.
                    Ok(pixeles) => {
                        resultados.push((pendiente, Some((pixeles.to_vec(), invertida))))
                    }
                    Err(err) => {
                        tracing::warn!("no se pudo mapear la captura: {err}");
                        resultados.push((pendiente, None));
                    }
                }
            }
            // La emisión lee la salida entera de una vez: el consumidor negoció ese
            // tamaño y no hay recorte que valga.
            if !emisiones.is_empty() {
                match renderer.copy_framebuffer(
                    &framebuffer,
                    Rectangle::from_size(tamano),
                    smithay::backend::allocator::Fourcc::Xrgb8888,
                ) {
                    Ok(mapeo) => {
                        let invertida = crate::captura::hay_que_voltear(output);
                        match renderer.map_texture(&mapeo) {
                            // Aquí sí se pasa el préstamo en vez de copiar a un `Vec`
                            // como hace el bucle de arriba: `emitir` copia a su propio
                            // buffer reciclado y no vuelve a tocar el renderizador.
                            Ok(pixeles) => {
                                // De atrás hacia delante: una emisión puede caerse si
                                // la salida cambió de tamaño, y eso movería los índices
                                // que quedan por mirar.
                                for i in emisiones.into_iter().rev() {
                                    if let Some(ruta) =
                                        state.emisiones.emitir(i, pixeles, tamano, invertida, ahora)
                                    {
                                        crate::portal::sesion_cerrada(
                                            state.bus_portal.as_ref(),
                                            &ruta,
                                        );
                                    }
                                }
                            }
                            Err(err) => {
                                tracing::warn!("no se pudo mapear el fotograma a compartir: {err}")
                            }
                        }
                    }
                    Err(err) => tracing::warn!("no se pudo leer el fotograma a compartir: {err}"),
                }
            }
            drop(framebuffer);

            for (pendiente, datos) in resultados {
                match datos {
                    Some((pixeles, invertida)) => {
                        if crate::captura::volcar(&pendiente, &pixeles, invertida) {
                            crate::captura::contestar(&pendiente, pendiente.region.size);
                        }
                    }
                    None => pendiente.frame.failed(),
                }
            }
        }
    }

    for i in emisiones_ventanas.into_iter().rev() {
        let Some(window) = state.emisiones.ventana_en(i) else {
            continue;
        };
        capturar_ventana_offscreen(state, renderer, output, &window, i, ahora);
    }
}

fn capturar_ventana_offscreen(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    output: &Output,
    window: &smithay::desktop::Window,
    indice: usize,
    ahora: std::time::Instant,
) {
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::element::AsRenderElements;
    use smithay::backend::renderer::element::surface::WaylandSurfaceRenderElement;
    use smithay::backend::renderer::{Bind, ExportMem, Offscreen};
    use smithay::utils::{Buffer as BufferCoord, IsAlive, Physical, Scale, Size, Transform};

    if !window.alive() {
        return;
    }
    let geo = window.geometry();
    if geo.size.w <= 0 || geo.size.h <= 0 {
        return;
    }
    let scale = crate::emision::escala_ventana(geo.size, output.current_scale().fractional_scale());
    let tam_fisico: Size<i32, Physical> = (
        ((geo.size.w as f64 * scale).round() as i32).max(2),
        ((geo.size.h as f64 * scale).round() as i32).max(2),
    )
        .into();
    let tam_buf: Size<i32, BufferCoord> = (tam_fisico.w, tam_fisico.h).into();

    let mut elementos: Vec<OverlayElement> = Vec::new();
    if !state.cursor_oculto_por_toque
        && let Some(win_geo) = state.space.element_geometry(window)
    {
        let p = state.pointer_location;
        if p.x >= win_geo.loc.x as f64
            && p.y >= win_geo.loc.y as f64
            && p.x < (win_geo.loc.x + win_geo.size.w) as f64
            && p.y < (win_geo.loc.y + win_geo.size.h) as f64
        {
            let cursor_en = ((p.x - win_geo.loc.x as f64) * scale, (p.y - win_geo.loc.y as f64) * scale).into();
            elementos.extend(crate::cursor::elements(
                renderer,
                &state.cursor_status,
                state.cursor_theme.as_ref(),
                cursor_en,
                scale,
                state.agitar_cursor.escala(),
            ));
        }
    }

    let origen = (
        -(geo.loc.x as f64 * scale).round() as i32,
        -(geo.loc.y as f64 * scale).round() as i32,
    );
    let superficies: Vec<WaylandSurfaceRenderElement<GlesRenderer>> =
        window.render_elements(renderer, origen.into(), Scale::from(scale), 1.0);
    elementos.extend(superficies.into_iter().map(OverlayElement::Surface));

    let Ok(mut destino) = Offscreen::<smithay::backend::renderer::gles::GlesRenderbuffer>::create_buffer(
        renderer,
        smithay::backend::allocator::Fourcc::Abgr8888,
        tam_buf,
    )
    .inspect_err(|err| tracing::warn!("no se pudo crear buffer offscreen de ventana: {err}"))
    else {
        return;
    };

    let Ok(mut fb) = renderer
        .bind(&mut destino)
        .inspect_err(|err| tracing::warn!("no se pudo enlazar buffer offscreen de ventana: {err}"))
    else {
        return;
    };

    let mut tracker = OutputDamageTracker::new(tam_fisico, scale, Transform::Normal);
    if let Err(err) = tracker.render_output(renderer, &mut fb, 0, &elementos, [0.05, 0.05, 0.06, 1.0]) {
        tracing::warn!("no se pudo componer la ventana compartida: {err:?}");
        return;
    }

    let Ok(mapeo) = renderer
        .copy_framebuffer(
            &fb,
            Rectangle::from_size(tam_buf),
            smithay::backend::allocator::Fourcc::Xrgb8888,
        )
        .inspect_err(|err| tracing::warn!("no se pudo leer la ventana compartida: {err}"))
    else {
        return;
    };

    if let Ok(pixeles) = renderer
        .map_texture(&mapeo)
        .inspect_err(|err| tracing::warn!("no se pudo mapear la ventana compartida: {err}"))
    {
        state.emisiones.emitir_ventana(indice, pixeles, tam_buf, ahora);
    }
}

/// Hace la captura que pidió la capa del escritorio: compone, recorta, guarda
/// el PNG y avisa.
///
/// Va por el mismo camino que las de `zwlr_screencopy` —componer aparte en su
/// propio buffer— y por el mismo motivo, que está explicado en
/// [`servir_capturas`]: leer del framebuffer que se está enseñando tumba la
/// superficie EGL.
///
/// Solo la salida principal: la capa se dibuja ahí y sus coordenadas son las de
/// esa pantalla. Capturar una secundaria pide elegirla primero, y eso es otra
/// tanda.
// modified 0.1.1 -- destino Color para el cuentagotas, sin el cursor en la escena
// modificado en la 0.2.0 -- destino Lupa, y la lupa fuera de la escena de ambos
pub(super) fn servir_captura_propia_con_escena(
    state: &mut BookosComp,
    renderer: &mut GlesRenderer,
    output: &Output,
    preparar: impl FnOnce(&mut GlesRenderer, &mut [OverlayElement]),
) {
    use smithay::backend::renderer::damage::OutputDamageTracker;
    use smithay::backend::renderer::{ExportMem, Offscreen};

    let Some(pedida) = state.captura_pedida else {
        return;
    };
    // La principal tiene el origen en (0,0); ver `pantallas::normalizar`.
    if output.current_location() != (0, 0).into() {
        return;
    };
    state.captura_pedida = None;
    if !state.shell.as_ref().is_some_and(|shell| !shell.esta_bloqueado()) {
        state.captura_portal = None;
        state.color_portal = None;
        return;
    }

    let escala = output.current_scale().fractional_scale();
    let tamano = crate::captura::tamano_de(output);
    // De lógicos a físicos, que es en lo que está el buffer. Se redondea hacia
    // fuera para no perder media fila de píxeles en el borde del recorte.
    let fisico = |v: i32| (v as f64 * escala).round() as i32;
    let region = if pedida.destino == crate::state::DestinoCaptura::Lupa {
        crate::cuentagotas::region(state, escala)
    } else {
        smithay::utils::Rectangle::new(
            (fisico(pedida.x), fisico(pedida.y)).into(),
            (fisico(pedida.ancho).max(1), fisico(pedida.alto).max(1)).into(),
        )
    };
    let pedida_fisica = region;
    let Some(region) = region.intersection(smithay::utils::Rectangle::from_size(tamano)) else {
        tracing::warn!(?region, "la captura pedida cae fuera de la pantalla");
        return;
    };

    let mut destino =
        match Offscreen::<smithay::backend::renderer::gles::GlesRenderbuffer>::create_buffer(
            renderer,
            smithay::backend::allocator::Fourcc::Abgr8888,
            tamano,
        ) {
            Ok(b) => b,
            Err(err) => {
                tracing::error!("no se pudo crear el buffer de la captura: {err}");
                return;
            }
        };
    // El cuentagotas mira **debajo** del puntero: con el cursor en la escena
    // cogía la punta de la flecha —#6A6A69 sobre un fondo de (28,27,25),
    // medido en el anidado—.
    // La lupa tampoco: ampliaría su propio cuadro central.
    // La captura de la capa también puede pedir el cursor fuera. Se consume
    // aquí, y solo para estos dos destinos: nada más la deja puesta.
    let sin_cursor = matches!(
        pedida.destino,
        crate::state::DestinoCaptura::Color | crate::state::DestinoCaptura::Lupa
    ) || (matches!(
        pedida.destino,
        crate::state::DestinoCaptura::Archivo | crate::state::DestinoCaptura::Portapapeles
    ) && state.captura_con_cursor.take() == Some(false));
    state.ocultar_pill_grabacion = true;
    let mut elementos = if sin_cursor {
        let cursor = std::mem::replace(
            &mut state.cursor_status,
            smithay::input::pointer::CursorImageStatus::Hidden,
        );
        let lupa = state.cuentagotas_lupa.take();
        let elementos = escena(state, renderer, output);
        state.cursor_status = cursor;
        state.cuentagotas_lupa = lupa;
        elementos
    } else {
        escena(state, renderer, output)
    };
    state.ocultar_pill_grabacion = false;
    preparar(renderer, &mut elementos);
    let mut seguimiento = OutputDamageTracker::from_output(output);
    let mut framebuffer = match smithay::backend::renderer::Bind::bind(renderer, &mut destino) {
        Ok(fb) => fb,
        Err(err) => {
            tracing::error!("no se pudo apuntar a la captura: {err}");
            return;
        }
    };
    if let Err(err) = seguimiento.render_output(
        renderer,
        &mut framebuffer,
        0,
        &elementos,
        [0.05, 0.05, 0.06, 1.0],
    ) {
        tracing::error!("no se pudo componer la captura: {err:?}");
        drop(framebuffer);
        return;
    }
    let leido = renderer
        .copy_framebuffer(
            &framebuffer,
            crate::captura::region_gl(region, tamano.h, crate::captura::hay_que_voltear(output)),
            // `Xrgb8888` y no `Abgr8888`, aunque el PNG quiera R,G,B,A y este
            // sea B,G,R,X: **medido**, leer en `Abgr8888` devuelve valores más
            // oscuros que los del fondo que se está enseñando —(1,31,62) donde
            // la imagen tiene (10,79,141)—, mientras que en `Xrgb8888` la
            // captura cuadra exacta con el original. La conversión a R,G,B,A la
            // hace el bucle de abajo, que ya recorre las filas para darles la
            // vuelta y no cuesta nada más.
            smithay::backend::allocator::Fourcc::Xrgb8888,
        )
        .and_then(|mapeo| renderer.map_texture(&mapeo).map(<[u8]>::to_vec));
    let invertida = crate::captura::hay_que_voltear(output);
    drop(framebuffer);

    let pixeles = match leido {
        Ok(v) => v,
        Err(err) => {
            tracing::error!("no se pudo leer la captura: {err}");
            return;
        }
    };
    let (w, h) = (region.size.w as u32, region.size.h as u32);
    // De B,G,R,X a R,G,B,A, y de abajo arriba a arriba abajo si hace falta.
    //
    // La vuelta depende del `Transform` de la salida, no del readback: ver
    // `crate::captura::hay_que_voltear`. Se hace aquí y no al guardar porque el
    // PNG no tiene forma de decir «esto va invertido».
    let fila = w as usize * 4;
    let mut rgba = vec![0u8; fila * h as usize];
    for y in 0..h as usize {
        let origen = if invertida { h as usize - 1 - y } else { y };
        for x in 0..w as usize {
            let (o, d) = (origen * fila + x * 4, y * fila + x * 4);
            rgba[d] = pixeles[o + 2];
            rgba[d + 1] = pixeles[o + 1];
            rgba[d + 2] = pixeles[o];
            // La `X` no lleva información: la captura es opaca.
            rgba[d + 3] = 255;
        }
    }
    let origen_logico = smithay::utils::Rectangle::new(
        (
            (region.loc.x as f64 / escala).round() as i32,
            (region.loc.y as f64 / escala).round() as i32,
        )
            .into(),
        (
            (region.size.w as f64 / escala).round().max(1.0) as i32,
            (region.size.h as f64 / escala).round().max(1.0) as i32,
        )
            .into(),
    );
    use crate::state::DestinoCaptura;
    match pedida.destino {
        DestinoCaptura::Color => crate::cuentagotas::entregar(state, [rgba[0], rgba[1], rgba[2]]),
        DestinoCaptura::Lupa => {
            crate::cuentagotas::recibir(state, &rgba, pedida_fisica, region, escala)
        }
        DestinoCaptura::Archivo if state.captura_portal.is_some() => {
            if let Some(quien) = state.captura_portal.take() {
                let lanzado = std::thread::Builder::new()
                    .name("bookos-portal-png".into())
                    .spawn(move || match bookos_shell::captura::guardar_png(&rgba, w, h) {
                        Ok(ruta) => {
                            tracing::info!(?ruta, w, h, "captura guardada");
                            quien.entregar(ruta);
                        }
                        Err(err) => {
                            tracing::error!("no se pudo guardar la captura: {err}");
                        }
                    });
                if let Err(err) = lanzado {
                    tracing::error!("no se pudo lanzar el hilo de captura del portal: {err}");
                }
            }
        }
        DestinoCaptura::Archivo | DestinoCaptura::Portapapeles => {
            let es_archivo = matches!(pedida.destino, DestinoCaptura::Archivo);
            state.captura_generacion = state.captura_generacion.wrapping_add(1);
            let generacion = state.captura_generacion;
            let recurso = crate::miniatura_captura::RecursoCaptura::pendiente();
            mostrar_miniatura_captura(
                state,
                generacion,
                &rgba,
                w,
                h,
                escala,
                recurso.clone(),
                Some(origen_logico),
            );
            let ruta_reservada = if es_archivo {
                bookos_shell::captura::reservar_ruta_png().ok()
            } else {
                None
            };
            let claro = bookos_shell::tema::es_claro();
            let envio = state.captura_envio.clone();
            let _ = std::thread::Builder::new()
                .name("captura-png".into())
                .spawn(move || {
                    use crate::miniatura_captura::{EstadoRecurso, EventoCaptura};
                    if es_archivo {
                        match bookos_shell::captura::guardar_png_en(&rgba, w, h, ruta_reservada) {
                            Ok(ruta) => {
                                let nombre = ruta
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                recurso.publicar(EstadoRecurso::Guardado(ruta.clone()));
                                let _ = envio.send(EventoCaptura::Guardado {
                                    generacion,
                                    ruta,
                                    nombre,
                                });
                            }
                            Err(err) => {
                                let mensaje = err.to_string();
                                recurso.publicar(EstadoRecurso::Error(mensaje.clone()));
                                let _ = envio.send(EventoCaptura::ErrorGuardado {
                                    generacion,
                                    mensaje,
                                });
                            }
                        }
                    } else {
                        match bookos_shell::captura::png_en_memoria(&rgba, w, h) {
                            Ok(png) => {
                                let png = std::sync::Arc::new(png);
                                recurso.publicar(EstadoRecurso::PngEnMemoria(png.clone()));
                                let _ = envio.send(EventoCaptura::PngPortapapeles {
                                    generacion,
                                    png,
                                });
                            }
                            Err(err) => {
                                let mensaje = err.to_string();
                                recurso.publicar(EstadoRecurso::Error(mensaje.clone()));
                                let _ = envio.send(EventoCaptura::ErrorGuardado {
                                    generacion,
                                    mensaje,
                                });
                            }
                        }
                    }
                    if let Some(heroe) =
                        crate::miniatura_captura::preparar_heroe(&rgba, w, h, escala, claro)
                    {
                        let _ = envio.send(EventoCaptura::HeroeListo { generacion, heroe });
                    }
                });
        }
    }
    state.needs_redraw = true;
}

/// Procesa eventos asíncronos de codificación PNG, buffer héroe y lanzamiento del visor.
pub(crate) fn recibir_evento_captura(
    state: &mut BookosComp,
    evento: crate::miniatura_captura::EventoCaptura,
) {
    use crate::miniatura_captura::EventoCaptura;
    match evento {
        EventoCaptura::PngPortapapeles { generacion, png } => {
            if generacion == state.captura_generacion {
                let bytes = png.len();
                al_portapapeles_arc(state, png);
                tracing::info!(bytes, "captura al portapapeles");
                notificar_captura(
                    state,
                    bookos_shell::t("Captura copiada", "Screenshot copied"),
                    bookos_shell::t("Ya se puede pegar", "Ready to paste"),
                );
                state.needs_redraw = true;
            }
        }
        EventoCaptura::Guardado {
            generacion,
            ruta,
            nombre,
        } => {
            tracing::info!(?ruta, "captura guardada");
            if generacion == state.captura_generacion {
                notificar_captura_archivo(
                    state,
                    bookos_shell::t("Captura guardada", "Screenshot saved"),
                    &nombre,
                    ruta,
                );
                state.needs_redraw = true;
            }
        }
        EventoCaptura::ErrorGuardado {
            generacion,
            mensaje,
        } => {
            tracing::error!(mensaje, "error en la captura");
            if generacion == state.captura_generacion {
                notificar_captura(
                    state,
                    bookos_shell::t(
                        "No se pudo guardar la captura",
                        "Couldn’t save the screenshot",
                    ),
                    &mensaje,
                );
                state.needs_redraw = true;
            }
        }
        EventoCaptura::HeroeListo { generacion, heroe } => {
            if let Some(mini) = state.miniatura_captura.as_mut()
                && mini.generacion() == generacion
            {
                mini.poner_heroe(heroe);
                state.needs_redraw = true;
            }
        }
        EventoCaptura::HijoVisor { generacion, hijo } => {
            let pid = hijo.id();
            if let Some(mini) = state.miniatura_captura.as_mut()
                && mini.generacion() == generacion
            {
                mini.registrar_pid_visor(pid);
            }
            crate::keybinds::registrar_hijo(state, hijo, None);
        }
        EventoCaptura::FalloAbrirVisor { generacion } => {
            if let Some(mini) = state.miniatura_captura.as_mut()
                && mini.generacion() == generacion
                && mini.cancelar_apertura(std::time::Instant::now())
            {
                state.needs_redraw = true;
            }
        }
    }
}

/// Procesa eventos asíncronos de fin o error en la grabación de pantalla.
pub(crate) fn recibir_evento_grabacion(
    state: &mut BookosComp,
    evento: crate::state::EventoGrabacion,
) {
    use crate::state::EventoGrabacion;
    match evento {
        EventoGrabacion::Guardada(ruta) => {
            tracing::info!(?ruta, "grabación guardada");
            let nombre = ruta
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| ruta.display().to_string());
            notificar_archivo(
                state,
                bookos_shell::t("Grabación guardada", "Recording saved"),
                &nombre,
                "video-x-generic",
                ruta,
            );
            state.needs_redraw = true;
        }
        EventoGrabacion::Fallo(mensaje) => {
            tracing::error!(mensaje, "error en la grabación");
            notificar_aviso(
                state,
                bookos_shell::t("No se pudo grabar la pantalla", "Couldn’t record the screen"),
                &mensaje,
                "video-x-generic",
            );
            state.needs_redraw = true;
        }
    }
}

/// Muestra la miniatura flotante de la captura y programa su retirada tras 5 s.
// añadido en la 0.2.4
#[allow(clippy::too_many_arguments)]
fn mostrar_miniatura_captura(
    state: &mut BookosComp,
    generacion: u64,
    rgba: &[u8],
    w: u32,
    h: u32,
    escala: f64,
    recurso: crate::miniatura_captura::RecursoCaptura,
    origen_logico: Option<smithay::utils::Rectangle<i32, Logical>>,
) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    let pantalla = state.pantalla();
    state.miniatura_captura = crate::miniatura_captura::Miniatura::nueva(
        generacion,
        rgba,
        w,
        h,
        escala,
        pantalla,
        recurso,
        origen_logico,
    );
    if state.miniatura_captura.is_some() {
        let _ = state.loop_handle.insert_source(
            Timer::from_duration(crate::miniatura_captura::DURACION),
            |_, _, state| {
                state.needs_redraw = true;
                TimeoutAction::Drop
            },
        );
    }
}

/// Pone la captura en el portapapeles.
///
/// El compositor pasa a ser el **dueño** de la selección: cuando alguien pegue,
/// Smithay llamará a `SelectionHandler::send_selection` y allí se escriben
/// estos bytes. No hay ningún proceso de por medio, así que la captura sigue
/// pegándose aunque no haya gestor de portapapeles instalado; a cambio, se
/// pierde al cerrar la sesión, que es lo que hace cualquier compositor.
// modified 0.1.1 -- pasa por poner_seleccion, compartida con el texto
fn al_portapapeles_arc(state: &mut BookosComp, png: std::sync::Arc<Vec<u8>>) {
    // Los dos nombres del mismo tipo. `image/png` es el que mira todo el mundo;
    // `PNG` a secas lo piden algunas aplicaciones de X11 a través de XWayland, y
    // anunciarlo no cuesta nada.
    poner_seleccion_con(
        state,
        vec!["image/png".to_string(), "PNG".to_string()],
        crate::handlers::Seleccion::Bytes(png),
    );
}

/// Texto al portapapeles, con los nombres que piden Wayland y X11.
// 0.1.1
pub fn texto_al_portapapeles(state: &mut BookosComp, texto: &str) {
    let tipos = [
        "text/plain;charset=utf-8",
        "text/plain",
        "UTF8_STRING",
        "STRING",
        "TEXT",
    ]
    .map(String::from)
    .to_vec();
    poner_seleccion(state, tipos, texto.as_bytes().to_vec());
}

// 0.1.1
fn poner_seleccion(state: &mut BookosComp, tipos: Vec<String>, bytes: Vec<u8>) {
    poner_seleccion_con(
        state,
        tipos,
        crate::handlers::Seleccion::Bytes(std::sync::Arc::new(bytes)),
    );
}

/// Pone una selección propia con los datos que sean.
// añadido en la 0.2.3
pub(crate) fn poner_seleccion_con(
    state: &mut BookosComp,
    tipos: Vec<String>,
    datos: crate::handlers::Seleccion,
) {
    // Smithay tampoco avisa a `new_selection` de esta: los tipos se apuntan
    // a mano para que «Pegar» sepa si hay archivos.
    state.archivos.tipos = tipos.clone();
    crate::portapapeles::registrar_propia(state, &tipos, &datos);
    use smithay::wayland::selection::data_device::set_data_device_selection;
    // Smithay no avisa a `SelectionHandler::new_selection` cuando la pone el
    // propio compositor, así que a X11 se le dice aquí.
    if let Some(xwm) = state.xwm.as_mut()
        && let Err(err) = xwm.new_selection(
            smithay::wayland::selection::SelectionTarget::Clipboard,
            Some(tipos.clone()),
        )
    {
        tracing::warn!("no se pudo ofrecer el portapapeles a X11: {err}");
    }
    set_data_device_selection(&state.display_handle, &state.seat, tipos, datos);
}

// 0.1.0
fn notificar_captura(state: &mut BookosComp, resumen: &str, cuerpo: &str) {
    // El icono de la aplicación de imágenes si el tema lo trae; si no,
    // `nueva` cae al de notificaciones.
    notificar_aviso(state, resumen, cuerpo, "image-x-generic");
}

fn notificar_aviso(state: &mut BookosComp, resumen: &str, cuerpo: &str, icono: &str) {
    let id = crate::notificaciones::siguiente_id_interno();
    let notificacion = bookos_shell::notificaciones::Notificacion::nueva(
        id,
        "BookOS".into(),
        resumen.into(),
        cuerpo.into(),
        icono,
        false,
    );
    if let Some(shell) = state.shell.as_mut() {
        shell.notificar(notificacion, 4000);
    }
    crate::extras::notificaciones_cambiaron(state);
    state.needs_redraw = true;
}

fn notificar_captura_archivo(
    state: &mut BookosComp,
    resumen: &str,
    cuerpo: &str,
    ruta: std::path::PathBuf,
) {
    let icono = ruta
        .to_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("image-x-generic")
        .to_owned();
    notificar_archivo(state, resumen, cuerpo, &icono, ruta);
}

fn notificar_archivo(
    state: &mut BookosComp,
    resumen: &str,
    cuerpo: &str,
    icono: &str,
    ruta: std::path::PathBuf,
) {
    let id = crate::notificaciones::siguiente_id_interno();
    let acciones = vec![bookos_shell::notificaciones::Accion {
        clave: "default".into(),
        etiqueta: bookos_shell::t("Abrir", "Open").into(),
    }];
    let notificacion = bookos_shell::notificaciones::Notificacion::nueva_con_datos(
        id,
        "BookOS".into(),
        resumen.into(),
        cuerpo.into(),
        icono,
        false,
        acciones,
        None,
        false,
    )
    .con_ruta(ruta);
    if let Some(shell) = state.shell.as_mut() {
        shell.notificar(notificacion, 4000);
    }
    crate::extras::notificaciones_cambiaron(state);
    state.needs_redraw = true;
}

/// Contesta `failed` a un puñado de capturas y las quita de la lista.
// 0.1.0
fn fallar(state: &mut BookosComp, indices: &[usize]) {
    for i in indices.iter().rev() {
        let pendiente = state.capturas_pantalla.remove(*i);
        pendiente.frame.failed();
    }
}

/// Vuelve a cargar el fondo si alguien lo ha pedido, y con él la copia
/// mipmapeada que usa el cristal.
///
/// **Las dos cosas, y por eso están juntas.** El desenfoque del panel y del
/// dock no muestrea la pantalla: muestrea una textura aparte del fondo, subida
/// una sola vez al arrancar. Recargar solo `state.fondo` dejaba el escritorio
/// con la imagen nueva y las barras esmerilando la vieja, que es más raro que
/// no haber cambiado nada.
///
/// Vive aquí y no en `keybinds` porque decodificar y subir necesita el
/// `GlesRenderer`, que es del backend. Quien quiere el cambio pone
/// `state.recargar_fondo` y esto lo consume, igual que `needs_redraw`.
/// ¿Es `foco` la ventana de la app que publica la actividad?
///
/// La actividad llega con el identificador de Tauri (`com.bookos.player`) y la
/// ventana con el nombre del binario (`bookos-player`: es lo que manda GTK en
/// `set_app_id`, visto con `WAYLAND_DEBUG`). Con solo `mismo_programa` nunca
/// casaban y la isla seguía encima del propio reproductor.
// 0.1.0
fn ventana_de_actividad(actividad: &str, foco: &str) -> bool {
    let binario = actividad.split('.').skip(1).collect::<Vec<_>>().join("-");
    bookos_shell::mismo_programa(actividad, foco) || foco.eq_ignore_ascii_case(&binario)
}

// 0.1.0
// modified 0.1.1 -- recalcula el acento a partir del fondo nuevo
// modified 0.2.3 -- decodifica y reduce el fondo en un hilo aparte para no detener la animación de Apariencia
pub fn recargar_fondo(state: &mut BookosComp, renderer: &mut GlesRenderer) {
    if std::mem::take(&mut state.recargar_fondo) {
        state.fondo_cargado = None;
        state.fondo_generacion = state.fondo_generacion.wrapping_add(1);
        let generacion = state.fondo_generacion;
        let eleccion = state.fondo_config.clone();
        let claro = bookos_shell::tema::es_claro();
        let envio = state.fondo_envio.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("fondo-carga".into())
            .spawn(move || {
                let inicio = std::time::Instant::now();
                let listo = crate::fondo::cargar_en_hilo(&eleccion, claro);
                tracing::debug!(
                    generacion,
                    carga_ms = inicio.elapsed().as_secs_f64() * 1000.0,
                    "fondo preparado"
                );
                let _ = envio.send((generacion, listo));
            })
        {
            tracing::warn!("no se pudo lanzar el hilo del fondo, cargando en línea: {err}");
            state.fondo_cargado = crate::fondo::cargar_en_hilo(&state.fondo_config, claro)
                .and_then(crate::fondo::Fondo::desde_listo);
        }
    }
    if let Some(cristal) = state.cristal.as_ref()
        && cristal.borrow_mut().actualizar_fundido()
    {
        state.cristal_commit.increment();
    }
    // Completar la mezcla visible evita saltar a un fondo aún a medio aparecer.
    // La ranura fondo_cargado conserva únicamente la última elección preparada.
    if !bookos_shell::tema::efectos_reducidos()
        && state
            .fondo_saliente
            .as_ref()
            .is_some_and(|(_, inicio)| inicio.elapsed() < FUNDIDO)
    {
        return;
    }
    let Some((fondo, (cristal_rgba, cristal_tam))) = state.fondo_cargado.take() else {
        return;
    };
    let inicio = std::time::Instant::now();
    let animar = !bookos_shell::tema::efectos_reducidos();
    // El saliente debe corresponder al último fotograma del fondo anterior,
    // aunque ese fotograma no se hubiera muestreado en modo Opaco.
    preparar_fondo_cristal_pendiente(state, renderer, animar);
    state.fondo_cristal_pendiente = false;
    if let Some(cristal) = state.cristal.as_ref() {
        let mut cristal = cristal.borrow_mut();
        if animar && let Some(anterior) = state.fondo.as_ref() {
            cristal.iniciar_fundido(anterior.encaje, inicio);
        }
        cristal.subir_reducido(renderer, &cristal_rgba, cristal_tam, fondo.rgba().1);
        state.cristal_commit.increment();
    }
    crate::arranque::guardar_fondo(cristal_rgba, cristal_tam, fondo.rgba().1);
    state.fondo_saliente = if animar {
        state.fondo.take().map(|anterior| (anterior, inicio))
    } else {
        None
    };
    state.fondo = Some(fondo);
    crate::keybinds::tintar_bloqueo(state);
    actualizar_acento_del_fondo(state);
    programar_fondo_animado(state);
    programar_fondo_horario(state);
    state.needs_redraw = true;
}

// 0.1.1
// modified 0.2.3 -- solo repinta el escritorio entero si el acento activo es Automático
pub fn actualizar_acento_del_fondo(state: &mut BookosComp) {
    let Some(fondo) = state.fondo.as_ref() else {
        return;
    };
    let (mini_rgba, (mw, mh)) = fondo.mini_rgba();
    let cambio_vista = bookos_shell::fondos::poner_actual(
        fondo.ruta(),
        (mw > 0 && mh > 0).then_some((mini_rgba, mw as u32, mh as u32)),
    );
    let cambio = bookos_shell::tema::actualizar_acento_del_fondo(fondo.rgba().0);
    if cambio {
        let acento = bookos_shell::tema::acento_actual();
        if acento == bookos_shell::tema::Acento::Automatico {
            if let Some(shell) = state.shell.as_mut() {
                shell.aplicar_apariencia(bookos_shell::tema::actual(), acento);
            }
            crate::portal::apariencia_cambiada(state, false);
        } else if let Some(shell) = state.shell.as_mut() {
            shell.invalidar_apariencia();
        }
        state.needs_redraw = true;
    } else if cambio_vista {
        if let Some(shell) = state.shell.as_mut() {
            shell.invalidar_apariencia();
        }
        state.needs_redraw = true;
    }
}

/// ¿Se ve el fondo, o algo que sale de él, en alguna salida?
///
/// Si no, el fondo animado se para: un vídeo tapado seguía decodificando y
/// subiendo dos texturas de 8 MB a 30 fps —`from_buffer` sube aunque el
/// seguimiento de daño luego no dibuje el elemento—. Al pararse, el canal del
/// lector se llena y ffmpeg se queda bloqueado en la tubería sin gastar CPU;
/// al volver sigue por donde iba.
///
/// Solo cuenta como tapado lo que lo tapa seguro: la pantalla apagada y una
/// ventana a pantalla completa. Con una maximizada el fondo sigue asomando por
/// el cristal del panel y del dock, que lo desenfocan a él y no a la ventana.
/// El bloqueo, la vista de escritorios y el deslizamiento entre escritorios lo
/// enseñan aunque haya una ventana a pantalla completa.
// 0.1.0
// modified 0.1.1 -- el fondo no avanza con el salvapantallas puesto
fn fondo_visible(state: &BookosComp) -> bool {
    if !state.dpms_encendido || state.salvapantallas.activo() {
        return false;
    }
    if state
        .shell
        .as_ref()
        .is_some_and(|s| s.esta_bloqueado() || s.vista_escritorios_abierta())
    {
        return true;
    }
    state.space.outputs().any(|output| {
        !state.hay_pantalla_completa_en(output)
            || state
                .vista_tactil
                .as_ref()
                .is_some_and(|vista| vista.en_salida(output))
            || state.escritorios.tira_fondo(&output.name()).is_some()
    })
}

/// Solo se despierta al llegar a la siguiente franja. La decodificación usa
/// el mismo hilo de carga que un cambio de fondo desde Ajustes.
fn programar_fondo_horario(state: &mut BookosComp) {
    if let Some(token) = state.tick_fondo_horario.take() {
        state.loop_handle.remove(token);
    }
    let Some(espera) = state
        .fondo
        .as_ref()
        .and_then(crate::fondo::Fondo::hasta_cambio_horario)
    else {
        return;
    };
    match state
        .loop_handle
        .insert_source(Timer::from_duration(espera), |_, _, state| {
            state.tick_fondo_horario = None;
            state.recargar_fondo = true;
            state.needs_redraw = true;
            TimeoutAction::Drop
        }) {
        Ok(token) => state.tick_fondo_horario = Some(token),
        Err(err) => tracing::warn!(%err, "no se pudo programar el cambio de fondo por hora"),
    }
}

/// Deja un único temporizador en el instante del siguiente fotograma.
///
/// Tras marcar el redibujo espera 16 ms: para entonces `avanzar_animaciones`
/// ya ha decodificado el fotograma y ha dejado programado su retraso real. Así
/// no hay un sondeo a 60 Hz mientras un WebP enseña un fotograma durante 5 s.
// 0.1.0
pub fn programar_fondo_animado(state: &mut BookosComp) {
    if let Some(token) = state.tick_fondo.take() {
        state.loop_handle.remove(token);
    }
    let Some(espera) = state.fondo.as_ref().and_then(|f| f.hasta_siguiente()) else {
        return;
    };
    let resultado = state
        .loop_handle
        .insert_source(Timer::from_duration(espera), |_, _, state| {
            let espera = state
                .fondo
                .as_ref()
                .and_then(|f| f.hasta_siguiente())
                .filter(|_| fondo_visible(state));
            let Some(espera) = espera else {
                state.tick_fondo = None;
                return TimeoutAction::Drop;
            };
            if espera.is_zero() {
                state.needs_redraw = true;
                TimeoutAction::ToDuration(std::time::Duration::from_millis(16))
            } else {
                TimeoutAction::ToDuration(espera)
            }
        });
    match resultado {
        Ok(token) => state.tick_fondo = Some(token),
        Err(err) => tracing::warn!(%err, "no se pudo programar el fondo animado"),
    }
}

/// Cuánto dura el fundido entre dos fondos.
///
/// La «transición de página completa» del sistema de diseño: cambiar de fondo
/// **es** eso, la pantalla entera pasando a otra cosa, y usar la misma tabla que
/// el launchpad y el cambio de escritorio es lo que hace que el escritorio se
/// mueva siempre igual. Nada de un valor propio aquí.
const FUNDIDO: std::time::Duration = bookos_shell::tema::D_PAGINA;

/// Cuánto lleva el fundido del fondo, de 0 a 1 y con su curva. `None` cuando no
/// hay ninguno en marcha.
///
/// Al llegar a uno suelta el fondo saliente, que son veinte megas: la función
/// que consulta el avance es también la que cierra la transición porque es la
/// única que se llama en **todos** los caminos de dibujo, y dejar la limpieza
/// en otro sitio significaría que un fondo se queda vivo si ese sitio no corre.
// 0.1.0
fn avance_fundido(state: &mut BookosComp) -> Option<f32> {
    let (_, desde) = state.fondo_saliente.as_ref()?;
    let t = bookos_shell::tema::fraccion(desde.elapsed(), FUNDIDO);
    if t >= 1.0 || bookos_shell::tema::efectos_reducidos() {
        state.fondo_saliente = None;
        return None;
    }
    Some(bookos_shell::tema::C_ENTRADA.eval(t))
}

/// Anuncia `zwp_linux_dmabuf_v1` con los formatos que este contexto EGL sabe
/// leer como textura.
///
/// Es el global que decide si el escritorio mueve píxeles o descriptores. Sin
/// él, Mesa no encuentra manera de acelerar EGL sobre Wayland y **todo**
/// cliente cae a software: el navegador rasteriza en llvmpipe y entrega el
/// resultado por `wl_shm`, lo que obliga a una copia CPU→GPU por ventana y por
/// fotograma. Y como un buffer de memoria compartida no se puede exportar a un
/// plano DRM, el direct scanout tampoco podía ocurrir para ningún cliente.
///
/// Medido con Firefox 153 a pantalla completa sobre una página con cuarenta
/// círculos animados, anidado y en `--release`, con y sin este global sobre el
/// **mismo** binario (`BOOKOS_SIN_DMABUF`):
///
/// | | fps | escena | peor | saltados/s |
/// |---|---|---|---|---|
/// | sin dmabuf | 14,7 | 0,50 ms | 6,5 ms | 75 |
/// | con dmabuf | 29,4 | 0,15 ms | 1,1 ms | 0 |
///
/// O sea: el doble de fotogramas —el tope anidado son 30—, un tercio del
/// tiempo de escena y seis veces menos en el peor fotograma. Los 75 saltados
/// por segundo de la primera fila son despertares que no produjeron daño: el
/// navegador hacía commit y el fotograma salía vacío porque iba por detrás.
///
/// **Versión 4 con feedback, no versión 3.** Medido con el mismo Firefox: con
/// el global de la versión 3 se enlaza al protocolo y aun así sigue pidiendo
/// `wl_shm.create_pool` de 21 MB para su ventana. Necesita que el feedback le
/// diga sobre qué nodo DRM asignar, y eso solo está en la 4; con la 4 pasa a
/// entregar la ventana como `create_immed` de 2350×1712 en AR24. `create_global`
/// a secas se queda en la 3, así que no vale aquí.
///
/// El nodo sale de `EGL_EXT_device_drm_render_node`, o sea del propio contexto
/// que va a hacer la importación, y no de la GPU que se abrió para KMS: son la
/// misma en un portátil, pero preguntárselo a EGL vale igual en la sesión real
/// y anidado, y evita tener dos caminos que se pueden desviar.
///
/// Se anuncian los formatos de **textura** y no los de render: la pregunta es
/// qué sabemos leer, no qué sabemos dibujar, y la de textura es la lista ancha.
/// Los estrechos —los que además valen para un plano— ya se los queda el
/// `DrmOutputManager` al elegir el formato del primario.
///
/// Con `BOOKOS_SIN_DMABUF` no se anuncia nada: sirve para medir con y sin, y
/// para salir del paso si un driver importa mal. Los clientes vuelven a
/// `wl_shm`, que es exactamente lo que había antes de esto.
// 0.1.0
#[cfg(feature = "udev")]
pub fn anunciar_dmabuf(
    state: &mut BookosComp,
    display: &smithay::backend::egl::EGLDisplay,
    formatos: smithay::backend::allocator::format::FormatSet,
) {
    use smithay::wayland::dmabuf::DmabufFeedbackBuilder;

    if std::env::var_os("BOOKOS_SIN_DMABUF").is_some() {
        tracing::info!("dmabuf desactivado por BOOKOS_SIN_DMABUF");
        return;
    }
    let nodo = match smithay::backend::egl::EGLDevice::device_for_display(display)
        .and_then(|d| d.try_get_render_node())
    {
        Ok(Some(nodo)) => nodo,
        // Sin nodo no hay feedback, y sin feedback el navegador se queda en
        // shm igual: más vale decirlo que anunciar una versión 3 que no sirve.
        otro => {
            tracing::error!(?otro, "sin nodo de render: no se anuncia dmabuf");
            return;
        }
    };
    match DmabufFeedbackBuilder::new(nodo.dev_id(), formatos).build() {
        Ok(feedback) => {
            let dh = state.display_handle.clone();
            state.dmabuf_global = Some(
                state
                    .dmabuf_state
                    .create_global_with_default_feedback::<BookosComp>(&dh, &feedback),
            );
            state.egl_display = Some(display.clone());
            tracing::info!(nodo = ?nodo.dev_path(), "zwp_linux_dmabuf_v1 anunciado (versión 4)");
        }
        // Sin el global la sesión sigue, con los clientes por shm.
        Err(err) => tracing::error!("no se pudo construir el feedback de dmabuf: {err}"),
    }
}

// El build solo winit no tiene soporte para consultar el nodo DRM del EGLDevice.
// En modo anidado sigue funcionando por memoria compartida.
#[cfg(all(feature = "winit", not(feature = "udev")))]
pub fn anunciar_dmabuf(
    _state: &mut BookosComp,
    _display: &smithay::backend::egl::EGLDisplay,
    _formatos: smithay::backend::allocator::format::FormatSet,
) {
    tracing::debug!("compilación sin backend DRM: se usa wl_shm");
}

// 0.1.0
pub fn escala_sugerida(px: (i32, i32), mm: (i32, i32)) -> f64 {
    if mm.0 <= 0 || mm.1 <= 0 || px.0 <= 0 || px.1 <= 0 {
        return 1.0;
    }
    const MM_POR_PULGADA: f64 = 25.4;
    // Se promedian los dos ejes: un EDID con los milímetros redondeados hacia
    // distinto lado da DPI distintos en horizontal y en vertical, y elegir uno
    // de los dos sería arbitrario.
    let dpi_x = px.0 as f64 * MM_POR_PULGADA / mm.0 as f64;
    let dpi_y = px.1 as f64 * MM_POR_PULGADA / mm.1 as f64;
    let escala = (dpi_x + dpi_y) / 2.0 / DPI_OBJETIVO;

    // A cuartos, que es el paso que usan todos los escritorios: una escala de
    // 1,73 no se distingue de 1,75 y en cambio hace que ningún tamaño en
    // píxeles caiga redondo.
    let escala = (escala * 4.0).round() / 4.0;
    // Por debajo de 1 no se baja: encoger el escritorio no arregla ninguna
    // pantalla, y sí rompe el panel, que tiene alturas pensadas en lógicos.
    escala.clamp(1.0, 3.0)
}

/// Programa el siguiente repintado del panel.
///
/// El momento lo eligen los widgets, no esta función: el reloj pide el cambio
/// de minuto, no un tick de 1 Hz, porque un temporizador de un segundo para
/// algo que solo enseña minutos son 59 despertares de más por minuto. Cada uno
/// saca a la CPU de su C-state, y esa es la clase de goteo que arruina la
/// autonomía en reposo.
///
/// Si ningún widget pide alarma no se programa **nada**: un panel de widgets
/// que solo reaccionan a eventos deja el proceso durmiendo en `epoll`.
// 0.1.0
// modified 0.1.1 -- guarda el token para poder reprogramarlo antes de que venza
pub fn schedule_panel_tick(state: &mut BookosComp) {
    if let Some(token) = state.tick_panel.take() {
        state.loop_handle.remove(token);
    }
    let con_act = !state.hay_pantalla_completa();
    let Some(delay) = state
        .shell
        .as_ref()
        .and_then(|s| s.next_tick_para(con_act))
    else {
        return;
    };
    let result = state
        .loop_handle
        .insert_source(Timer::from_duration(delay), |_, _, state| {
            // Antes de refrescar: si el refresco reprograma, no tiene que
            // quitar esta fuente, que es la que está corriendo.
            state.tick_panel = None;
            actualizar_privacidad_en_memoria(state);
            revisar_sensores_del_panel(state);
            refresh_panel(state);
            schedule_panel_tick(state);
            TimeoutAction::Drop
        });
    match result {
        Ok(token) => state.tick_panel = Some(token),
        Err(err) => tracing::error!("no se pudo programar el tick del panel: {err}"),
    }
}

/// Programa el bloqueo automático como una alarma única.
///
/// La alarma se calcula desde `last_input`, pero no se reinicia con cada
/// movimiento del ratón: hacerlo convertiría la entrada a 1 kHz en una
/// sucesión de altas y bajas de fuentes de calloop. Cuando vence, se comprueba
/// de nuevo la edad de la última entrada y se ajusta la alarma si el usuario
/// acaba de interactuar.
// 0.1.0
// modified 0.1.1 -- programa también el salvapantallas, purga inhibidores muertos y no apaga la pantalla a los 10 s del bloqueo automático
pub fn programar_bloqueo_inactividad(state: &mut BookosComp) {
    use smithay::utils::IsAlive;
    if let Some(token) = state.tick_bloqueo.take() {
        state.loop_handle.remove(token);
    }
    state.idle_inhibidores.retain(|s| s.alive());
    crate::salvapantallas::programar(state);
    crate::atenuacion::programar(state);
    if state.bloqueo_inactividad.is_zero()
        || state.idle_inhibido()
        || bookos_shell::mantener_despierto()
        || state
            .shell
            .as_ref()
            .is_none_or(|shell| shell.esta_bloqueado())
    {
        return;
    }
    let desde_entrada = state
        .last_input
        .map(|instante| instante.elapsed())
        .unwrap_or_default();
    let espera = state
        .bloqueo_inactividad
        .saturating_sub(desde_entrada)
        .max(std::time::Duration::from_millis(50));
    let result = state
        .loop_handle
        .insert_source(Timer::from_duration(espera), |_, _, state| {
            use smithay::utils::IsAlive;
            state.tick_bloqueo = None;
            state.idle_inhibidores.retain(|s| s.alive());
            if state
                .shell
                .as_ref()
                .is_some_and(|shell| shell.esta_bloqueado())
            {
                return TimeoutAction::Drop;
            }
            if state.idle_inhibido() || bookos_shell::mantener_despierto() {
                return TimeoutAction::Drop;
            }
            let inactivo = state
                .last_input
                .map(|instante| instante.elapsed() >= state.bloqueo_inactividad)
                .unwrap_or(false);
            if inactivo {
                crate::keybinds::ejecutar(state, crate::keybinds::Accion::Bloquear);
                // El bloqueo a mano apaga la pantalla a los 10 s; el
                // automático no, porque detrás vienen el salvapantallas y
                // `apagado_inactividad`, que es quien la apaga.
                if let Some(token) = state.tick_dpms.take() {
                    state.loop_handle.remove(token);
                }
                tracing::info!(
                    segundos = state.bloqueo_inactividad.as_secs(),
                    "bloqueo automático por inactividad"
                );
                TimeoutAction::Drop
            } else {
                programar_bloqueo_inactividad(state);
                TimeoutAction::Drop
            }
        });
    match result {
        Ok(token) => state.tick_bloqueo = Some(token),
        Err(err) => tracing::error!("no se pudo programar el bloqueo automático: {err}"),
    }
}

/// Cancela la alarma de suspensión sin alterar la política configurada.
// 0.1.0
pub fn cancelar_suspension_inactividad(state: &mut BookosComp) {
    if let Some(token) = state.tick_suspension.take() {
        state.loop_handle.remove(token);
    }
}

/// Programa una única suspensión tras permanecer bloqueado.
///
/// Cero la desactiva. Los inhibidores Wayland cancelan la alarma y, al
/// liberarse el último, el plazo empieza de nuevo. La orden final pasa por
/// logind, que conserva la última palabra sobre sus propios inhibidores.
// 0.1.0
// modified 0.1.1 -- no suspende con la pantalla ya apagada por inactividad y purga inhibidores muertos
pub fn programar_suspension_inactividad(state: &mut BookosComp) {
    use smithay::utils::IsAlive;
    cancelar_suspension_inactividad(state);
    state.idle_inhibidores.retain(|s| s.alive());
    if state.suspension_inactividad.is_zero()
        || state.salvapantallas.pantalla_apagada()
        || state.idle_inhibido()
        || bookos_shell::mantener_despierto()
        || state
            .shell
            .as_ref()
            .is_none_or(|shell| !shell.esta_bloqueado())
    {
        return;
    }
    let espera = state.suspension_inactividad;
    let resultado = state
        .loop_handle
        .insert_source(Timer::from_duration(espera), |_, _, state| {
            use smithay::utils::IsAlive;
            state.tick_suspension = None;
            state.idle_inhibidores.retain(|s| s.alive());
            let bloqueado = state
                .shell
                .as_ref()
                .is_some_and(|shell| shell.esta_bloqueado());
            if bloqueado
                && !state.salvapantallas.pantalla_apagada()
                && !state.idle_inhibido()
                && !bookos_shell::mantener_despierto()
            {
                tracing::info!(
                    segundos = state.suspension_inactividad.as_secs(),
                    "suspensión automática tras bloqueo"
                );
                crate::keybinds::ejecutar(
                    state,
                    crate::keybinds::Accion::Energia(bookos_shell::bloqueo::Peticion::Suspender),
                );
            }
            TimeoutAction::Drop
        });
    match resultado {
        Ok(token) => state.tick_suspension = Some(token),
        Err(err) => tracing::error!("no se pudo programar la suspensión automática: {err}"),
    }
}

/// Apaga KMS diez segundos después de mostrar el bloqueo.
// 0.1.0
pub fn programar_dpms_bloqueo(state: &mut BookosComp) {
    if let Some(token) = state.tick_dpms.take() {
        state.loop_handle.remove(token);
    }
    if state.aplicar_dpms.is_none()
        || state
            .shell
            .as_ref()
            .is_none_or(|shell| !shell.esta_bloqueado())
    {
        return;
    }
    let resultado = state.loop_handle.insert_source(
        Timer::from_duration(std::time::Duration::from_secs(10)),
        |_, _, state| {
            state.tick_dpms = None;
            if state
                .shell
                .as_ref()
                .is_some_and(|shell| shell.esta_bloqueado())
            {
                cambiar_dpms(state, false);
            }
            TimeoutAction::Drop
        },
    );
    match resultado {
        Ok(token) => state.tick_dpms = Some(token),
        Err(err) => tracing::error!("no se pudo programar DPMS: {err}"),
    }
}

/// Apaga las salidas sin esperar los 10 s del bloqueo. La pantalla se queda
/// sin ningún fotograma pendiente, y lo siguiente que pinte al encenderse es
/// lo que haya entonces: el bloqueo, si se echó antes.
// 0.1.0
pub fn apagar_dpms(state: &mut BookosComp) {
    if let Some(token) = state.tick_dpms.take() {
        state.loop_handle.remove(token);
    }
    cambiar_dpms(state, false);
    // 2 s: lo que tarda de sobra logind en suspender. Si la suspensión no
    // llega —un inhibidor—, pasado el margen basta con tocar algo.
    state.dpms_sordo_hasta = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
}

enum EventoSueno {
    AntesDeDormir(std::sync::mpsc::SyncSender<Option<crate::autenticar::VigilanciaHuella>>),
    AlDespertar,
}

fn tomar_inhibidor_sueno(
    conexion: &zbus::blocking::Connection,
) -> Option<zbus::zvariant::OwnedFd> {
    conexion
        .call_method(
            Some("org.freedesktop.login1"),
            "/org/freedesktop/login1",
            Some("org.freedesktop.login1.Manager"),
            "Inhibit",
            &(
                "sleep",
                "BookOS",
                bookos_shell::t(
                    "Bloquea la sesión y detiene la huella antes de suspender",
                    "Locks the session and stops fingerprint polling before sleep",
                ),
                "delay",
            ),
        )
        .and_then(|respuesta| respuesta.body().deserialize::<zbus::zvariant::OwnedFd>())
        .inspect_err(|err| tracing::warn!("sin inhibidor de retardo para el sueño: {err}"))
        .ok()
}

/// Enciende las salidas al volver de la suspensión y prepara el compositor
/// antes de entrar en reposo mediante un inhibidor `delay` de logind.
///
/// Al dormir desde el menú se apaga la pantalla antes de que logind suspenda,
/// y la primera entrada la vuelve a encender. Pero cerrar o abrir la tapa va
/// directo por logind/ACPI: `PrepareForSleep(true)` nos deja bloquear, apagar
/// DPMS y cerrar el lector `fprintd` antes de congelar el sistema, y
/// `PrepareForSleep(false)` vuelve a encender la pantalla y rearmar la huella.
// 0.1.0
// modified 0.2.3 -- inhibidor delay para preparar bloqueo, DPMS y fprintd antes de dormir
pub fn escuchar_reanudacion(state: &mut BookosComp) {
    let (aviso, fuente) = smithay::reexports::calloop::channel::channel();
    let insertado = state.loop_handle.insert_source(fuente, |evento, _, state| {
        if let smithay::reexports::calloop::channel::Event::Msg(evento) = evento {
            match evento {
                EventoSueno::AntesDeDormir(respuesta) => {
                    tracing::info!("suspensión inminente: preparando compositor y bloqueo");
                    let huella = crate::keybinds::preparar_para_dormir(state);
                    let _ = respuesta.send(huella);
                }
                EventoSueno::AlDespertar => {
                    tracing::info!("reanudado: se enciende la pantalla");
                    state.dpms_sordo_hasta = None;
                    despertar_dpms(state);
                    if state
                        .fondo
                        .as_ref()
                        .is_some_and(crate::fondo::Fondo::tiene_horario)
                    {
                        state.recargar_fondo = true;
                        state.needs_redraw = true;
                    }
                    crate::keybinds::reanudar_huella(state);
                }
            }
        }
    });
    if let Err(err) = insertado {
        tracing::error!("no se pudo escuchar la reanudación: {err}");
        return;
    }
    let lanzado = std::thread::Builder::new()
        .name("bookos-reanudar".into())
        .spawn(move || {
            let conexion = match zbus::blocking::Connection::system() {
                Ok(c) => c,
                Err(err) => {
                    tracing::warn!(
                        "sin logind, la pantalla no se encenderá sola al despertar: {err}"
                    );
                    return;
                }
            };
            let señales = zbus::blocking::Proxy::new(
                &conexion,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
            )
            .and_then(|proxy| proxy.receive_signal("PrepareForSleep"));
            let señales = match señales {
                Ok(señales) => señales,
                Err(err) => {
                    tracing::warn!(
                        "sin logind, la pantalla no se encenderá sola al despertar: {err}"
                    );
                    return;
                }
            };
            let mut inhibidor = tomar_inhibidor_sueno(&conexion);
            for mensaje in señales {
                match mensaje.body().deserialize::<bool>() {
                    Ok(true) => {
                        let (tx_huella, rx_huella) = std::sync::mpsc::sync_channel(1);
                        if aviso.send(EventoSueno::AntesDeDormir(tx_huella)).is_err() {
                            return;
                        }
                        if let Ok(Some(huella)) =
                            rx_huella.recv_timeout(std::time::Duration::from_millis(800))
                        {
                            huella.detener_y_esperar(std::time::Duration::from_millis(450));
                        }
                        drop(inhibidor.take());
                    }
                    Ok(false) => {
                        if aviso.send(EventoSueno::AlDespertar).is_err() {
                            return;
                        }
                        if inhibidor.is_none() {
                            inhibidor = tomar_inhibidor_sueno(&conexion);
                        }
                    }
                    Err(_) => {}
                }
            }
        });
    if let Err(err) = lanzado {
        tracing::warn!("no se pudo escuchar la reanudación: {err}");
    }
}

/// Reactiva las salidas ante la primera entrada tras DPMS.
// 0.1.0
pub fn despertar_dpms(state: &mut BookosComp) {
    if state
        .dpms_sordo_hasta
        .is_some_and(|hasta| std::time::Instant::now() < hasta)
    {
        return;
    }
    if !state.dpms_encendido {
        cambiar_dpms(state, true);
        crate::brillo_auto::evaluar(state);
        state.needs_redraw = true;
    }
    if state
        .shell
        .as_ref()
        .is_some_and(|shell| shell.esta_bloqueado())
    {
        programar_dpms_bloqueo(state);
    }
}

// 0.1.0
fn cambiar_dpms(state: &mut BookosComp, encendido: bool) {
    if state.dpms_encendido == encendido {
        return;
    }
    let Some(mut aplicar) = state.aplicar_dpms.take() else {
        return;
    };
    match aplicar(encendido) {
        Ok(()) => {
            state.dpms_encendido = encendido;
            tracing::info!(encendido, "estado DPMS");
            if encendido {
                crate::keybinds::programar_medios_bloqueo(state);
                crate::salvapantallas::reanudar_animacion(state);
            } else {
                crate::keybinds::cancelar_medios_bloqueo(state);
                crate::salvapantallas::pausar_animacion(state);
            }
        }
        Err(err) => tracing::warn!(encendido, "no se pudo cambiar DPMS: {err}"),
    }
    state.aplicar_dpms = Some(aplicar);
}

/// Relee los estados y marca repintado **solo** si algo cambió de verdad.
// 0.1.0
fn tarjeta_brillo_abierta(state: &BookosComp) -> bool {
    state
        .shell
        .as_ref()
        .is_some_and(|s| matches!(s.emergente_nombre(), Some("brillo" | "centro")))
}

/// Cuando el hilo lector de la batería trae otra lectura, lo mismo que un
/// aviso de udev: panel, sonido del cargador y aviso de batería baja. El
/// `Mutex` es porque el aviso tiene que ser `Sync` y el emisor de calloop no.
// añadido en la 0.2.4
fn escuchar_bateria(state: &mut BookosComp) {
    use smithay::reexports::calloop::channel;
    let (emisor, receptor) = channel::channel::<()>();
    let registrado = state
        .loop_handle
        .insert_source(receptor, |evento, _, state| {
            if let channel::Event::Msg(()) = evento {
                refresh_panel(state);
                crate::multimedia::cargador(state);
                crate::atenuacion::bateria(state);
            }
        });
    if let Err(err) = registrado {
        tracing::error!("no se pudo escuchar al lector de batería: {err}");
        return;
    }
    let emisor = std::sync::Mutex::new(emisor);
    bookos_shell::al_cambiar_bateria(move || {
        let _ = emisor.lock().unwrap_or_else(|e| e.into_inner()).send(());
    });
}

// 0.1.0
// modified 0.1.1 -- reprograma el tick cuando el panel cambia
pub fn refresh_panel(state: &mut BookosComp) {
    let con_act = !state.hay_pantalla_completa();
    if state
        .shell
        .as_mut()
        .is_some_and(|s| s.refresh_con(con_act))
    {
        state.needs_redraw = true;
        // Lo que acaba de cambiar puede querer despertar antes que el tick que
        // había: un «Desconectado» de 3 s esperaba al minuto del reloj.
        schedule_panel_tick(state);
    }
    // Aquí y no en un temporizador propio: este refresco ya ocurre al cambiar
    // el hardware —enchufar el cargador es un evento de udev— y una vez por
    // minuto con el tick del reloj. La batería no baja del 21 al 20 % más
    // deprisa que eso.
    if state.shell.as_mut().is_some_and(|s| s.revisar_efectos()) {
        tracing::info!(
            reducidos = bookos_shell::tema::efectos_reducidos(),
            "efectos visuales"
        );
        state.needs_redraw = true;
    }
}

/// Despierta el panel cuando el kernel avisa de un cambio de hardware.
///
/// El tick del reloj es de un minuto, y para la hora está bien. Para el resto
/// de estados no: enchufar el cargador, perder el wifi o subir el brillo tienen
/// que verse en el momento, y la alternativa —sondear sysfs varias veces por
/// segundo— es justo el goteo de despertares que este compositor evita.
///
/// El kernel ya manda esos avisos por netlink; aquí solo se escuchan. Entre
/// evento y evento el descriptor duerme en `epoll` y no cuesta nada.
#[cfg(feature = "udev")]
// 0.1.0
pub fn watch_hardware(state: &mut BookosComp) {
    use smithay::reexports::calloop::generic::Generic;
    use smithay::reexports::calloop::{Interest, Mode, PostAction};
    use smithay::reexports::udev::MonitorBuilder;

    // Los subsistemas los declaran los widgets: si el panel no lleva el de
    // brillo, el kernel no nos despierta al mover la tecla. Antes la lista
    // estaba a fuego y cualquier evento releía las cuatro fuentes de sysfs.
    //
    // El shell incluye también `leds`: la tarjeta de brillo muestra el teclado.
    let mut subsistemas = state
        .shell
        .as_ref()
        .map(|s| s.subsistemas())
        .unwrap_or_default();
    // El aviso del cargador no depende de que el panel lleve la batería.
    if !subsistemas.contains(&"power_supply") {
        subsistemas.push("power_supply");
    }
    if subsistemas.is_empty() {
        tracing::debug!("ningún widget pide avisos de hardware");
        return;
    }
    let monitor = MonitorBuilder::new()
        .and_then(|m| {
            subsistemas
                .iter()
                .try_fold(m, |m, sub| m.match_subsystem(sub))
        })
        .and_then(|m| m.listen());
    let monitor = match monitor {
        Ok(monitor) => monitor,
        Err(err) => {
            // Sin esto el panel sigue funcionando, solo que al ritmo del reloj.
            tracing::warn!("sin avisos de hardware, el panel irá al minuto: {err}");
            return;
        }
    };

    escuchar_bateria(state);
    let source = Generic::new(monitor, Interest::READ, Mode::Level);
    let result = state
        .loop_handle
        .insert_source(source, |_, monitor, state| {
            // Hay que vaciar la cola sí o sí: la fuente es de nivel, así que un
            // evento sin leer volvería a despertarnos para siempre. Da igual
            // *qué* cambió — releer los cuatro ficheros de sysfs cuesta menos
            // que averiguarlo.
            let cambios = monitor.iter().count();
            if cambios > 0 {
                tracing::debug!(cambios, "aviso de hardware, releyendo el panel");
                // La batería la relee su hilo y avisa por `escuchar_bateria`;
                // aquí el panel solo recoge el enchufe y la caché que haya.
                bookos_shell::releer_bateria();
                refresh_panel(state);
                crate::multimedia::cargador(state);
                crate::atenuacion::bateria(state);
            }
            Ok(PostAction::Continue)
        });
    if let Err(err) = result {
        tracing::error!("no se pudo escuchar los cambios de hardware: {err}");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn la_proyeccion_centra_un_escritorio_mas_alto_en_un_monitor_mas_pequeno() {
        let (escala, margen) = super::encuadre_proyeccion((2880, 1800).into(), (1920, 1080).into());
        assert_eq!(escala, 0.6);
        assert_eq!(margen, (96, 0).into());

        let (escala, margen) = super::encuadre_proyeccion((1920, 1080).into(), (1280, 1024).into());
        assert_eq!(escala, 2.0 / 3.0);
        assert_eq!(margen, (0, 152).into());
    }

    #[test]
    fn cristal_del_fondo_prepara_solo_el_ultimo_fotograma_cuando_se_usa() {
        use super::consumir_fondo_cristal_pendiente;
        let mut pendiente = false;
        // Mil fotogramas de un fondo animado en modo Opaco, sin blur visible.
        for _ in 0..1000 {
            pendiente = true;
            assert!(!consumir_fondo_cristal_pendiente(&mut pendiente, false));
            assert!(pendiente);
        }
        // Al abrir un diálogo con blur o al reactivar Cristal, se actualiza
        // una sola vez. La siguiente salida ya usa esa misma textura.
        assert!(consumir_fondo_cristal_pendiente(&mut pendiente, true));
        assert!(!pendiente);
        assert!(!consumir_fondo_cristal_pendiente(&mut pendiente, true));
    }

    #[test]
    fn cristal_combina_cambios_de_fondo_y_forma_sin_dano_en_reposo() {
        use smithay::backend::renderer::utils::CommitCounter;
        let mut fondo = CommitCounter::default();
        let mut forma = CommitCounter::default();
        let inicial = super::combinar_commits_cristal(fondo, forma);
        fondo.increment();
        let cambiado = super::combinar_commits_cristal(fondo, forma);
        assert_ne!(inicial, cambiado);
        forma.increment();
        let cambiado_forma = super::combinar_commits_cristal(fondo, forma);
        assert_ne!(cambiado, cambiado_forma);
        assert_eq!(
            super::combinar_commits_cristal(fondo, forma),
            cambiado_forma
        );
    }

    #[test]
    fn la_isla_reconoce_la_ventana_de_su_app() {
        assert!(super::ventana_de_actividad(
            "com.bookos.player",
            "bookos-player"
        ));
        assert!(super::ventana_de_actividad(
            "com.bookos.player",
            "com.bookos.player"
        ));
        assert!(!super::ventana_de_actividad("com.bookos.player", "konsole"));
        assert!(!super::ventana_de_actividad(
            "com.bookos.player",
            "bookos-clock"
        ));
    }

    use super::escala_sugerida;

    #[test]
    fn esta_pantalla_pide_el_175_por_ciento() {
        // El Book5 Pro: 2880×1800 en 300×190 mm, leído con `--drm-info`. 175 %
        // es lo que se elige a mano en KDE en esta misma máquina, y es el caso
        // contra el que está calibrada la constante.
        assert_eq!(escala_sugerida((2880, 1800), (300, 190)), 1.75);
    }

    #[test]
    fn las_pantallas_normales_se_quedan_al_cien() {
        // Un portátil de 15,6" a 1080p y un monitor de 27" a 1440p: los dos
        // rondan los 110-140 DPI y no necesitan escalado. Si alguno de estos dos
        // sale a 1,25, el escritorio se ve enorme en media España.
        assert_eq!(escala_sugerida((1920, 1080), (345, 194)), 1.0);
        assert_eq!(escala_sugerida((2560, 1440), (597, 336)), 1.0);
    }

    #[test]
    fn el_4k_sube_segun_el_tamano_del_panel() {
        // El mismo número de píxeles pide cosas distintas según cuánto midan:
        // en 27" basta un cuarto más, en un portátil de 15,6" hace falta el
        // doble. Es justo lo que se pierde al cablear una escala fija.
        assert_eq!(escala_sugerida((3840, 2160), (597, 336)), 1.25);
        assert_eq!(escala_sugerida((3840, 2160), (345, 194)), 2.0);
    }

    #[test]
    fn sin_tamano_fisico_no_se_inventa_nada() {
        // Proyectores y algunas KVM anuncian 0×0. Deducir una escala de un dato
        // que no existe es peor que quedarse en la que siempre funciona.
        assert_eq!(escala_sugerida((1920, 1080), (0, 0)), 1.0);
        assert_eq!(escala_sugerida((0, 0), (300, 190)), 1.0);
    }

    #[test]
    fn siempre_sale_un_cuarto_exacto() {
        // De esto depende que los tamaños en lógicos caigan redondos. Se barren
        // pantallas plausibles en vez de un par de casos elegidos.
        for ancho in [1366, 1920, 2256, 2880, 3840] {
            for mm in [200, 250, 300, 345, 600] {
                let e = escala_sugerida((ancho, ancho * 10 / 16), (mm, mm * 10 / 16));
                assert_eq!(e * 4.0, (e * 4.0).round(), "{ancho}px en {mm}mm da {e}");
                assert!((1.0..=3.0).contains(&e));
            }
        }
    }

    #[test]
    fn deteccion_camara_ignora_daemons_y_solo_lectura() {
        assert!(super::es_daemon_camara("wireplumber", false));
        assert!(super::es_daemon_camara("v4l2-relayd", false));
        assert!(super::es_daemon_camara("pipewire-media-", false));
        assert!(!super::es_daemon_camara("firefox", true));
        assert!(!super::es_daemon_camara("pipewire", false));
        assert!(super::es_daemon_camara("pipewire", true));

        // O_RDONLY | O_NONBLOCK (02004000) -> solo sondeo, no captura
        assert!(!super::flags_son_captura("pos:\t0\nflags:\t02004000\n"));
        // O_RDWR | O_NONBLOCK (02004002) -> captura real
        assert!(super::flags_son_captura("pos:\t0\nflags:\t02004002\n"));
        assert!(!super::flags_son_captura(""));
    }

    #[test]
    fn clasificacion_nodos_pipewire() {
        use super::{TipoSensor, clasificar_nodo_pw};
        assert_eq!(
            clasificar_nodo_pw(Some("Video/Source"), None, Some("v4l2_input.pci")),
            Some(TipoSensor::Camara)
        );
        // La compartición de pantalla también anuncia Video/Source, pero no es cámara.
        assert_eq!(
            clasificar_nodo_pw(Some("Video/Source"), Some("Screen"), Some("bookos-screencast")),
            None
        );
        assert_eq!(
            clasificar_nodo_pw(Some("Video/Source"), None, Some("xdg-desktop-portal-1")),
            None
        );
        assert_eq!(
            clasificar_nodo_pw(Some("Audio/Source"), None, Some("alsa_input.pci")),
            Some(TipoSensor::Microfono)
        );
        assert_eq!(
            clasificar_nodo_pw(Some("Audio/Source/Virtual"), None, None),
            Some(TipoSensor::Microfono)
        );
        assert_eq!(
            clasificar_nodo_pw(
                Some("Audio/Source/Virtual"),
                None,
                Some("bookos-audio-compartido-1")
            ),
            None
        );
        assert_eq!(
            clasificar_nodo_pw(Some("Audio/Sink"), None, None),
            None
        );
        assert_eq!(
            clasificar_nodo_pw(Some("Stream/Output/Audio"), None, None),
            None
        );
    }

    #[test]
    fn respaldo_del_panel_agrupa_rafagas_sin_olvidar_la_ultima_peticion() {
        use super::{CadenciaSensores, PasoSensores};
        use std::time::{Duration, Instant};
        let t = Instant::now();
        let mut cadencia = CadenciaSensores::default();
        assert_eq!(cadencia.pedir(t), PasoSensores::Revisar);
        let fin = t + Duration::from_millis(250);
        assert_eq!(
            cadencia.pedir(t + Duration::from_millis(1)),
            PasoSensores::Programar(fin)
        );
        for n in 2..250 {
            assert_eq!(
                cadencia.pedir(t + Duration::from_millis(n)),
                PasoSensores::Esperar
            );
        }
        cadencia.registrar(fin);
        // Tras el timer de cola no queda otra alarma. Un tick aislado y tardío
        // se atiende en el acto, sin esperar otros 250 ms.
        assert!(!cadencia.armado);
        assert_eq!(
            cadencia.pedir(t + Duration::from_secs(60)),
            PasoSensores::Revisar
        );
    }

    #[test]
    fn monitor_privacidad_fusiona_peticiones_y_cierra_al_soltar() {
        let (tx, _rx) = smithay::reexports::calloop::channel::channel();
        let monitor = super::arrancar_monitor_privacidad(tx).expect("arranca hilo");
        // Varias peticiones seguidas no deben bloquear aunque el canal esté lleno.
        monitor.solicitar();
        monitor.solicitar();
        drop(monitor);
    }

    #[test]
    fn grafo_pipewire_atribuye_apps_sin_confundir_monitor_de_sink() {
        use super::{GrafoPrivacidad, InfoClientePw, NodoPw, TipoSensor, estado_sensores_pw};
        let mut grafo = GrafoPrivacidad::default();
        grafo.clientes.insert(
            10,
            InfoClientePw {
                app_name: "Discord".into(),
                app_id: "com.discordapp.Discord".into(),
                process_binary: "Discord".into(),
                ..Default::default()
            },
        );
        // Nodo micrófono Running -> enlace -> stream de Discord.
        grafo.nodos.insert(
            1,
            NodoPw {
                tipo: Some(TipoSensor::Microfono),
                media_class: "Audio/Source".into(),
                node_name: "alsa_input.pci".into(),
                activo: true,
                ..Default::default()
            },
        );
        grafo.nodos.insert(
            2,
            NodoPw {
                media_class: "Stream/Input/Audio".into(),
                app_name: "WEBRTC VoiceEngine".into(),
                client_id: Some(10),
                activo: true,
                ..Default::default()
            },
        );
        // Sink y stream monitor que NO deben salir como micrófono.
        grafo.sinks.insert(50);
        grafo.nodos.insert(
            51,
            NodoPw {
                media_class: "Stream/Input/Audio".into(),
                app_name: "Pavucontrol".into(),
                stream_monitor: true,
                activo: true,
                ..Default::default()
            },
        );
        grafo.enlaces.insert(100, (1, 2));
        grafo.enlaces.insert(101, (50, 51));

        let estado = estado_sensores_pw(&grafo);
        assert!(estado.microfono);
        assert!(!estado.camara);
        assert_eq!(estado.apps_microfono.len(), 1);
        assert_eq!(estado.apps_microfono[0].app_id, "com.discordapp.Discord");
        assert_eq!(estado.apps_microfono[0].nombre, "Discord");
    }

    #[test]
    fn grafo_pipewire_respaldo_camara_excluye_emision_pantalla_y_conserva_v4l2() {
        use super::{AppSensor, GrafoPrivacidad, InfoClientePw, NodoPw, TipoSensor, estado_sensores_pw};
        let mut grafo = GrafoPrivacidad::default();
        grafo.clientes.insert(
            10,
            InfoClientePw {
                app_name: "Cheese".into(),
                app_id: "org.gnome.Cheese".into(),
                process_binary: "cheese".into(),
                ..Default::default()
            },
        );
        grafo.nodos.insert(
            1,
            NodoPw {
                tipo: Some(TipoSensor::Camara),
                media_class: "Video/Source".into(),
                node_name: "v4l2_input.video0".into(),
                activo: true,
                ..Default::default()
            },
        );
        // Stream de cámara activo pero aún sin enlace explícito en PipeWire.
        grafo.nodos.insert(
            2,
            NodoPw {
                media_class: "Stream/Input/Video".into(),
                client_id: Some(10),
                activo: true,
                ..Default::default()
            },
        );

        // Caso 1: sin ninguna compartición de pantalla, el fallback sí atribuye la cámara.
        let sin_pantalla = estado_sensores_pw(&grafo);
        assert!(sin_pantalla.camara);
        assert_eq!(sin_pantalla.apps_camara.len(), 1);
        assert_eq!(sin_pantalla.apps_camara[0].nombre, "Cheese");

        // Caso 2: con una compartición de pantalla enlazada a OBS Studio, el fallback de
        // cámara sigue excluyendo el stream de pantalla y solo mantiene Cheese.
        grafo.clientes.insert(
            20,
            InfoClientePw {
                app_name: "OBS Studio".into(),
                app_id: "com.obsproject.Studio".into(),
                process_binary: "obs".into(),
                ..Default::default()
            },
        );
        grafo.nodos.insert(
            30,
            NodoPw {
                es_fuente_pantalla: true,
                media_class: "Video/Source".into(),
                node_name: "bookos-screencast".into(),
                activo: true,
                ..Default::default()
            },
        );
        grafo.nodos.insert(
            31,
            NodoPw {
                media_class: "Stream/Input/Video".into(),
                client_id: Some(20),
                activo: true,
                ..Default::default()
            },
        );
        grafo.enlaces.insert(200, (30, 31));

        let con_pantalla = estado_sensores_pw(&grafo);
        assert!(con_pantalla.camara);
        assert_eq!(con_pantalla.apps_camara.len(), 1);
        assert_eq!(con_pantalla.apps_camara[0].nombre, "Cheese");
        assert_eq!(con_pantalla.apps_pantalla_pw.len(), 1);
        assert_eq!(con_pantalla.apps_pantalla_pw[0].nombre, "OBS Studio");

        // Caso 3: el respaldo V4L2 cacheado en el grafo se conserva aunque entren eventos PW.
        grafo.respaldo_camara.push(AppSensor {
            nombre: "MPV".into(),
            app_id: "mpv".into(),
            binario: "mpv".into(),
            ..Default::default()
        });
        let con_respaldo = estado_sensores_pw(&grafo);
        assert!(con_respaldo.camara);
        assert!(con_respaldo.apps_camara.iter().any(|a| a.nombre == "MPV"));
    }

    #[test]
    fn componer_usos_fusiona_recursos_y_agrega_respaldo_si_faltan_apps() {
        use super::{AppSensor, EmisionResumen, EstadoSensores, componer_usos_privacidad};
        let sensores = EstadoSensores {
            camara: true,
            microfono: true,
            apps_camara: vec![AppSensor {
                nombre: "OBS Studio".into(),
                app_id: "com.obsproject.Studio".into(),
                binario: "obs".into(),
                ..Default::default()
            }],
            apps_microfono: vec![
                AppSensor {
                    nombre: "OBS Studio".into(),
                    app_id: "com.obsproject.Studio".into(),
                    binario: "obs".into(),
                    ..Default::default()
                },
                AppSensor {
                    nombre: "wf-recorder".into(),
                    binario: "wf-recorder".into(),
                    ..Default::default()
                },
            ],
            apps_pantalla_pw: Vec::new(),
        };
        let emisiones = vec![EmisionResumen {
            sesion: 3,
            app: "Discord".into(),
            app_id: "discord".into(),
            es_ventana: true,
        }];
        let usos = componer_usos_privacidad(
            bookos_shell::Privacidad {
                microfono: true,
                camara: true,
                pantalla: true,
            },
            &sensores,
            &emisiones,
            true,
        );
        // Discord (pantalla) + Grabación de pantalla (pantalla + micro absorbido) + OBS (cámara + micro)
        assert_eq!(usos.len(), 3);
        assert!(usos[0].pantalla);
        assert!(usos.iter().any(|u| u.nombre == "OBS Studio" && u.camara && u.microfono));
        assert!(usos.iter().any(|u| u.grabacion_local && u.microfono && u.pantalla));
        assert!(!usos.iter().any(|u| u.nombre == "wf-recorder"));

        // Sin nombres detectados pero con micrófono activo -> respaldo visible.
        let respaldo = componer_usos_privacidad(
            bookos_shell::Privacidad {
                microfono: true,
                camara: false,
                pantalla: false,
            },
            &EstadoSensores {
                microfono: true,
                ..Default::default()
            },
            &[],
            false,
        );
        assert_eq!(respaldo.len(), 1);
        assert!(respaldo[0].microfono);

        // Un placeholder genérico del portal ("Una aplicación" / "An app") se mejora desde PipeWire.
        let placeholder = componer_usos_privacidad(
            bookos_shell::Privacidad {
                microfono: false,
                camara: false,
                pantalla: true,
            },
            &EstadoSensores {
                apps_pantalla_pw: vec![AppSensor {
                    nombre: "Firefox".into(),
                    app_id: "firefox".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            &[EmisionResumen {
                sesion: 9,
                app: bookos_shell::t("Una aplicación", "An app").into(),
                app_id: String::new(),
                es_ventana: false,
            }],
            false,
        );
        assert_eq!(placeholder.len(), 1);
        assert_eq!(placeholder[0].nombre, "Firefox");
        assert_eq!(placeholder[0].app_id, "firefox");
    }
}

/// Sin el backend real no hay libudev enlazado. El panel se queda con el tick
/// del reloj, que para desarrollar anidado sobra.
#[cfg(not(feature = "udev"))]
// 0.1.0
pub fn watch_hardware(_state: &mut BookosComp) {}

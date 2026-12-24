//! La raya de gestos: dice que desde el borde de abajo se sube.
//!
//! Solo sale manejando con el dedo y con una ventana delante. Con el dock a la
//! vista hace de recordatorio y se va sola; escondido, se queda, porque
//! entonces es lo único que indica que ahí hay algo.

use std::time::{Duration, Instant};

use bookos_shell::tema::{M_SUAVE, Muelle};
use smithay::backend::renderer::element::{Id, Kind, solid::SolidColorRenderElement};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Physical, Point, Rectangle, Scale};

use crate::shell::{Barra, Visibilidad};
use crate::state::BookosComp;

const RECORDATORIO: Duration = Duration::from_secs(2);
/// La franja del borde donde tocar cuenta como buscar el gesto.
const FRANJA: f64 = 48.0;
/// Las marcas del dock acaban a 7 del borde: 3 de alto a 2 del borde deja aire
/// entre unas y otra.
const ALTO: f64 = 3.0;
const DEL_BORDE: f64 = 2.0;

pub struct Raya {
    alfa: Muelle,
    hasta: Option<Instant>,
    id: Id,
}

impl Default for Raya {
    fn default() -> Self {
        Self {
            alfa: Muelle::nuevo(0.0, M_SUAVE),
            hasta: None,
            id: Id::new(),
        }
    }
}

impl Raya {
    pub fn animando(&self) -> bool {
        !self.alfa.quieto()
    }
}

/// La enseña dos segundos. Al abrir una aplicación o tocar el borde de abajo.
pub fn recordar(state: &mut BookosComp) {
    if !state.cursor_oculto_por_toque {
        return;
    }
    let hasta = Instant::now() + RECORDATORIO;
    let sin_reloj = state.raya.hasta.is_none();
    state.raya.hasta = Some(hasta);
    state.needs_redraw = true;
    if !sin_reloj {
        return;
    }
    let programado =
        state
            .loop_handle
            .insert_source(Timer::from_deadline(hasta), |ahora, _, state| {
                match state.raya.hasta.filter(|h| *h > ahora) {
                    Some(h) => TimeoutAction::ToInstant(h),
                    None => {
                        state.raya.hasta = None;
                        state.needs_redraw = true;
                        TimeoutAction::Drop
                    }
                }
            });
    if let Err(err) = programado {
        tracing::warn!("no se pudo programar la retirada de la raya: {err}");
        state.raya.hasta = None;
    }
}

pub fn tocar(state: &mut BookosComp, punto: Point<f64, Logical>) {
    let abajo = crate::input::salida_tactil(state)
        .and_then(|o| state.space.output_geometry(o))
        .is_some_and(|r| punto.y >= f64::from(r.loc.y + r.size.h) - FRANJA);
    if abajo {
        recordar(state);
    }
}

fn toca(state: &BookosComp) -> bool {
    let Some(shell) = state.shell.as_ref() else {
        return false;
    };
    state.cursor_oculto_por_toque
        && !state.modo.kiosko()
        && state.vista_tactil.is_none()
        && !shell.esta_bloqueado()
        && !shell.hay_captura()
        && !shell.hay_conmutador()
        && !shell.emergente_tapa_la_pantalla()
        && !state.hay_pantalla_completa()
        && state.hay_ventana_delante()
        && (state.raya.hasta.is_some()
            || shell.visibilidad(Barra::Dock) == Visibilidad::Esquivando
                && !shell.barra_visible_tactil(Barra::Dock, false))
}

/// Se llama una vez por fotograma; en reposo no pide ninguno.
pub fn avanzar(state: &mut BookosComp, ahora: Instant) {
    let destino = if toca(state) { 1.0 } else { 0.0 };
    if state.raya.alfa.destino() != destino {
        state.raya.alfa.ir_a(destino);
    }
    if !state.raya.alfa.quieto() {
        state.raya.alfa.avanzar(ahora);
        state.needs_redraw = true;
    }
}

pub fn elemento(
    state: &BookosComp,
    pantalla: Rectangle<i32, Logical>,
    escala: f64,
) -> Option<SolidColorRenderElement> {
    let alfa = state.raya.alfa.valor().clamp(0.0, 1.0);
    if alfa <= 0.004 {
        return None;
    }
    let ancho = (f64::from(pantalla.size.w) * 0.1).clamp(72.0, 128.0);
    let rect: Rectangle<i32, Physical> = Rectangle::<f64, Logical>::new(
        (
            f64::from(pantalla.loc.x) + (f64::from(pantalla.size.w) - ancho) / 2.0,
            f64::from(pantalla.loc.y + pantalla.size.h) - ALTO - DEL_BORDE,
        )
            .into(),
        (ancho, ALTO).into(),
    )
    .to_physical_precise_round(Scale::from(escala));
    // El gris del HIG en los dos temas, no el color del texto: la ventana de
    // debajo puede ser oscura en tema claro, y en negro no se veía sobre
    // Konsole. Este da 3,3:1 sobre blanco y 4,7:1 sobre el fondo de Konsole.
    let c = bookos_shell::Color::from_rgb8(0x8e, 0x8e, 0x93);
    Some(SolidColorRenderElement::new(
        state.raya.id.clone(),
        rect,
        0,
        [c.r * alfa, c.g * alfa, c.b * alfa, alfa],
        Kind::Unspecified,
    ))
}

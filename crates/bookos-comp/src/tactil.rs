use std::time::{Duration, Instant};

use smithay::backend::input::TouchSlot;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point};

use crate::gestos::{Movimiento, Suelta, Velocidad};
use crate::shell::Barra;
use crate::state::BookosComp;

const TIEMPO_BARRA: Duration = Duration::from_secs(3);
const UMBRAL: f64 = 10.0;
const DOMINIO_HORIZONTAL: f64 = 1.25;
type Punto = Point<f64, Logical>;

fn pantalla_completa(state: &BookosComp) -> Option<bool> {
    let salida = crate::input::salida_tactil(state)?;
    // El panel y el dock pertenecen a la salida principal.
    (salida.current_location() == (0, 0).into()).then(|| state.hay_pantalla_completa_en(salida))
}

pub(crate) fn puede_revelar_barra(state: &BookosComp, barra: Barra) -> bool {
    let Some(completa) = pantalla_completa(state) else {
        return false;
    };
    state.vista_tactil.is_none()
        && !state.cuentagotas
        && !state.salvapantallas.activo()
        && state.shell.as_ref().is_some_and(|s| {
            !s.esta_bloqueado()
                && !s.hay_captura()
                && !s.barra_visible_tactil(barra, completa)
                && !s.hay_conmutador()
                && !s.emergente_tapa_la_pantalla()
        })
}

pub(crate) fn revelar_barra_si_oculta(state: &mut BookosComp, barra: Barra) -> bool {
    if !puede_revelar_barra(state, barra) {
        return false;
    }
    revelar_barra(state, barra);
    true
}

pub(crate) fn revelar_barra(state: &mut BookosComp, barra: Barra) {
    let Some(completa) = pantalla_completa(state) else {
        return;
    };
    let hasta = Instant::now() + TIEMPO_BARRA;
    let Some(shell) = state.shell.as_mut() else {
        return;
    };
    if shell.revelar_barra_tactil(barra, hasta, completa) {
        let resultado =
            state
                .loop_handle
                .insert_source(Timer::from_deadline(hasta), move |ahora, _, state| {
                    let siguiente = state
                        .shell
                        .as_mut()
                        .and_then(|s| s.caducar_barra_tactil(barra, ahora, TIEMPO_BARRA));
                    siguiente.map_or_else(
                        || {
                            state.needs_redraw = true;
                            TimeoutAction::Drop
                        },
                        TimeoutAction::ToInstant,
                    )
                });
        if let Err(err) = resultado {
            tracing::warn!(%err, "no se pudo programar la retirada de la barra táctil");
            shell.caducar_barra_tactil(barra, hasta, TIEMPO_BARRA);
        }
    }
    state.needs_redraw = true;
}

pub(crate) fn renovar_barra(state: &mut BookosComp, punto: Punto) {
    if let Some(shell) = state.shell.as_mut() {
        shell.renovar_barra_tactil(punto.x, punto.y, Instant::now() + TIEMPO_BARRA);
    }
}

/// Se deja pasar uno o dos dedos al cliente. Solo se cancela su secuencia
/// cuando tres dedos ya se han movido juntos en horizontal.
#[derive(Default)]
pub(crate) struct Contactos {
    dedos: Vec<(TouchSlot, Punto, Punto)>,
    escritorio: Option<Deslizamiento>,
    inicio_tiempo: u32,
    consumidos: bool,
}

struct Deslizamiento {
    progreso: f32,
    velocidad: Velocidad,
}

impl Contactos {
    pub fn apoyar(&mut self, slot: TouchSlot, punto: Punto, time: u32) -> bool {
        if let Some(d) = self.dedos.iter_mut().find(|(s, _, _)| *s == slot) {
            d.1 = punto;
            d.2 = punto;
        } else {
            self.dedos.push((slot, punto, punto));
        }
        if self.dedos.len() == 3 && !self.consumidos {
            // El gesto comienza al apoyar el tercer dedo, aunque los otros
            // dos ya estuvieran desplazando contenido dentro de la aplicación.
            self.reanclar(time);
        }
        self.consumidos
    }

    fn reanclar(&mut self, time: u32) {
        for (_, origen, actual) in &mut self.dedos {
            *origen = *actual;
        }
        self.inicio_tiempo = time;
    }

    pub(crate) fn es_dedo_unico(&self, slot: TouchSlot) -> bool {
        matches!(self.dedos.as_slice(), [(s, _, _)] if *s == slot)
    }

    fn puede_evaluar(&self) -> bool {
        self.escritorio.is_some() || (!self.consumidos && self.dedos.len() == 3)
    }

    fn actualizar(&mut self, slot: TouchSlot, punto: Punto) -> Option<usize> {
        let (indice, (_, _, actual)) = self
            .dedos
            .iter_mut()
            .enumerate()
            .find(|(_, (s, _, _))| *s == slot)?;
        if *actual == punto {
            return None;
        }
        *actual = punto;
        Some(indice)
    }

    fn mover(
        &mut self,
        slot: TouchSlot,
        punto: Punto,
        ancho: f64,
        time: u32,
    ) -> Option<(bool, f32)> {
        let indice = self.actualizar(slot, punto)?;
        if indice >= 3 || !self.puede_evaluar() {
            return None;
        }
        let [(_, a, x), (_, b, y), (_, c, z), ..] = self.dedos.as_slice() else {
            return None;
        };
        let deltas = [*x - *a, *y - *b, *z - *c];
        let d = (deltas[0] + deltas[1] + deltas[2]).downscale(3.0);
        let inicio = self.escritorio.is_none();
        // La intención es común a los tres dedos. El centro por sí solo
        // confunde una mano quieta (o un pellizco) y un dedo que se desplaza.
        // Después de reconocer el eje se puede corregir y volver hacia atrás.
        if inicio
            && !deltas.iter().all(|delta| {
                delta.x * d.x.signum() >= UMBRAL
                    && delta.x.abs() >= delta.y.abs() * DOMINIO_HORIZONTAL
            })
        {
            return None;
        }
        let progreso = (-d.x / (ancho.max(1.0) * 0.38)) as f32;
        // libinput entrega milisegundos u32: medir desde el inicio conserva el
        // orden de las muestras aunque el reloj dé la vuelta durante el gesto.
        let tiempo_us = u64::from(time.wrapping_sub(self.inicio_tiempo)) * 1000;
        let gesto = self.escritorio.get_or_insert_with(|| {
            let mut velocidad = Velocidad::default();
            velocidad.anotar(0, 0.0);
            Deslizamiento {
                progreso: 0.0,
                velocidad,
            }
        });
        gesto.progreso = progreso;
        gesto.velocidad.anotar(tiempo_us, progreso);
        self.consumidos = true;
        Some((inicio, progreso))
    }

    fn soltar(&mut self, slot: TouchSlot, time: u32) -> (bool, Option<Suelta>) {
        let consumido = self.consumidos;
        let nuestro = self.dedos.iter().take(3).any(|(s, _, _)| *s == slot);
        self.dedos.retain(|(s, _, _)| *s != slot);
        if self.dedos.is_empty() {
            self.consumidos = false;
        } else if self.escritorio.is_none() && !self.consumidos && self.dedos.len() == 3 {
            self.reanclar(time);
        }
        let suelta = nuestro.then(|| self.terminar(time, false)).flatten();
        (consumido, suelta)
    }

    fn terminar(&mut self, time: u32, cancelada: bool) -> Option<Suelta> {
        let mut gesto = self.escritorio.take()?;
        Some(Suelta {
            movimiento: Movimiento::Escritorio,
            progreso: gesto.progreso,
            velocidad: if cancelada {
                0.0
            } else {
                gesto.velocidad.al_soltar(u64::from(time.wrapping_sub(self.inicio_tiempo)) * 1000)
            },
            cancelada,
        })
    }
}

pub(crate) fn mover_escritorio(
    state: &mut BookosComp,
    slot: TouchSlot,
    punto: Punto,
    time: u32,
) -> bool {
    if !state.contactos.puede_evaluar() {
        // El cliente sigue recibiendo el toque. Si se apoya entonces un tercer
        // dedo, su nueva referencia debe usar las posiciones actuales.
        state.contactos.actualizar(slot, punto);
        return state.contactos.consumidos;
    }
    let habilitado = state.vista_tactil.is_none()
        && !state.modo.kiosko()
        && !state.cuentagotas
        && !state.salvapantallas.activo()
        && !state.shell.as_ref().is_some_and(|s| {
            s.esta_bloqueado() || s.hay_captura() || s.hay_conmutador() || s.hay_emergente()
        });
    let ancho = habilitado
        .then(|| crate::input::salida_tactil(state)
            .and_then(|o| state.space.output_geometry(o))
            .map(|r| f64::from(r.size.w)))
        .flatten()
        .filter(|ancho| *ancho > 0.0);
    if let Some(ancho) = ancho {
        if let Some((inicio, progreso)) = state.contactos.mover(slot, punto, ancho, time) {
            if inicio {
                crate::input::cancelar_toques_cliente(state, time);
                state.pointer_location = punto;
                crate::escritorios::agarrar_dedos(state);
            }
            crate::escritorios::seguir_dedos(state, progreso);
        }
    } else {
        state.contactos.actualizar(slot, punto);
        if let Some(suelta) = state.contactos.terminar(time, true) {
            crate::escritorios::soltar_dedos(state, suelta);
        }
        state.contactos.reanclar(time);
    }
    state.contactos.consumidos
}

pub(crate) fn soltar_escritorio(state: &mut BookosComp, slot: TouchSlot, time: u32) -> bool {
    let (consumido, suelta) = state.contactos.soltar(slot, time);
    if let Some(suelta) = suelta {
        crate::escritorios::soltar_dedos(state, suelta);
    }
    consumido
}

pub(crate) fn cancelar_escritorio(state: &mut BookosComp, time: u32) {
    if let Some(suelta) = state.contactos.terminar(time, true) {
        crate::escritorios::soltar_dedos(state, suelta);
    }
    state.contactos = Contactos::default();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_dedos_pasan_al_cliente_y_tres_cambian_de_escritorio() {
        let mut contactos = Contactos::default();
        let [a, b, c] = [0, 1, 2].map(|i| TouchSlot::from(Some(i)));
        for (slot, x) in [(a, 320.0), (b, 400.0)] {
            assert!(!contactos.apoyar(slot, (x, 400.0).into(), 0));
            assert!(
                contactos
                    .mover(slot, (x - 40.0, 400.0).into(), 1280.0, 50)
                    .is_none()
            );
        }
        assert!(!contactos.apoyar(c, (480.0, 400.0).into(), 90));
        assert!(
            contactos
                .mover(a, (240.0, 400.0).into(), 1280.0, 100)
                .is_none()
        );
        assert!(
            contactos
                .mover(b, (320.0, 400.0).into(), 1280.0, 110)
                .is_none()
        );
        assert!(matches!(
            contactos.mover(c, (440.0, 400.0).into(), 1280.0, 120),
            Some((true, progreso)) if progreso > 0.0
        ));
        let suelta = match contactos.soltar(a, 150) {
            (true, Some(s)) => s,
            otro => panic!("se esperaba suelta al levantar el primero: {otro:?}"),
        };
        assert!(suelta.velocidad > 0.0, "el gesto rápido conserva velocidad inicial");
        assert!(matches!(contactos.soltar(b, 150), (true, None)));
        assert!(matches!(contactos.soltar(c, 150), (true, None)));
        assert!(!contactos.apoyar(a, (320.0, 400.0).into(), 200));
    }

    #[test]
    fn el_tercer_dedo_no_hereda_el_desplazamiento_de_un_scroll() {
        let mut contactos = Contactos::default();
        let [a, b, c] = [0, 1, 2].map(|i| TouchSlot::from(Some(i)));
        assert!(!contactos.apoyar(a, (100.0, 300.0).into(), 10));
        assert!(contactos.es_dedo_unico(a));
        assert!(!contactos.apoyar(b, (200.0, 300.0).into(), 11));
        assert!(!contactos.es_dedo_unico(a));
        assert!(!contactos.puede_evaluar());
        // En producción la ruta de uno o dos dedos solo actualiza la posición.
        contactos.actualizar(a, (150.0, 300.0).into());
        contactos.actualizar(b, (250.0, 300.0).into());
        assert!(!contactos.apoyar(c, (350.0, 300.0).into(), 20));
        for (slot, x) in [(a, 150.0), (b, 250.0), (c, 350.0)] {
            assert!(contactos.mover(slot, (x + 2.0, 300.0).into(), 1000.0, 30).is_none());
        }
        assert!(!contactos.consumidos);
        assert!(contactos.mover(a, (165.0, 300.0).into(), 1000.0, 40).is_none());
        assert!(contactos.mover(b, (265.0, 300.0).into(), 1000.0, 40).is_none());
        assert!(matches!(
            contactos.mover(c, (365.0, 300.0).into(), 1000.0, 40),
            Some((true, progreso)) if progreso < 0.0
        ));
    }

    #[test]
    fn un_dedo_rapido_no_convierte_pellizco_o_scroll_en_cambio_de_escritorio() {
        let mut contactos = Contactos::default();
        let [a, b, c] = [0, 1, 2].map(|i| TouchSlot::from(Some(i)));
        for (slot, x) in [(a, 100.0), (b, 200.0), (c, 300.0)] {
            contactos.apoyar(slot, (x, 300.0).into(), 10);
        }
        assert!(contactos.mover(a, (160.0, 300.0).into(), 1000.0, 20).is_none());
        assert!(contactos.mover(b, (202.0, 300.0).into(), 1000.0, 20).is_none());
        assert!(contactos.mover(c, (302.0, 300.0).into(), 1000.0, 20).is_none());
        assert!(contactos.mover(b, (221.0, 331.0).into(), 1000.0, 30).is_none());
        assert!(contactos.mover(c, (321.0, 300.0).into(), 1000.0, 30).is_none());
        assert!(!contactos.consumidos);
        assert!(contactos.mover(b, (233.0, 331.0).into(), 1000.0, 30).is_none());
        assert!(matches!(contactos.soltar(c, 40), (false, None)));
    }

    #[test]
    fn un_cuarto_contacto_no_avanza_el_gesto_y_el_reloj_puede_dar_la_vuelta() {
        let mut contactos = Contactos::default();
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| TouchSlot::from(Some(i)));
        let inicio = u32::MAX - 25;
        for (slot, x) in [(a, 100.0), (b, 200.0), (c, 300.0)] {
            contactos.apoyar(slot, (x, 300.0).into(), inicio);
        }
        for (slot, x) in [(a, 80.0), (b, 180.0)] {
            assert!(contactos.mover(slot, (x, 300.0).into(), 1000.0, u32::MAX - 5).is_none());
        }
        let Some((true, avance)) = contactos.mover(c, (280.0, 300.0).into(), 1000.0, u32::MAX - 5) else {
            panic!("debe comenzar el barrido");
        };
        assert!(contactos.apoyar(d, (400.0, 300.0).into(), u32::MAX - 3));
        assert!(contactos.mover(d, (450.0, 300.0).into(), 1000.0, 2).is_none());
        assert!(contactos.mover(a, (80.0, 300.0).into(), 1000.0, 2).is_none());
        assert_eq!(contactos.escritorio.as_ref().unwrap().progreso, avance);
        assert!(matches!(contactos.soltar(d, 3), (true, None)));
        let (_, suelta) = contactos.soltar(c, 5);
        let suelta = suelta.expect("solo uno de los tres dedos puede terminar el gesto");
        assert!(suelta.velocidad > 0.0 && suelta.velocidad < 2.0);
        assert!(matches!(contactos.soltar(a, 6), (true, None)));
        assert!(matches!(contactos.soltar(b, 7), (true, None)));
    }

    #[test]
    fn barrido_rapido_de_tres_dedos_en_un_solo_paso_conserva_impulso() {
        let mut contactos = Contactos::default();
        let [a, b, c] = [0, 1, 2].map(|i| TouchSlot::from(Some(i)));
        contactos.apoyar(a, (400.0, 400.0).into(), 100);
        contactos.apoyar(b, (450.0, 400.0).into(), 105);
        contactos.apoyar(c, (500.0, 400.0).into(), 110);
        contactos.mover(a, (360.0, 400.0).into(), 1000.0, 120);
        contactos.mover(b, (410.0, 400.0).into(), 1000.0, 120);
        assert!(contactos.mover(c, (460.0, 400.0).into(), 1000.0, 120).is_some());
        let (_, suelta) = contactos.soltar(a, 125);
        let suelta = suelta.expect("debe emitir suelta");
        assert!(suelta.velocidad > 1.0, "velocidad={}", suelta.velocidad);
    }

    #[test]
    fn apoyar_slot_repetido_actualiza_origen() {
        let mut contactos = Contactos::default();
        let a = TouchSlot::from(Some(0));
        assert!(!contactos.apoyar(a, (100.0, 100.0).into(), 10));
        assert!(!contactos.apoyar(a, (500.0, 500.0).into(), 20));
        assert_eq!(contactos.dedos.len(), 1);
        assert_eq!(contactos.dedos[0].1, Point::from((500.0, 500.0)));
    }

    #[test]
    fn ancho_cero_no_produce_infinito_y_cuatro_a_tres_reancora() {
        let mut contactos = Contactos::default();
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| TouchSlot::from(Some(i)));
        for (slot, x) in [(a, 100.0), (b, 200.0), (c, 300.0), (d, 400.0)] {
            contactos.apoyar(slot, (x, 300.0).into(), 10);
        }
        // Mover los 4 dedos no dispara gesto; al soltar el 4.º se reanclan los 3.
        for (slot, x) in [(a, 160.0), (b, 260.0), (c, 360.0), (d, 460.0)] {
            assert!(contactos.mover(slot, (x, 300.0).into(), 0.0, 20).is_none());
        }
        assert!(matches!(contactos.soltar(d, 25), (false, None)));
        assert_eq!(contactos.dedos.len(), 3);
        // Un desplazamiento minúsculo tras soltar el 4.º no hereda los 60 px previos.
        assert!(contactos.mover(a, (162.0, 300.0).into(), 0.0, 30).is_none());
        // Si los 3 superan el umbral incluso con ancho=0.0, el progreso es finito.
        contactos.mover(a, (140.0, 300.0).into(), 0.0, 40);
        contactos.mover(b, (240.0, 300.0).into(), 0.0, 40);
        let (_, progreso) = contactos
            .mover(c, (340.0, 300.0).into(), 0.0, 40)
            .expect("gesto iniciado");
        assert!(progreso.is_finite());
    }
}

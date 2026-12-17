//! La fecha y la hora, a la derecha del panel.
//!
//! Va con la fecha delante —`15/8/26 1:54`— como el plasmoide `bookos-clock` y
//! como la referencia del panel: en un portátil la fecha se mira tanto como la
//! hora, y ponerla aquí ahorra abrir el calendario para saber en qué día vives.

use std::time::{Duration, Instant};

use iced_widget::{container, text};

use crate::state::local_tm;
use crate::tema;
use crate::view::{PanelElement, TEXT};
use crate::widget::Widget;

pub struct Reloj {
    texto: String,
    /// Cuándo cambió el texto, para que el minuto nuevo entre subiendo.
    cambio: Option<Instant>,
}

impl Reloj {
    // 0.1.0
    pub fn new() -> Self {
        Self {
            texto: ahora(),
            cambio: None,
        }
    }

    fn progreso_cambio(&self) -> Option<f32> {
        if tema::efectos_reducidos() {
            return None;
        }
        let pasado = self.cambio?.elapsed();
        (pasado < tema::D_TARJETA).then(|| tema::fraccion(pasado, tema::D_TARJETA))
    }
}

/// Lo que sube el texto nuevo al cambiar de minuto.
const SUBIDA: f32 = 6.0;

/// El reloj va en seminegrita y un punto más grande que el resto del panel: es
/// lo que más se mira de la barra, y en la referencia de Plasma es lo que
/// ancla el lado derecho. Los mismos 14/Semibold que el título de fila y los
/// botones del sistema de diseño.
const TAMANO: f32 = 14.0;
// 0.1.0
fn fuente() -> iced_core::Font {
    iced_core::Font {
        weight: iced_core::font::Weight::Semibold,
        ..iced_core::Font::DEFAULT
    }
}

/// `d/M/yy H:mm`, el formato del plasmoide: la hora **sin** cero delante,
/// `1:54` y no `01:54`, como la fecha.
// 0.1.0
fn ahora() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let segundos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (h, m, anio, mes, dia) = local_tm(segundos);
    let anio_corto = (1900 + anio).rem_euclid(100);
    format!("{dia}/{}/{anio_corto:02} {h}:{m:02}", mes + 1)
}

impl Widget for Reloj {
    // 0.1.0
    fn nombre(&self) -> &'static str {
        "reloj"
    }

    fn accesible(&self) -> (&'static str, String) {
        (crate::emergente::t("Reloj", "Clock"), self.texto.clone())
    }

    // 0.1.0
    fn refrescar(&mut self) -> bool {
        let texto = ahora();
        if texto == self.texto {
            return false;
        }
        self.texto = texto;
        self.cambio = (!tema::efectos_reducidos()).then(Instant::now);
        true
    }

    // 0.1.0
    fn animando(&self) -> bool {
        self.progreso_cambio().is_some()
    }

    /// Despierta en el cambio de minuto, no una vez por segundo.
    ///
    /// Son 59 despertares menos por minuto. Cada uno saca a la CPU de su
    /// C-state, y ese goteo es justo lo que arruina la autonomía en reposo.
    // 0.1.0
    fn proxima_alarma(&self) -> Option<Duration> {
        use std::time::{SystemTime, UNIX_EPOCH};
        let d = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Some(Duration::from_secs(60) - Duration::new(d.as_secs() % 60, d.subsec_nanos()))
    }

    /// Lo que ocupa su texto: "15/8/26 19:23" son trece caracteres.
    // 0.1.0
    fn ancho(&self) -> f32 {
        crate::widget::ancho_con_fuente(&self.texto, TAMANO, fuente())
    }

    // 0.1.0
    fn ver(&self) -> PanelElement<'_> {
        let t = self
            .progreso_cambio()
            .map_or(1.0, |p| tema::C_ENTRADA.eval(p));
        let mut color = TEXT();
        color.a *= t;
        // El relleno de arriba es el doble de lo que se quiere bajar el texto:
        // la fila centra el elemento entero en vertical, así que la mitad del
        // relleno se come subiendo la caja.
        container(
            text(self.texto.clone())
                .size(TAMANO)
                .font(fuente())
                .color(color),
        )
        .padding(iced_core::Padding::ZERO.top(2.0 * SUBIDA * (1.0 - t)))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn efectos_reducidos_detiene_animacion_de_cambio_de_minuto() {
        struct Guardia(bool);
        impl Drop for Guardia {
            fn drop(&mut self) {
                tema::aplicar_efectos_reducidos(self.0);
            }
        }
        let _guardia = Guardia(tema::efectos_reducidos());
        tema::aplicar_efectos_reducidos(false);

        let reloj = Reloj {
            texto: "1/1/26 0:00".into(),
            cambio: Some(Instant::now()),
        };
        assert!(reloj.progreso_cambio().is_some());
        assert!(reloj.animando());

        tema::aplicar_efectos_reducidos(true);
        assert!(reloj.progreso_cambio().is_none());
        assert!(!reloj.animando());
    }
}

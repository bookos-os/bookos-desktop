//! Indicadores de privacidad activos en la sesión: un anillo con un arco por
//! cada cosa que graba (micrófono naranja, cámara verde, pantalla morada).
//!
//! Vive en su propio widget para poder colocarlo junto al indicador de
//! escritorios y permitir que el usuario cambie su posición en el panel sin
//! poder quitarlo. Cuando no hay ningún sensor activo ocupa `0.0` px para no
//! dejar un hueco vacío.

use iced_core::Length;
use iced_widget::container;

use crate::icono::{self, Icono};
use crate::tema;

use crate::view::PanelElement;
use crate::widget::Widget;

/// Indicadores de privacidad activos en la sesión.
// añadido en la 0.2.4
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Privacidad {
    pub microfono: bool,
    pub camara: bool,
    pub pantalla: bool,
}

impl Privacidad {
    // añadido en la 0.2.4
    pub fn cuantos(self) -> usize {
        usize::from(self.microfono) + usize::from(self.camara) + usize::from(self.pantalla)
    }
}

const COLOR_MICRO: &str = "#FF9F0A";
const COLOR_CAMARA: &str = "#30D158";
const COLOR_PANTALLA: &str = "#BF5AF2";

/// El anillo: un arco de color por cada cosa que graba, repartidos a partes
/// iguales, y un punto blanco en el centro. No dibuja un micrófono ni una
/// cámara: el color ya lo dice, y tres glifos seguidos ocupaban media barra.
// modified 0.2.4 -- anillo en vez de puntos sueltos
fn anillo(estado: Privacidad) -> String {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let colores: Vec<&str> = [
        (estado.microfono, COLOR_MICRO),
        (estado.camara, COLOR_CAMARA),
        (estado.pantalla, COLOR_PANTALLA),
    ]
    .into_iter()
    .filter_map(|(activo, color)| activo.then_some(color))
    .collect();
    const R: f32 = 7.2;
    // Hueco entre arcos, en radianes: con menos, las puntas redondas se tocan.
    const HUECO: f32 = 0.42;
    let n = colores.len() as f32;
    let arcos: String = match colores.as_slice() {
        [solo] => format!(
            r#"<circle cx="12" cy="12" r="{R}" fill="none" stroke="{solo}" stroke-width="3.6"/>"#
        ),
        _ => colores
            .iter()
            .enumerate()
            .map(|(i, color)| {
                let a0 = -FRAC_PI_2 + i as f32 * TAU / n + HUECO / 2.0;
                let a1 = -FRAC_PI_2 + (i + 1) as f32 * TAU / n - HUECO / 2.0;
                let (x0, y0) = (12.0 + R * a0.cos(), 12.0 + R * a0.sin());
                let (x1, y1) = (12.0 + R * a1.cos(), 12.0 + R * a1.sin());
                let grande = u8::from(a1 - a0 > std::f32::consts::PI);
                format!(
                    r#"<path d="M{x0:.2} {y0:.2}A{R} {R} 0 {grande} 1 {x1:.2} {y1:.2}" fill="none" stroke="{color}" stroke-width="3.6" stroke-linecap="round"/>"#
                )
            })
            .collect(),
    };
    let [r, g, b, _] = if tema::es_claro() {
        tema::texto()
    } else {
        iced_core::Color::WHITE
    }
    .into_rgba8();
    let punto = format!("#{r:02x}{g:02x}{b:02x}");
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">{arcos}<circle cx="12" cy="12" r="2.4" fill="{punto}"/></svg>"##
    )
}

/// Widget del panel que muestra qué está grabando.
pub struct Indicador {
    estado: Privacidad,
    /// El último anillo dibujado. Se conserva mientras encoge al apagarse
    /// todo, para que se vaya con sus colores.
    icono: Option<Icono>,
    /// 0 oculto, 1 entero. Entra con rebote y abre su hueco en el panel.
    presencia: tema::Transicion,
}

impl Indicador {
    pub fn new() -> Self {
        Self {
            estado: Privacidad::default(),
            icono: None,
            presencia: tema::Transicion::nueva(0.0, tema::M_REBOTE),
        }
    }

    fn visible(&self) -> f32 {
        self.presencia.valor().clamp(0.0, 1.0)
    }
}

impl Widget for Indicador {
    fn nombre(&self) -> &'static str {
        "privacidad"
    }

    fn accesible(&self) -> (&'static str, String) {
        let mut activos = Vec::new();
        if self.estado.microfono {
            activos.push(crate::emergente::t("micrófono activo", "microphone active"));
        }
        if self.estado.camara {
            activos.push(crate::emergente::t("cámara activa", "camera active"));
        }
        if self.estado.pantalla {
            activos.push(crate::emergente::t(
                "compartiendo pantalla",
                "screen sharing active",
            ));
        }
        (
            crate::emergente::t("Privacidad", "Privacy"),
            activos.join(", "),
        )
    }

    fn refrescar(&mut self) -> bool {
        false
    }

    fn aplicar_tema(&mut self) {
        if self.estado.cuantos() > 0 {
            self.icono = Some(icono::desde_svg(&anillo(self.estado)));
        }
    }

    // modified 0.2.4 -- anillo que entra y sale con muelle
    fn privacidad(&mut self, estado: Privacidad) -> bool {
        if self.estado == estado {
            return false;
        }
        self.estado = estado;
        let hay = estado.cuantos() > 0;
        if hay {
            self.icono = Some(icono::desde_svg(&anillo(estado)));
        }
        let destino = if hay { 1.0 } else { 0.0 };
        if tema::efectos_reducidos() {
            self.presencia.fijar(destino);
        } else {
            self.presencia.ir_a(destino);
        }
        true
    }

    fn animando(&self) -> bool {
        self.presencia.animando()
    }

    /// El de ahora, no el final: los vecinos se apartan a la vez que crece.
    fn ancho(&self) -> f32 {
        let v = self.visible();
        if v < 0.01 || self.icono.is_none() {
            0.0
        } else {
            tema::ICONO_PANEL * v
        }
    }

    fn ver(&self) -> PanelElement<'_> {
        let (Some(ic), v) = (&self.icono, self.visible()) else {
            return crate::widget::vacio();
        };
        if v < 0.01 {
            return crate::widget::vacio();
        }
        // Escala con el muelle (rebota un poco por encima de 1 al entrar); sin
        // tinte, que los colores son el mensaje.
        let lado = tema::ICONO_PANEL * self.presencia.valor().max(0.0);
        let Icono::Svg(handle) = ic else {
            return crate::widget::vacio();
        };
        container(
            iced_widget::svg(handle.clone())
                .width(Length::Fixed(lado))
                .height(Length::Fixed(lado))
                .opacity(v),
        )
        .center_x(Length::Fixed(self.ancho()))
        .center_y(Length::Fixed(tema::ICONO_PANEL))
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_indicadores_no_ocupa_sitio() {
        let ind = Indicador::new();
        assert_eq!(ind.ancho(), 0.0);
    }

    #[test]
    fn con_indicadores_ocupa_sitio_y_solo_repinta_si_cambia() {
        let previo = tema::efectos_reducidos();
        tema::aplicar_efectos_reducidos(true);
        let mut ind = Indicador::new();
        let uno = Privacidad {
            camara: true,
            ..Default::default()
        };
        assert!(ind.privacidad(uno));
        assert!(!ind.privacidad(uno));
        let ancho_uno = ind.ancho();
        assert!(ind.privacidad(Privacidad::default()));
        let ancho_ninguno = ind.ancho();
        tema::aplicar_efectos_reducidos(previo);
        assert_eq!(ancho_uno, tema::ICONO_PANEL);
        assert_eq!(ancho_ninguno, 0.0);
    }

    /// Un arco por cada cosa activa; con una sola, círculo entero.
    #[test]
    fn el_anillo_lleva_un_arco_por_sensor() {
        let tres = anillo(Privacidad {
            microfono: true,
            camara: true,
            pantalla: true,
        });
        assert_eq!(tres.matches("<path").count(), 3);
        let uno = anillo(Privacidad {
            microfono: true,
            ..Default::default()
        });
        assert!(uno.contains(COLOR_MICRO) && !uno.contains("<path"));
    }
}

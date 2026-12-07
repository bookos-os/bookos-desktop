//! El brillo de la pantalla.
//!
//! Solo el icono: el nivel se ve en la tarjeta y en el aviso al cambiarlo. Con
//! el automático de la pantalla puesto —y un sensor que lo haga posible— el sol
//! lleva una «A» en lugar del núcleo, que es como se dice «brillo automático»
//! en los sistemas móviles.

use crate::state::read_brightness;
use crate::tema;
use crate::view::{PanelElement, TEXT};
use crate::widget::{Capas, Entrada, Widget};

pub struct Brillo {
    /// Si se puede leer el brillo. El nivel en sí no se guarda: no se dibuja.
    legible: bool,
    /// Tercio del nivel (0, 1 o 2): lo único del nivel que cambia el dibujo.
    tercio: u8,
    automatico: bool,
    /// Se mira una vez: un sensor de luz no aparece ni desaparece con la
    /// sesión abierta, y mirarlo es recorrer `/sys/bus/iio/devices`.
    sensor: bool,
    /// Rayos, sol macizo y sol con la «A» calada.
    // 0.2.4
    capas: Option<Capas>,
}

impl Brillo {
    // 0.1.0
    pub fn new() -> Self {
        let sensor = crate::retroiluminacion::hay_sensor_luz();
        let automatico = sensor && crate::retroiluminacion::automatico().pantalla;
        let nivel = read_brightness();
        let tercio = tercio(nivel);
        let mut capas = Capas::nuevas(&[
            ("panel/rayos", Entrada::Funde),
            ("panel/sol", Entrada::Funde),
            ("panel/sol-auto", Entrada::Funde),
        ]);
        if let Some(c) = &mut capas {
            c.ir_a(&destinos(automatico, tercio), false);
        }
        Self {
            legible: nivel.is_some(),
            tercio,
            automatico,
            sensor,
            capas,
        }
    }

    // 0.1.0
    fn color(&self) -> iced_core::Color {
        if self.legible { TEXT() } else { tema::texto2() }
    }
}

/// Opacidad de rayos, sol y sol con «A». Los rayos dicen el nivel, de tenue a
/// enteros: el sol mide siempre lo mismo. Con el automático la «A» sustituye al
/// núcleo; el nivel sigue en los rayos, que ahora cambian solos.
// modified 0.2.4 -- capas; los rayos siguen al nivel también en automático
fn destinos(automatico: bool, tercio: u8) -> [f32; 3] {
    let rayos = [crate::widget::TENUE, 0.64, 1.0][tercio.min(2) as usize];
    if automatico {
        [rayos, 0.0, 1.0]
    } else {
        [rayos, 1.0, 0.0]
    }
}

fn tercio(nivel: Option<u8>) -> u8 {
    match nivel {
        Some(0..=33) => 0,
        Some(34..=66) => 1,
        _ => 2,
    }
}

impl Widget for Brillo {
    // 0.1.0
    fn nombre(&self) -> &'static str {
        "brillo"
    }

    fn accesible(&self) -> (&'static str, String) {
        let valor = match crate::state::read_brightness() {
            Some(p) if self.automatico => {
                format!("{p} %, {}", crate::emergente::t("automático", "automatic"))
            }
            Some(p) => format!("{p} %"),
            None => "—".into(),
        };
        (crate::emergente::t("Brillo", "Brightness"), valor)
    }

    // 0.1.0
    fn subsistemas(&self) -> &'static [&'static str] {
        &["backlight"]
    }

    /// `true` solo si cambia el dibujo: cambiar de tercio sí, cada paso de la
    /// rampa del automático no (un repintado del panel entero por un sol que se
    /// ve igual).
    // 0.1.0
    fn refrescar(&mut self) -> bool {
        let nivel = read_brightness();
        let legible = nivel.is_some();
        let automatico = self.sensor && crate::retroiluminacion::automatico().pantalla;
        let tercio = tercio(nivel);
        if (legible, automatico, tercio) == (self.legible, self.automatico, self.tercio) {
            return false;
        }
        self.legible = legible;
        self.automatico = automatico;
        self.tercio = tercio;
        if let Some(c) = &mut self.capas {
            c.ir_a(&destinos(automatico, tercio), true);
        }
        true
    }

    // 0.1.0
    fn animando(&self) -> bool {
        self.capas.as_ref().is_some_and(Capas::animando)
    }

    // 0.1.0
    fn ancho(&self) -> f32 {
        tema::ICONO_PANEL
    }

    // 0.1.0
    fn ver(&self) -> PanelElement<'_> {
        self.capas
            .as_ref()
            .map(|c| c.ver(self.color()))
            .unwrap_or_else(crate::widget::vacio)
    }
}

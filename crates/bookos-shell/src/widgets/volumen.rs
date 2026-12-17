//! Volumen almacenado por el cliente del servicio compartido.

use crate::tema;
use crate::view::{PanelElement, TEXT};
use crate::widget::{Capas, Entrada, TENUE, Widget};

pub struct Volumen {
    /// De 0 a 100. `None` mientras no se haya podido leer: sin PipeWire
    /// delante, el widget no se dibuja en vez de mentir con un 0 %.
    nivel: Option<u8>,
    silenciado: bool,
    /// Altavoz, tres ondas y el aspa del silencio.
    // 0.2.4
    capas: Option<Capas>,
    /// Ya se ha dibujado una vez: la primera lectura se planta sin animar.
    dibujado: bool,
}

impl Volumen {
    // 0.1.0
    pub fn new() -> Self {
        let mut v = Self {
            nivel: None,
            silenciado: false,
            capas: Capas::nuevas(&[
                ("panel/altavoz", Entrada::Funde),
                ("panel/onda-1", Entrada::Funde),
                ("panel/onda-2", Entrada::Funde),
                ("panel/onda-3", Entrada::Funde),
                ("panel/silencio", Entrada::Brota),
            ]),
            dibujado: false,
        };
        v.releer();
        v
    }

    /// Guarda lo leído y elige el icono. `true` si cambió algo que se ve.
    // 0.1.0
    fn aplicar(&mut self, nivel: u8, silenciado: bool) -> bool {
        let escalon = |n: u8, s: bool| -> u8 {
            if s || n == 0 {
                0
            } else if n < 34 {
                1
            } else if n < 67 {
                2
            } else {
                3
            }
        };
        let antes = self.nivel.map(|n| escalon(n, self.silenciado));
        let despues = Some(escalon(nivel, silenciado));
        if Some(nivel) == self.nivel && silenciado == self.silenciado {
            return false;
        }
        self.nivel = Some(nivel);
        self.silenciado = silenciado;
        if antes != despues || silenciado != (antes == Some(0)) || !self.dibujado {
            self.actualizar_capas();
            return true;
        }
        false
    }

    /// Silenciado en gris: es la misma señal que da el plasmoide, y se
    /// distingue del aspa a distancia de un vistazo.
    // 0.1.0
    fn color(&self) -> iced_core::Color {
        if self.nivel.is_none() || self.silenciado {
            tema::texto2()
        } else {
            TEXT()
        }
    }

    // 0.1.0
    fn releer(&mut self) -> bool {
        if let Some((nivel, silenciado)) = consultar("@DEFAULT_AUDIO_SINK@") {
            self.aplicar(nivel, silenciado)
        } else {
            let changed = self.nivel.take().is_some() || !self.dibujado;
            // El widget permanece visible aunque PipeWire aún no tenga una
            // salida: el icono atenuado explica que no hay dispositivo, en vez
            // de hacer desaparecer un control del panel.
            self.actualizar_capas();
            changed
        }
    }

    /// Cuatro escalones: silencio (o a cero) con el aspa, y una, dos o tres
    /// ondas por debajo del 34 %, del 67 % y por encima. Las que faltan quedan
    /// tenues, como el hueco de la batería. Mover el volumen dentro del mismo
    /// escalón no cambia ningún destino y no anima nada.
    // modified 0.2.4 -- capas y tres ondas; antes cruzaba cuatro iconos
    fn actualizar_capas(&mut self) {
        let onda = |encendida: bool| if encendida { 1.0 } else { TENUE };
        let destinos = match (self.silenciado, self.nivel.unwrap_or(0)) {
            (true, _) | (_, 0) => [1.0, 0.0, 0.0, 0.0, 1.0],
            (_, n) => [1.0, 1.0, onda(n >= 34), onda(n >= 67), 0.0],
        };
        let animar = std::mem::replace(&mut self.dibujado, true);
        if let Some(c) = &mut self.capas {
            c.ir_a(&destinos, animar);
        }
    }
}

impl Widget for Volumen {
    // 0.1.0
    fn nombre(&self) -> &'static str {
        "volumen"
    }

    fn accesible(&self) -> (&'static str, String) {
        let valor = match self.nivel {
            _ if self.silenciado => crate::emergente::t("Silenciado", "Muted").to_string(),
            Some(n) => format!("{n} %"),
            None => "—".into(),
        };
        (crate::emergente::t("Volumen", "Volume"), valor)
    }

    // 0.1.0
    fn esperar_arranque(&mut self) {
        self.releer();
    }

    // 0.1.0
    fn refrescar(&mut self) -> bool {
        self.releer()
    }

    /// Por lo mismo que en el bluetooth: sin icono no se dibuja nada, así que
    /// tampoco puede ocupar sitio ni recibir clics.
    // 0.1.0
    fn ancho(&self) -> f32 {
        tema::ICONO_PANEL
    }

    /// Solo el icono, como el plasmoide en su forma compacta: el número vive en
    /// el emergente, y una fila de porcentajes seguidos —brillo, volumen,
    /// batería— se lee peor que un icono que ya dice el nivel por su forma.
    // 0.1.0
    fn ver(&self) -> PanelElement<'_> {
        match &self.capas {
            Some(c) => c.ver(self.color()),
            None => crate::widget::vacio(),
        }
    }

    // 0.1.0
    fn animando(&self) -> bool {
        self.capas.as_ref().is_some_and(Capas::animando)
    }
}

/// Lee la copia en memoria, sin esperar al servicio.
// 0.1.0
pub(crate) fn consultar(destino: &str) -> Option<(u8, bool)> {
    bookos_system::volume(destino == "@DEFAULT_AUDIO_SOURCE@")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aplicar_devuelve_false_dentro_del_mismo_tramo_visual() {
        let mut v = Volumen::new();
        assert!(v.aplicar(50, false));
        assert!(
            !v.aplicar(52, false),
            "cambios dentro del mismo tramo visual no deben repintar el panel"
        );
        assert!(v.aplicar(80, false), "cambio de tramo sí repinta");
    }
}

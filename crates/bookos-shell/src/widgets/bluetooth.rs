//! Bluetooth almacenado por el cliente del servicio compartido.

use crate::tema;
use crate::view::{PanelElement, TEXT};
use crate::widget::{AvisoDesconexion, Capas, Entrada, TENUE, Widget};

/// En qué estado está el adaptador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Estado {
    /// No hay adaptador: el icono no se dibuja. Un portátil sin bluetooth no
    /// tiene por qué enseñar un icono tachado para siempre.
    SinAdaptador,
    Apagado,
    Encendido,
    /// Encendido y con algo conectado. Es el único caso que merece el acento:
    /// lo que importa de un vistazo es si tus auriculares están puestos.
    Conectado,
}

pub struct Bluetooth {
    estado: Estado,
    /// Runa y los dos puntos del enlace. Siempre cargadas: sin adaptador no
    /// se dibujan, pero el estado puede cambiar en cuanto aparezca uno.
    // 0.2.4
    capas: Option<Capas>,
    desconexion: AvisoDesconexion,
}

impl Bluetooth {
    // 0.1.0
    // modified 0.1.1 -- nace sin aviso de desconexión
    pub fn new() -> Self {
        let mut b = Self {
            estado: Estado::SinAdaptador,
            capas: Capas::nuevas(&[
                ("panel/bluetooth", Entrada::Funde),
                ("panel/bluetooth-enlace", Entrada::Brota),
            ]),
            desconexion: AvisoDesconexion::default(),
        };
        b.refrescar();
        b
    }

    // 0.1.0
    // modified 0.1.1 -- al soltarse el último dispositivo saca «Desconectado»
    // modified 0.2.4 -- capas: runa y puntos del enlace
    fn aplicar(&mut self, estado: Estado) -> bool {
        if estado == self.estado {
            return false;
        }
        // Solo de conectado a no conectado: encender o apagar el adaptador sin
        // nada enganchado no ha desconectado nada.
        if self.estado == Estado::Conectado && matches!(estado, Estado::Encendido | Estado::Apagado)
        {
            self.desconexion.empezar();
        }
        // Al aparecer el adaptador no hay de dónde venir: se planta sin animar.
        let animar = self.estado != Estado::SinAdaptador;
        self.estado = estado;
        // Conectado: los dos puntos brotan a los lados de la runa, la marca
        // clásica de «hay algo enlazado».
        let destinos = match estado {
            Estado::SinAdaptador => [0.0, 0.0],
            Estado::Apagado => [TENUE, 0.0],
            Estado::Encendido => [1.0, 0.0],
            Estado::Conectado => [1.0, 1.0],
        };
        if let Some(c) = &mut self.capas {
            c.ir_a(&destinos, animar);
        }
        true
    }

    /// Solo lo conectado va en acento: el azul del sistema de diseño es «esto
    /// está activo», y un adaptador encendido sin nada enganchado no lo está.
    /// Antes encendido y conectado salían iguales, en azul, y no había forma de
    /// saber de un vistazo si los auriculares estaban puestos.
    // 0.1.0
    fn color(&self) -> iced_core::Color {
        match self.estado {
            Estado::Apagado => tema::texto2(),
            Estado::Conectado => tema::acento(),
            Estado::Encendido | Estado::SinAdaptador => TEXT(),
        }
    }
}

impl Widget for Bluetooth {
    // 0.1.0
    fn nombre(&self) -> &'static str {
        "bluetooth"
    }

    fn accesible(&self) -> (&'static str, String) {
        let valor = match self.estado {
            Estado::SinAdaptador => crate::emergente::t("Sin adaptador", "No adapter"),
            Estado::Apagado => crate::emergente::t("Apagado", "Off"),
            Estado::Encendido => crate::emergente::t("Encendido", "On"),
            Estado::Conectado => crate::emergente::t("Conectado", "Connected"),
        };
        ("Bluetooth", valor.into())
    }

    // 0.1.0
    fn esperar_arranque(&mut self) {
        self.refrescar();
    }

    // 0.1.0
    // modified 0.1.1 -- también repinta al quitar «Desconectado»
    fn refrescar(&mut self) -> bool {
        let caducado = self.desconexion.caducar();
        let s = bookos_system::snapshot().bluetooth;
        let estado = if s["present"] != true {
            Estado::SinAdaptador
        } else if s["enabled"] != true {
            Estado::Apagado
        } else if s["devices"]
            .as_array()
            .is_some_and(|ds| ds.iter().any(|d| d["connected"] == true))
        {
            Estado::Conectado
        } else {
            Estado::Encendido
        };
        self.aplicar(estado) || caducado
    }

    /// Sale del icono y no del estado: `ver` no dibuja nada sin icono, y si
    /// `ancho` dijera otra cosa quedaría una zona que se come los clics del
    /// vecino sin enseñar nada. Que las dos respuestas salgan del mismo dato es
    /// lo que mantiene el invariante "ocupa sitio si y solo si se ve".
    // 0.1.0
    // modified 0.1.1 -- suma el ancho de «Desconectado» mientras se ve
    fn ancho(&self) -> f32 {
        match (&self.capas, self.estado) {
            (Some(_), Estado::Apagado | Estado::Encendido | Estado::Conectado) => {
                tema::ICONO_PANEL + self.desconexion.ancho()
            }
            _ => 0.0,
        }
    }

    // 0.1.0
    // modified 0.1.1 -- «Desconectado» al lado del icono al soltarse
    fn ver(&self) -> PanelElement<'_> {
        match (&self.capas, self.estado) {
            (Some(c), Estado::Apagado | Estado::Encendido | Estado::Conectado) => {
                self.desconexion.ver(c.ver(self.color()))
            }
            _ => crate::widget::vacio(),
        }
    }

    // 0.1.0
    // modified 0.2.0 -- también mientras «Desconectado» entra o sale
    fn animando(&self) -> bool {
        self.capas.as_ref().is_some_and(Capas::animando) || self.desconexion.animando()
    }

    // 0.1.1
    fn proxima_alarma(&self) -> Option<std::time::Duration> {
        self.desconexion.alarma()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Encendido y conectado tienen que distinguirse de un vistazo: antes los
    /// dos salían en acento y con el mismo dibujo.
    #[test]
    fn desconectado_sale_solo_al_soltarse_algo() {
        let mut b = Bluetooth::new();
        b.aplicar(Estado::Apagado);
        b.aplicar(Estado::Encendido);
        assert_eq!(b.desconexion.ancho(), 0.0, "encender no desconecta nada");
        b.aplicar(Estado::Conectado);
        b.aplicar(Estado::Encendido);
        // El aviso abre su hueco animado: recién empezado aún mide cero.
        std::thread::sleep(std::time::Duration::from_millis(60));
        assert!(b.desconexion.ancho() > 0.0, "soltar los auriculares sí");
        assert!(
            b.proxima_alarma().is_some(),
            "y pide despertar para quitarlo"
        );
    }

    #[test]
    fn solo_lo_conectado_va_en_acento() {
        let mut b = Bluetooth::new();
        b.aplicar(Estado::Encendido);
        assert_eq!(b.color(), TEXT());
        b.aplicar(Estado::Conectado);
        assert_eq!(b.color(), tema::acento());
        b.aplicar(Estado::Apagado);
        assert_eq!(b.color(), tema::texto2());
    }
}

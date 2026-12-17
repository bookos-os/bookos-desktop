//! Wi-Fi o cable, y si hay enlace.

use crate::state::{Link, Network};
use crate::tema;
use crate::view::PanelElement;
use crate::widget::{AvisoDesconexion, Capas, Entrada, TENUE, Widget};

pub struct Red {
    dato: Option<Network>,
    /// Intensidad de la red activa, de 0 a 100. Aparte de `Network` porque ese
    /// tipo también lo construye el greeter y no tiene por qué cargar con ella.
    senal: Option<u8>,
    /// Si la radio Wi‑Fi está encendida. Apagada, el abanico sale tachado.
    // 0.2.4
    radio: bool,
    capas: Option<Capas>,
    desconexion: AvisoDesconexion,
}

impl Red {
    // 0.1.0
    // modified 0.1.1 -- nace sin aviso de desconexión
    pub fn new() -> Self {
        let s = &bookos_system::snapshot().network;
        let dato = estado_red(s);
        let senal = senal_activa(s);
        let radio = s["enabled"] != false;
        let mut capas = Capas::nuevas(&[
            ("panel/wifi-punto", Entrada::Funde),
            ("panel/wifi-arco-1", Entrada::Funde),
            ("panel/wifi-arco-2", Entrada::Funde),
            ("panel/wifi-arco-3", Entrada::Funde),
            ("panel/tachado", Entrada::Brota),
            ("panel/cable", Entrada::Funde),
        ]);
        if let Some(c) = &mut capas {
            c.ir_a(&destinos(dato, senal, radio), false);
        }
        Self {
            dato,
            senal,
            radio,
            capas,
            desconexion: AvisoDesconexion::default(),
        }
    }

    /// Conectada va en acento, con la misma regla que el Bluetooth: el acento
    /// dice «esto está funcionando». Caída se atenúa: no es un fallo, es una
    /// cosa menos encendida.
    // 0.1.0
    fn color(&self) -> iced_core::Color {
        match self.dato {
            Some(red) if red.up => tema::acento(),
            _ => tema::texto2(),
        }
    }
}

/// Opacidad de cada capa: punto, tres arcos, tachado y cable.
///
/// Wi‑Fi caído no enseña señal, que sería mentir: el abanico entero tenue, y
/// tachado si además la radio está apagada. Las barras van en cuartos de lo que
/// da NetworkManager (0–100); sin dato de señal, completo. Con cable el abanico
/// se apaga del todo y se enciende el conector: es otro icono, no otro nivel.
// modified 0.2.4 -- capas en vez de un icono por estado; cuatro barras
fn destinos(dato: Option<Network>, senal: Option<u8>, radio: bool) -> [f32; 6] {
    let barra = |encendida: bool| if encendida { 1.0 } else { TENUE };
    match dato {
        Some(Network {
            kind: Link::Cable,
            up: true,
        }) => [0.0, 0.0, 0.0, 0.0, 0.0, 1.0],
        Some(Network {
            kind: Link::Wifi,
            up: true,
        }) => {
            let nivel = match senal {
                Some(0..=25) => 1,
                Some(26..=50) => 2,
                Some(51..=75) => 3,
                _ => 4,
            };
            [
                1.0,
                barra(nivel >= 2),
                barra(nivel >= 3),
                barra(nivel >= 4),
                0.0,
                0.0,
            ]
        }
        _ => [
            TENUE,
            TENUE,
            TENUE,
            TENUE,
            if radio { 0.0 } else { 1.0 },
            0.0,
        ],
    }
}

impl Widget for Red {
    // 0.1.0
    fn nombre(&self) -> &'static str {
        "red"
    }

    fn accesible(&self) -> (&'static str, String) {
        use crate::state::Link;
        let valor = match self.dato {
            Some(n) if n.up && n.kind == Link::Cable => {
                crate::emergente::t("Cable conectado", "Wired, connected").to_string()
            }
            Some(n) if n.up => match self.senal {
                Some(s) => format!("{}, {s} %", crate::emergente::t("Conectado", "Connected")),
                None => crate::emergente::t("Conectado", "Connected").into(),
            },
            _ => crate::emergente::t("Sin conexión", "Not connected").into(),
        };
        (crate::emergente::t("Red", "Network"), valor)
    }

    // 0.1.0
    // modified 0.1.1 -- suma el ancho de «Desconectado» mientras se ve
    fn ancho(&self) -> f32 {
        if self.dato.is_some() && self.capas.is_some() {
            tema::ICONO_PANEL + self.desconexion.ancho()
        } else {
            0.0
        }
    }

    // 0.1.0
    fn subsistemas(&self) -> &'static [&'static str] {
        &["net"]
    }

    // 0.1.0
    // modified 0.1.1 -- al caerse el enlace saca «Desconectado» unos segundos
    // modified 0.2.4 -- anima las capas en vez de cruzar iconos
    fn refrescar(&mut self) -> bool {
        let caducado = self.desconexion.caducar();
        let s = &bookos_system::snapshot().network;
        let fresco = estado_red(s);
        let senal = senal_activa(s);
        let radio = s["enabled"] != false;
        if fresco == self.dato
            && destinos(fresco, senal, radio) == destinos(self.dato, self.senal, self.radio)
        {
            self.senal = senal;
            self.radio = radio;
            return caducado;
        }
        let estaba = self.dato.is_some_and(|red| red.up);
        if estaba && !fresco.is_some_and(|red| red.up) {
            self.desconexion.empezar();
        }
        self.dato = fresco;
        self.senal = senal;
        self.radio = radio;
        if let Some(c) = &mut self.capas {
            c.ir_a(&destinos(fresco, senal, radio), true);
        }
        true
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

    /// Solo el icono, sin texto: "Wi-Fi" escrito al lado de un icono de Wi-Fi
    /// no añade nada y ocupa el ancho de tres estados más. La excepción es
    /// «Desconectado», unos segundos al caerse: eso sí es noticia.
    // 0.1.0
    // modified 0.1.1 -- «Desconectado» al lado del icono al perder la red
    // modified 0.2.4 -- dibujo por capas
    fn ver(&self) -> PanelElement<'_> {
        if self.dato.is_none() {
            return crate::widget::vacio();
        }
        match &self.capas {
            Some(c) => self.desconexion.ver(c.ver(self.color())),
            None => crate::widget::vacio(),
        }
    }
}

// 0.1.0
fn estado_red(s: &serde_json::Value) -> Option<Network> {
    if s.is_null() {
        return None;
    }
    if s["ethernet"]["connected"] == true {
        return Some(Network {
            kind: Link::Cable,
            up: true,
        });
    }
    Some(Network {
        kind: Link::Wifi,
        up: s["ssid"].as_str().is_some_and(|s| !s.is_empty()),
    })
}

/// La señal de la red a la que se está conectado, si la lista la trae.
// añadido en la 0.2.0
fn senal_activa(s: &serde_json::Value) -> Option<u8> {
    s["networks"]
        .as_array()?
        .iter()
        .find(|n| n["active"] == true)
        .and_then(|n| n["signal"].as_u64())
        .map(|v| v.min(100) as u8)
}

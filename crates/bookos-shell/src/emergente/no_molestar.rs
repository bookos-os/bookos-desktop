//! La lista de «No molestar» del centro de control: cuánto dura el silencio.
//!
//! Se abre con el texto de su píldora, como las de Wi-Fi y Bluetooth, y usa las
//! mismas piezas de [`lista`]. El silencio lo guarda el shell y vuelve con
//! [`NoMolestar::poner`]; aquí solo se enseña y se pide.

use std::time::{Duration, Instant};

use iced_core::Length;
use iced_widget::{Space, column};

use super::control;
use super::lista::{self, Entrada};
use super::notificaciones::DURACIONES;
use super::{Tecla, t};
use crate::Accion;
use crate::icono;
use crate::tema;
use crate::view::PanelElement;

/// Desde cuándo y cuánto; sin duración, hasta que se quite.
// añadido en la 0.2.4
pub type Silencio = Option<(Instant, Option<Duration>)>;

/// ¿Sigue puesto? Se calcula porque caduca solo.
// añadido en la 0.2.4
pub fn vigente(silencio: Silencio) -> bool {
    silencio.is_some_and(|(desde, cuanto)| cuanto.is_none_or(|c| desde.elapsed() < c))
}

/// «Hasta 18:30», si el silencio está puesto y tiene final.
// añadido en la 0.2.4
pub fn hasta(silencio: Silencio) -> Option<String> {
    let (desde, cuanto) = silencio?;
    let queda = cuanto?.checked_sub(desde.elapsed())?;
    let fin = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        + queda;
    let (h, m) = crate::state::local_hm(fin.as_secs() as i64);
    Some(format!("{} {h}:{m:02}", t("Hasta", "Until")))
}

// añadido en la 0.2.4
pub struct NoMolestar {
    silencio: Silencio,
    entradas: Vec<Entrada>,
    señalada: tema::Realce,
    pie: tema::Realce,
    interruptor: tema::Transicion,
}

impl NoMolestar {
    pub fn new(silencio: Silencio) -> Self {
        let encendido = f32::from(u8::from(vigente(silencio)));
        let mut n = Self {
            silencio,
            entradas: Vec::new(),
            señalada: tema::Realce::nuevo(),
            pie: tema::Realce::nuevo(),
            interruptor: tema::Transicion::nueva(encendido, tema::M_RAPIDO),
        };
        n.reconstruir();
        n
    }

    pub fn poner(&mut self, silencio: Silencio) {
        self.silencio = silencio;
        self.interruptor
            .ir_a(f32::from(u8::from(vigente(silencio))));
        self.reconstruir();
    }

    fn reconstruir(&mut self) {
        let puesto = vigente(self.silencio);
        self.entradas = DURACIONES
            .iter()
            .map(|(es, en, cuanto)| {
                let activa = puesto && self.silencio.is_some_and(|s| s.1 == *cuanto);
                Entrada {
                    nombre: t(es, en).to_owned(),
                    estado: match (activa, cuanto) {
                        (false, _) => String::new(),
                        (true, Some(_)) => hasta(self.silencio).unwrap_or_default(),
                        (true, None) => t("Activado", "On").to_owned(),
                    },
                    derecha: None,
                    icono: icono::propio_solido(if cuanto.is_some() { "reloj" } else { "noche" }),
                    activa,
                    candado: false,
                }
            })
            .collect();
    }

    /// La `y` de la primera fila, dentro del grupo y bajo el rótulo.
    fn y_lista(&self) -> f32 {
        lista::MARGEN
            + lista::CABECERA
            + lista::BAJO_CABECERA
            + control::GRUPO
            + lista::SECCION
            + lista::HUECO_FILA
    }

    fn alto_lista(&self) -> f32 {
        let n = self.entradas.len() as f32;
        n * lista::FILA + (n - 1.0) * lista::HUECO_FILA
    }

    pub fn alto(&self) -> f32 {
        self.y_lista() + self.alto_lista() + lista::PIE + control::GRUPO + lista::MARGEN
    }

    fn fila_en(&self, x: f32, y: f32) -> Option<usize> {
        let borde = lista::MARGEN + control::GRUPO;
        if !(borde..lista::ANCHO - borde).contains(&x) {
            return None;
        }
        let y = y - self.y_lista();
        let paso = lista::FILA + lista::HUECO_FILA;
        (y >= 0.0 && y % paso < lista::FILA)
            .then(|| (y / paso) as usize)
            .filter(|i| *i < self.entradas.len())
    }

    fn pie_en(&self, x: f32, y: f32) -> bool {
        lista::pie_en(x, y, self.y_lista() + self.alto_lista() + lista::PIE_AIRE)
    }

    pub fn pulsar(&mut self, x: f32, y: f32) -> Option<Accion> {
        if lista::interruptor_en(x, y) {
            return Some(Accion::NoMolestar(!vigente(self.silencio)));
        }
        if self.pie_en(x, y) {
            return Some(Accion::Lanzar(
                "bookos-settings --page notificaciones".into(),
            ));
        }
        self.fila_en(x, y).map(|i| self.elegir(i))
    }

    /// Pulsar la que ya está puesta la quita, como en macOS.
    fn elegir(&self, i: usize) -> Accion {
        match DURACIONES[i].2 {
            _ if self.entradas[i].activa => Accion::NoMolestar(false),
            Some(cuanto) => Accion::NoMolestarDurante(cuanto),
            None => Accion::NoMolestar(true),
        }
    }

    pub fn puntero(&mut self, punto: Option<(f32, f32)>) -> bool {
        let fila = punto.and_then(|(x, y)| self.fila_en(x, y));
        let pie = punto.is_some_and(|(x, y)| self.pie_en(x, y)).then_some(0);
        // Sin `||` directo: el cortocircuito dejaría el pie sin encender.
        let a = self.señalada.señalar(fila);
        let b = self.pie.señalar(pie);
        a || b
    }

    pub fn tecla(&mut self, tecla: crate::TeclaPulsada) -> Tecla {
        use crate::TeclaPulsada as T;
        let ultima = self.entradas.len() - 1;
        match tecla {
            T::Escape => Tecla::Cerrar,
            T::Arriba | T::Abajo => {
                let nueva = match (self.señalada.actual(), tecla == T::Abajo) {
                    (None, true) => 0,
                    (None, false) => ultima,
                    (Some(i), true) => (i + 1).min(ultima),
                    (Some(i), false) => i.saturating_sub(1),
                };
                self.señalada.señalar(Some(nueva));
                Tecla::Consumida
            }
            T::Intro => match self.señalada.actual() {
                Some(i) => Tecla::Hacer(self.elegir(i)),
                None => Tecla::Consumida,
            },
            _ => Tecla::Ignorada,
        }
    }

    pub fn animando(&self) -> bool {
        self.señalada.animando() || self.pie.animando() || self.interruptor.animando()
    }

    /// Lo único que cambia solo es que el silencio caduque.
    pub fn refrescar(&mut self) -> bool {
        let caducado = self.entradas.iter().any(|e| e.activa) && !vigente(self.silencio);
        if caducado {
            self.poner(None);
        }
        caducado
    }

    pub fn contenido(&self) -> PanelElement<'_> {
        let mut filas = column![lista::seccion(t("Activar durante", "Turn on for"), false)]
            .spacing(lista::HUECO_FILA);
        for (i, e) in self.entradas.iter().enumerate() {
            filas = filas.push(lista::fila(e, self.señalada.intensidad(i)));
        }
        column![
            lista::cabecera(
                t("No molestar", "Do Not Disturb"),
                Some(self.interruptor.valor()),
                true
            ),
            Space::new().height(Length::Fixed(lista::BAJO_CABECERA)),
            lista::grupo(
                column![
                    filas,
                    lista::pie(
                        t("Ajustes de notificaciones", "Notification settings"),
                        &self.pie
                    )
                ]
                .into()
            ),
        ]
        .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HORA: Duration = Duration::from_secs(3600);

    fn y_fila(n: &NoMolestar, i: usize) -> f32 {
        n.y_lista() + i as f32 * (lista::FILA + lista::HUECO_FILA) + lista::FILA / 2.0
    }

    #[test]
    fn cada_fila_pide_su_duracion_y_la_puesta_se_quita() {
        let mut n = NoMolestar::new(None);
        let x = lista::ANCHO / 2.0;
        let y = y_fila(&n, 0);
        assert_eq!(n.pulsar(x, y), Some(Accion::NoMolestarDurante(HORA)));
        let ultima = y_fila(&n, DURACIONES.len() - 1);
        assert_eq!(n.pulsar(x, ultima), Some(Accion::NoMolestar(true)));
        n.poner(Some((Instant::now(), Some(HORA))));
        assert_eq!(n.pulsar(x, y), Some(Accion::NoMolestar(false)));
        assert_eq!(
            n.pulsar(x, y + lista::FILA / 2.0 + 2.0),
            None,
            "el hueco no es de nadie"
        );
    }

    #[test]
    fn el_silencio_caducado_no_marca_ninguna() {
        let viejo = Instant::now()
            .checked_sub(HORA)
            .expect("el equipo lleva más de una hora encendido");
        let n = NoMolestar::new(Some((viejo, Some(HORA))));
        assert!(!vigente(n.silencio));
        assert!(hasta(n.silencio).is_none());
        assert!(n.entradas.iter().all(|e| !e.activa));
    }

    #[test]
    fn con_el_teclado_se_elige_igual() {
        let mut n = NoMolestar::new(None);
        n.tecla(crate::TeclaPulsada::Abajo);
        assert!(matches!(
            n.tecla(crate::TeclaPulsada::Intro),
            Tecla::Hacer(Accion::NoMolestarDurante(HORA))
        ));
    }
}

//! Lo que el buscador aprende de lo que eliges.
//!
//! Dos cosas, en `~/.config/bookos/buscador.conf`:
//!
//! - **Qué eliges y cuándo**: veces, último día y en qué franja del día. Con
//!   eso el campo vacío ofrece lo de *ahora* —el correo por la mañana, el
//!   reproductor por la noche— y no solo lo que más se abrió en la vida.
//! - **Qué escribiste para llegar**: «te» → Telegram. Si dos veces escribiste
//!   algo que empieza igual y elegiste lo mismo, la próxima va primero aunque
//!   otra encaje mejor por nombre.
//!
//! Se escribe una vez por elección, no por tecla: es lo mismo que ya hace
//! `usos.conf` en cada lanzamiento.
// añadido en la 0.2.3

use std::collections::HashMap;

use crate::apps;

/// Más entradas que esto y se tira lo menos valioso: el archivo se lee entero
/// al abrir el buscador y no tiene que crecer con los años.
const TOPE: usize = 300;
/// Consultas más largas que esto no son una forma de llamar a algo, son una
/// frase para Zenith; no sirven para adelantarse a nadie.
const CONSULTA_MAX: usize = 40;
/// Elecciones con el mismo principio que hacen falta para saltar delante de
/// lo que encaja mejor. Con una sola, un clic despistado reordenaba la lista.
pub const ELECCIONES_MINIMAS: u32 = 2;

#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Uso {
    veces: u32,
    /// Segundos Unix de la última vez.
    ultimo: u64,
    /// Veces por franja: madrugada, mañana, tarde, noche.
    franjas: [u32; 4],
}

#[derive(Default, Debug)]
pub struct Memoria {
    usos: HashMap<String, Uso>,
    /// `(consulta normalizada, clave)` → veces elegida con esa consulta.
    asociaciones: HashMap<(String, String), u32>,
    /// El momento con el que se puntúa: se fija al abrir el buscador.
    ahora: u64,
    hora: u8,
}

/// Cortes elegidos a ojo con horarios de oficina: 6, 14 y 20 separan mejor el
/// trabajo de la tarde libre que cuatro franjas iguales de seis horas.
fn franja(hora: u8) -> usize {
    match hora {
        0..6 => 0,
        6..14 => 1,
        14..20 => 2,
        _ => 3,
    }
}

impl Memoria {
    pub fn cargar() -> Self {
        let texto = ruta()
            .and_then(|r| std::fs::read_to_string(r).ok())
            .unwrap_or_default();
        let ahora = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Self::interpretar(&texto, ahora, crate::state::hora_local_ahora().0)
    }

    /// Una línea por dato, separada por tabuladores porque un `exec` lleva
    /// espacios e iguales:
    /// `u veces último f0,f1,f2,f3 clave` y `a veces consulta clave`.
    fn interpretar(texto: &str, ahora: u64, hora: u8) -> Self {
        let mut memoria = Self {
            ahora,
            hora,
            ..Self::default()
        };
        for linea in texto.lines() {
            let campos: Vec<&str> = linea.split('\t').collect();
            match campos[..] {
                ["u", veces, ultimo, franjas, clave] => {
                    let mut f = [0; 4];
                    for (hueco, n) in f.iter_mut().zip(franjas.split(',')) {
                        *hueco = n.parse().unwrap_or(0);
                    }
                    if let (Ok(veces), Ok(ultimo)) = (veces.parse(), ultimo.parse()) {
                        memoria.usos.insert(
                            clave.to_string(),
                            Uso {
                                veces,
                                ultimo,
                                franjas: f,
                            },
                        );
                    }
                }
                ["a", veces, consulta, clave] => {
                    if let Ok(veces) = veces.parse() {
                        memoria
                            .asociaciones
                            .insert((consulta.to_string(), clave.to_string()), veces);
                    }
                }
                _ => {}
            }
        }
        memoria
    }

    fn texto(&self) -> String {
        let mut salida = String::new();
        for (clave, u) in &self.usos {
            let [a, b, c, d] = u.franjas;
            salida.push_str(&format!(
                "u\t{}\t{}\t{a},{b},{c},{d}\t{clave}\n",
                u.veces, u.ultimo
            ));
        }
        for ((consulta, clave), veces) in &self.asociaciones {
            salida.push_str(&format!("a\t{veces}\t{consulta}\t{clave}\n"));
        }
        salida
    }

    pub fn guardar(&self) -> std::io::Result<()> {
        let Some(ruta) = ruta() else {
            return Ok(());
        };
        if let Some(dir) = ruta.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(ruta, self.texto())
    }

    /// Apunta que con `consulta` escrita se eligió `clave`.
    pub fn apuntar(&mut self, clave: &str, consulta: &str) {
        if clave.contains(['\t', '\n']) {
            return;
        }
        let uso = self.usos.entry(clave.to_string()).or_default();
        uso.veces += 1;
        uso.ultimo = self.ahora;
        uso.franjas[franja(self.hora)] += 1;

        let consulta = apps::normalizar(consulta.trim());
        if !consulta.is_empty()
            && consulta.chars().count() <= CONSULTA_MAX
            && !consulta.contains(['\t', '\n'])
        {
            *self
                .asociaciones
                .entry((consulta, clave.to_string()))
                .or_default() += 1;
        }
        self.recortar();
    }

    fn recortar(&mut self) {
        if self.usos.len() > TOPE {
            let mut puntos: Vec<(u32, String)> = self
                .usos
                .keys()
                .map(|c| (self.puntos(c), c.clone()))
                .collect();
            puntos.sort();
            for (_, clave) in puntos.into_iter().take(self.usos.len() - TOPE) {
                self.usos.remove(&clave);
            }
        }
        if self.asociaciones.len() > TOPE {
            self.asociaciones.retain(|_, veces| *veces > 1);
        }
        if self.asociaciones.len() > TOPE {
            let mut pares: Vec<(u32, (String, String))> = self
                .asociaciones
                .iter()
                .map(|(k, v)| (*v, k.clone()))
                .collect();
            pares.sort();
            for (_, clave) in pares.into_iter().take(self.asociaciones.len() - TOPE) {
                self.asociaciones.remove(&clave);
            }
        }
    }

    /// Cuánto pesa ahora lo elegido con esa clave. Diez puntos por vez hoy,
    /// que se van quedando en la mitad con los días, y medio más si casi todo
    /// su uso cae en la franja de ahora.
    pub fn puntos(&self, clave: &str) -> u32 {
        let Some(u) = self.usos.get(clave) else {
            return 0;
        };
        let dias = self.ahora.saturating_sub(u.ultimo) / 86_400;
        let peso = match dias {
            0 => 40,
            1..7 => 20,
            7..30 => 10,
            _ => 5,
        };
        let puntos = u.veces * peso;
        let en_franja = u.franjas[franja(self.hora)];
        if u.veces >= 3 && en_franja * 2 >= u.veces {
            puntos * 3 / 2
        } else {
            puntos
        }
    }

    /// Veces que se eligió `clave` habiendo escrito algo que empieza por
    /// `consulta`. Lo ya escrito más largo cuenta: quien eligió Firefox con
    /// «fire» también lo quiere con «fi».
    pub fn elecciones(&self, consulta: &str, clave: &str) -> u32 {
        let consulta = apps::normalizar(consulta.trim());
        if consulta.is_empty() {
            return 0;
        }
        self.asociaciones
            .iter()
            .filter(|((q, c), _)| c == clave && q.starts_with(&consulta))
            .map(|(_, veces)| veces)
            .sum()
    }

    /// Todo lo aprendido con sus puntos de ahora.
    pub fn claves(&self) -> impl Iterator<Item = (&str, u32)> {
        self.usos.keys().map(|c| (c.as_str(), self.puntos(c)))
    }
}

fn ruta() -> Option<std::path::PathBuf> {
    // Los tests del buscador pulsan Intro: sin esto aprenderían en el archivo
    // de verdad y te reordenarían la lista.
    if cfg!(test) {
        return None;
    }
    Some(crate::config::ruta()?.with_file_name("buscador.conf"))
}

#[cfg(test)]
impl Memoria {
    pub fn en(ahora: u64, hora: u8) -> Self {
        Self {
            ahora,
            hora,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIA: u64 = 86_400;

    #[test]
    fn lo_de_hoy_pesa_mas_que_lo_de_hace_un_mes() {
        let mut m = Memoria::en(100 * DIA, 10);
        m.apuntar("viejo", "");
        m.apuntar("viejo", "");
        m.ahora += 40 * DIA;
        m.apuntar("nuevo", "");
        assert!(m.puntos("nuevo") > m.puntos("viejo"));
    }

    #[test]
    fn la_franja_del_dia_suma() {
        let mut m = Memoria::en(DIA, 9);
        for _ in 0..3 {
            m.apuntar("correo", "");
            m.apuntar("musica", "");
        }
        m.hora = 22;
        for _ in 0..3 {
            m.apuntar("musica", "");
        }
        m.apuntar("correo", "");
        m.apuntar("correo", "");
        // Mañana: correo (5 veces, 3 de mañana) frente a música (6, 3 de mañana).
        m.hora = 9;
        let correo_manana = m.puntos("correo");
        m.hora = 22;
        assert!(m.puntos("musica") > m.puntos("correo"));
        assert!(correo_manana > m.puntos("correo"));
    }

    #[test]
    fn lo_escrito_antes_vale_para_un_principio_mas_corto() {
        let mut m = Memoria::en(DIA, 12);
        m.apuntar("telegram-desktop", "Teleg");
        m.apuntar("telegram-desktop", "te");
        assert_eq!(m.elecciones("te", "telegram-desktop"), 2);
        assert_eq!(m.elecciones("tel", "telegram-desktop"), 1);
        assert_eq!(m.elecciones("x", "telegram-desktop"), 0);
    }

    #[test]
    fn sobrevive_a_guardar_y_leer() {
        let mut m = Memoria::en(5 * DIA, 21);
        m.apuntar("env A=1 app --x", "ap");
        m.apuntar("archivo:/home/u/a b.txt", "a b");
        let leida = Memoria::interpretar(&m.texto(), 5 * DIA, 21);
        assert_eq!(leida.usos, m.usos);
        assert_eq!(leida.asociaciones, m.asociaciones);
    }

    #[test]
    fn no_crece_sin_tope() {
        let mut m = Memoria::en(DIA, 12);
        for i in 0..TOPE + 20 {
            m.apuntar(&format!("app{i}"), &format!("q{i}"));
        }
        assert!(m.usos.len() <= TOPE);
        assert!(m.asociaciones.len() <= TOPE);

        let mut m_frec = Memoria::en(DIA, 12);
        for i in 0..TOPE + 20 {
            let clave = format!("app{i}");
            let consulta = format!("q{i}");
            m_frec.apuntar(&clave, &consulta);
            m_frec.apuntar(&clave, &consulta);
        }
        assert!(m_frec.asociaciones.len() <= TOPE);
    }
}

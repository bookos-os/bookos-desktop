//! Protocolo IPC compartido con el hook pasivo de `bookos-comp`.

use std::io::{self, Read};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Borde {
    Arriba,
    Abajo,
    Izquierda,
    Derecha,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccionNotifDto {
    pub clave: String,
    pub etiqueta: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImagenNotifDto {
    pub ancho: u32,
    pub alto: u32,
    pub rgba_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotificacionDto {
    pub id: u32,
    pub app: String,
    pub resumen: String,
    pub cuerpo: String,
    pub critica: bool,
    pub leida: bool,
    pub progreso: Option<u8>,
    pub segundos: u64,
    pub acciones: Vec<AccionNotifDto>,
    #[serde(default)]
    pub tiene_default: bool,
    #[serde(default)]
    pub es_captura: bool,
    #[serde(default)]
    pub imagen: Option<ImagenNotifDto>,
}

/// Eventos recibidos desde `bookos-comp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Evento {
    Pantalla {
        ancho: f64,
        alto: f64,
        escala: f64,
        oscuro: bool,
        #[serde(default)]
        efectos_reducidos: bool,
    },
    ToqueInicio {
        slot: u32,
        x: f64,
        y: f64,
        ancho: f64,
        alto: f64,
        borde: Borde,
        #[serde(default = "verdadero")]
        panel_visible: bool,
        #[serde(default)]
        exposicion_abierta: bool,
        tiempo: u32,
    },
    ToqueMueve {
        slot: u32,
        x: f64,
        y: f64,
        tiempo: u32,
    },
    ToqueFin {
        slot: u32,
        tiempo: u32,
    },
    ToqueCancelar {
        slot: u32,
        tiempo: u32,
    },
    ToqueFuera,
    Notificaciones {
        lista: Vec<NotificacionDto>,
        #[serde(default)]
        no_molestar: bool,
    },
}

// El compositor permite hasta 512 KiB en su cola de salida, incluido "\n".
const LIMITE_LINEA: usize = 512 * 1024;
// Un fd listo no desplaza indefinidamente a Wayland y a sus animaciones.
const PRESUPUESTO_LECTURA: usize = 64 * 1024;

#[derive(Default)]
pub struct LectorEventos {
    parcial: Vec<u8>,
}

impl LectorEventos {
    /// Lee hasta el presupuesto de este turno. false indica EOF o que el
    /// destinatario cerró la conexión. Un fd todavía listo despertará calloop
    /// otra vez porque el registro usa Mode::Level.
    pub fn leer_disponibles(
        &mut self,
        mut lector: impl Read,
        mut recibir: impl FnMut(Evento) -> bool,
    ) -> io::Result<bool> {
        let mut buf = [0; 4096];
        let mut restante = PRESUPUESTO_LECTURA;
        while restante != 0 {
            let max = restante.min(buf.len());
            let n = match lector.read(&mut buf[..max]) {
                Ok(0) => return Ok(false),
                Ok(n) => n,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => return Ok(true),
                Err(err) => return Err(err),
            };
            restante -= n;
            if !self.procesar(&buf[..n], &mut recibir)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn procesar(
        &mut self,
        bytes: &[u8],
        mut recibir: impl FnMut(Evento) -> bool,
    ) -> io::Result<bool> {
        for parte in bytes.split_inclusive(|&byte| byte == b'\n') {
            if self.parcial.len() + parte.len() > LIMITE_LINEA {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "evento de Extras mayor que el límite IPC",
                ));
            }
            if parte.last() != Some(&b'\n') {
                self.parcial.extend_from_slice(parte);
                break;
            }
            let evento = if self.parcial.is_empty() {
                serde_json::from_slice(parte)
            } else {
                self.parcial.extend_from_slice(parte);
                let evento = serde_json::from_slice(&self.parcial);
                self.parcial.clear();
                evento
            };
            if let Ok(evento) = evento
                && !recibir(evento)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Peticiones enviadas hacia `bookos-comp`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "tipo", rename_all = "snake_case")]
pub enum Peticion {
    Config {
        activo: bool,
        margen_borde: f64,
        gesto_inferior_horizontal: bool,
    },
    MenuBookos,
    CentroControl,
    MostrarPanel,
    VistaInicio,
    VistaProgreso {
        progreso: f32,
    },
    VistaSoltar {
        progreso: f32,
        velocidad: f32,
        cancelada: bool,
    },
    ExposicionProgreso {
        progreso: f32,
        #[serde(default)]
        desplazamiento_x: f32,
    },
    ExposicionSoltar {
        progreso: f32,
        velocidad: f32,
        cancelada: bool,
    },
    ExposicionEscritorioProgreso {
        progreso: f32,
        #[serde(default)]
        desplazamiento_x: f32,
    },
    ExposicionEscritorioSoltar {
        progreso: f32,
        velocidad: f32,
        cancelada: bool,
    },
    DespejarEscritorio,
    DespejeProgreso {
        progreso: f32,
    },
    DespejeSoltar {
        progreso: f32,
        velocidad: f32,
        cancelada: bool,
    },
    EscritorioInicio,
    EscritorioProgreso {
        progreso: f32,
    },
    EscritorioSoltar {
        progreso: f32,
        velocidad: f32,
        cancelada: bool,
    },
    Atras,
    Adelante,
    PedirNotificaciones,
    CerrarNotificacion {
        id: u32,
    },
    LimpiarNotificaciones,
    InvocarAccionNotificacion {
        id: u32,
        clave: String,
    },
    MarcarNotificacionesLeidas,
    CortinaAbierta,
    AlternarNoMolestar,
    AbrirAjustesNotificaciones,
}

fn verdadero() -> bool {
    true
}

/// Resuelve la ruta del socket de `bookos-comp`.
pub fn ruta_socket() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("BOOKOS_EXTRAS_SOCK")
        && !custom.is_empty()
    {
        return Some(PathBuf::from(custom));
    }
    let dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    if let Ok(display) = std::env::var("WAYLAND_DISPLAY")
        && !display.is_empty()
    {
        return Some(dir.join(format!("bookos-extras-{display}.sock")));
    }
    Some(dir.join("bookos-extras-wayland-0.sock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const EVENTO: &[u8] = b"{\"tipo\":\"toque_fuera\"}\n";

    #[test]
    fn conserva_fragmentos_y_omite_lineas_invalidas() {
        let datos = b"{\"tipo\":\"toque_mueve\",\"slot\":2,\"x\":15,\"y\":3,\"tiempo\":10}\n\
                     desconocido\n{\"tipo\":\"toque_fuera\"}\r\n";
        let mut eventos = Vec::new();
        let mut lector = LectorEventos::default();
        for fragmento in datos.chunks(7) {
            assert!(
                lector
                    .procesar(fragmento, |evento| {
                        eventos.push(evento);
                        true
                    })
                    .unwrap()
            );
        }
        assert!(matches!(
            eventos.as_slice(),
            [Evento::ToqueMueve { slot: 2, .. }, Evento::ToqueFuera]
        ));
        assert!(lector.parcial.is_empty());
    }

    #[test]
    fn condicion_de_cierre_detiene_lote_sin_entregar_siguientes() {
        let lote = [EVENTO, EVENTO].concat();
        let mut total = 0;
        assert!(
            !LectorEventos::default()
                .leer_disponibles(Cursor::new(lote), |_| {
                    total += 1;
                    false
                })
                .unwrap()
        );
        assert_eq!(total, 1);
    }

    #[test]
    fn respeta_limite_del_emisor_incluso_en_varios_fragmentos() {
        let mut lector = LectorEventos::default();
        let espacios = vec![b' '; LIMITE_LINEA - EVENTO.len()];
        assert!(lector.procesar(&espacios, |_| unreachable!()).unwrap());
        let mut total = 0;
        assert!(
            lector
                .procesar(EVENTO, |_| {
                    total += 1;
                    true
                })
                .unwrap()
        );
        assert_eq!(total, 1);

        assert!(lector.procesar(&espacios, |_| unreachable!()).unwrap());
        let err = lector
            .procesar(&[b" ", EVENTO].concat(), |_| unreachable!())
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(lector.parcial.len(), espacios.len());
    }

    #[test]
    fn reparte_lotes_grandes_sin_perder_orden_entre_turnos() {
        let n = 2048;
        let mut datos = Vec::new();
        for tiempo in 0..n {
            serde_json::to_writer(&mut datos, &Evento::ToqueFin { slot: 1, tiempo }).unwrap();
            datos.push(b'\n');
        }
        let mut cursor = Cursor::new(datos);
        let mut lector = LectorEventos::default();
        let mut siguiente = 0;
        let mut recibir = |evento| {
            assert!(matches!(evento, Evento::ToqueFin { tiempo, .. } if tiempo == siguiente));
            siguiente += 1;
            true
        };
        assert!(lector.leer_disponibles(&mut cursor, &mut recibir).unwrap());
        assert_eq!(cursor.position(), PRESUPUESTO_LECTURA as u64);
        assert!(!lector.leer_disponibles(&mut cursor, &mut recibir).unwrap());
        assert_eq!(siguiente, n);
    }

    #[test]
    fn socket_no_bloqueante_distingue_fragmento_pendiente_de_eof() -> io::Result<()> {
        use std::{io::Write, os::unix::net::UnixStream};
        let (entrada, mut salida) = UnixStream::pair()?;
        entrada.set_nonblocking(true)?;
        let mut lector = LectorEventos::default();
        assert!(lector.leer_disponibles(&entrada, |_| unreachable!())?);
        salida.write_all(&EVENTO[..7])?;
        assert!(lector.leer_disponibles(&entrada, |_| unreachable!())?);
        salida.write_all(&EVENTO[7..])?;
        let mut total = 0;
        assert!(lector.leer_disponibles(&entrada, |_| {
            total += 1;
            true
        })?);
        assert_eq!(total, 1);
        drop(salida);
        assert!(!lector.leer_disponibles(&entrada, |_| unreachable!())?);
        Ok(())
    }
}

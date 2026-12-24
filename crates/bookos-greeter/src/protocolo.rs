//! Protocolo de greetd, escrito a partir de `greetd-ipc(7)`.
//!
//! No se usa la biblioteca `greetd_ipc` porque es GPL-3.0-only y se enlazaría
//! con `bookos-shell`, que es propietario. Hablar con greetd por su socket no
//! tiene ese problema. No copies aquí código de esa biblioteca.

use std::io::{Read, Write};

use anyhow::Context;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

// El manual no pone límite. Sin uno, una longitud corrupta reservaría hasta
// 4 GiB en la pantalla de acceso; los mensajes reales ocupan menos de 1 KiB.
const MAXIMO: usize = 1 << 20;

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    CreateSession {
        username: String,
    },
    PostAuthMessageResponse {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        response: Option<String>,
    },
    StartSession {
        cmd: Vec<String>,
        env: Vec<String>,
    },
    CancelSession,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    Success,
    Error {
        error_type: ErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: AuthMessageType,
        auth_message: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorType {
    AuthError,
    Error,
}

pub fn escribir(destino: &mut impl Write, mensaje: &impl Serialize) -> anyhow::Result<()> {
    let carga = serde_json::to_vec(mensaje)?;
    let longitud = u32::try_from(carga.len()).context("mensaje demasiado largo para greetd")?;
    // Una sola escritura: longitud y carga no quedan separadas si vence el plazo
    // del socket entre ambas.
    let mut trama = longitud.to_ne_bytes().to_vec();
    trama.extend(carga);
    destino.write_all(&trama)?;
    Ok(())
}

pub fn leer<T: DeserializeOwned>(origen: &mut impl Read) -> anyhow::Result<T> {
    let mut longitud = [0; 4];
    origen.read_exact(&mut longitud)?;
    let longitud = usize::try_from(u32::from_ne_bytes(longitud))?;
    anyhow::ensure!(
        longitud <= MAXIMO,
        "mensaje de greetd de {longitud} bytes, más de lo admitido"
    );
    let mut carga = vec![0; longitud];
    origen.read_exact(&mut carga)?;
    Ok(serde_json::from_slice(&carga)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn cable(mensaje: &impl Serialize) -> Value {
        let mut trama = Vec::new();
        escribir(&mut trama, mensaje).expect("un Vec siempre admite escrituras");
        leer(&mut trama.as_slice()).expect("la trama recién escrita es válida")
    }

    #[test]
    fn lee_el_ejemplo_del_manual() -> anyhow::Result<()> {
        let mut trama = 0x2c_u32.to_ne_bytes().to_vec();
        trama.extend(br#"{"type": "create_session", "username": "me"}"#);
        assert!(matches!(
            leer(&mut trama.as_slice())?,
            Request::CreateSession { username } if username == "me"
        ));
        Ok(())
    }

    #[test]
    fn las_peticiones_usan_los_nombres_del_manual() {
        assert_eq!(
            cable(&Request::CreateSession {
                username: "eve".into()
            }),
            json!({"type": "create_session", "username": "eve"})
        );
        assert_eq!(
            cable(&Request::PostAuthMessageResponse {
                response: Some("ñ\"\\€".into())
            }),
            json!({"type": "post_auth_message_response", "response": "ñ\"\\€"})
        );
        assert_eq!(
            cable(&Request::PostAuthMessageResponse { response: None }),
            json!({"type": "post_auth_message_response"})
        );
        assert_eq!(
            cable(&Request::StartSession {
                cmd: vec!["a".into()],
                env: vec!["B=c".into()]
            }),
            json!({"type": "start_session", "cmd": ["a"], "env": ["B=c"]})
        );
        assert_eq!(
            cable(&Request::CancelSession),
            json!({"type": "cancel_session"})
        );
    }

    #[test]
    fn entiende_todas_las_respuestas_del_manual() -> anyhow::Result<()> {
        assert!(matches!(
            serde_json::from_value(json!({"type": "success"}))?,
            Response::Success
        ));
        for tipo in ["auth_error", "error"] {
            let valor = json!({"type": "error", "error_type": tipo, "description": "x"});
            assert_eq!(
                cable(&serde_json::from_value::<Response>(valor.clone())?),
                valor
            );
        }
        for tipo in ["visible", "secret", "info", "error"] {
            let valor =
                json!({"type": "auth_message", "auth_message_type": tipo, "auth_message": "x"});
            assert_eq!(
                cable(&serde_json::from_value::<Response>(valor.clone())?),
                valor
            );
        }
        Ok(())
    }

    #[test]
    fn rechaza_tramas_cortadas_enormes_o_desconocidas() {
        let mut cortada = 50_u32.to_ne_bytes().to_vec();
        cortada.extend(b"{}");
        let enorme = u32::MAX.to_ne_bytes().to_vec();
        let mut desconocida = 14_u32.to_ne_bytes().to_vec();
        desconocida.extend(br#"{"type":"zzz"}"#);
        for trama in [cortada, enorme, desconocida] {
            assert!(leer::<Response>(&mut trama.as_slice()).is_err());
        }
    }
}

use bookos_system::Operation;
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command};

// 0.1.0
pub async fn run(program: &str, args: &[&str]) -> Result<String, String> {
    run_with_timeout(program, args, Duration::from_secs(10)).await
}
// 0.1.0
async fn run_with_timeout(program: &str, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("{program}: {e}"))?;
    let stdout = child.stdout.take().ok_or(bookos_system::t(
        "stdout no disponible",
        "stdout unavailable",
    ))?;
    let stderr = child.stderr.take().ok_or(bookos_system::t(
        "stderr no disponible",
        "stderr unavailable",
    ))?;
    let reader = tokio::spawn(async move {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut stdout = stdout.take(4 * 1024 * 1024);
        let mut stderr = stderr.take(65536);
        let (a, b) = tokio::join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err));
        a.and(b).map_err(|e| e.to_string())?;
        Ok::<_, String>((out, err))
    });
    let status = match tokio::time::timeout(limit, child.wait()).await {
        Ok(r) => r.map_err(|e| e.to_string())?,
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            reader.abort();
            return Err(format!(
                "{program}: {}",
                bookos_system::t("tiempo de espera agotado", "timed out")
            ));
        }
    };
    let (out, err) = reader.await.map_err(|e| e.to_string())??;
    if !status.success() {
        return Err(format!(
            "{program}: {}",
            String::from_utf8_lossy(&err).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out).trim().to_owned())
}
// 0.1.0
async fn list(kind: &str) -> Result<Value, String> {
    serde_json::from_str(&run("pactl", &["--format=json", "list", kind]).await?)
        .map_err(|e| e.to_string())
}
// 0.1.0
fn percent(item: &Value) -> u32 {
    item["volume"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.values())
        .filter_map(|v| v["value_percent"].as_str())
        .filter_map(|s| s.trim_end_matches('%').parse().ok())
        .max()
        .unwrap_or(0)
}
/// Escala propia del altavoz interno del Galaxy Book5 Pro. PipeWire lleva el
/// porcentaje al control ALSA `Speaker` con curva cúbica (60·log10): al 20 %
/// son −42 dB y la mitad baja casi no se oye, con los amplificadores ya
/// inicializados. Por debajo del 50 % (−18 dB) aquí la pendiente es 12·log10:
/// 20 % → −22,8 dB, 5 % → −30 dB, 1 % → −38 dB. Arriba no cambia. Subirlo en
/// el filtro de efectos no servía: al 20 % hacían falta 24 dB y la señal
/// digital solo admitía ~9 antes de que el limitador la aplastara.
/// Solo el altavoz: en auriculares la mitad baja sí hace falta.
fn es_altavoz(sink: &str) -> bool {
    sink.ends_with("__Speaker__sink")
}
// 0.1.0
fn a_altavoz(porcentaje: f64) -> f64 {
    if porcentaje >= 50. {
        porcentaje
    } else {
        50. * (porcentaje / 50.).powf(0.2)
    }
}
// 0.1.0
fn de_altavoz(sink: f64) -> f64 {
    if sink >= 50. {
        sink
    } else {
        50. * (sink / 50.).powi(5)
    }
}
// 0.1.0
fn crudo(porcentaje: f64) -> String {
    ((porcentaje / 100. * 65536.).round() as u32).to_string()
}
// 0.1.0
// modificado en la 0.2.4 -- nunca devuelve un filtro de efectos
async fn sink_por_defecto() -> Result<String, String> {
    let defecto = run("pactl", &["get-default-sink"]).await?;
    // El atajo evita listar todo en cada tecla de volumen: en lo normal la
    // salida por defecto ya es la de verdad.
    if !defecto.starts_with("effect_input.") {
        return Ok(defecto);
    }
    let sinks = list("sinks").await?;
    Ok(salida_real(sinks.as_array().map_or(&[], Vec::as_slice), &defecto).to_owned())
}
/// Los filtros de Efectos de sonido son sinks para PipeWire, con volumen propio,
/// pero para quien escucha son la misma salida que tienen detrás.
// añadido en la 0.2.4
fn es_filtro(sink: &Value) -> bool {
    sink["properties"]["filter.smart"] == "true"
}
/// La salida que suena de verdad cuando `nombre` es un filtro: su destino o, si
/// está desenchufado (UCM retira el altavoz al meter el jack), la de más
/// prioridad que tenga algo conectado. Cualquier otro nombre vuelve igual.
// añadido en la 0.2.4
fn salida_real<'a>(sinks: &'a [Value], nombre: &'a str) -> &'a str {
    let Some(filtro) = sinks.iter().find(|s| s["name"] == nombre && es_filtro(s)) else {
        return nombre;
    };
    // Viene como SPA-JSON: `{ node.name = "alsa_output…" }`.
    let destino = filtro["properties"]["filter.smart.target"]
        .as_str()
        .and_then(|t| t.split('"').nth(1));
    let prioridad = |s: &Value| {
        s["properties"]["priority.session"]
            .as_str()
            .and_then(|p| p.parse::<i32>().ok())
            .unwrap_or(0)
    };
    let enchufada = |s: &Value| {
        s["ports"]
            .as_array()
            .is_none_or(|p| p.is_empty() || p.iter().any(|p| p["availability"] != "not available"))
    };
    sinks
        .iter()
        .find(|s| s["name"].as_str() == destino)
        .or_else(|| {
            sinks
                .iter()
                .filter(|s| !es_filtro(s) && enchufada(s))
                .max_by_key(|s| prioridad(s))
        })
        .and_then(|s| s["name"].as_str())
        .unwrap_or(nombre)
}
// 0.1.0
fn porcentaje_exacto(item: &Value) -> f64 {
    item["volume"]
        .as_object()
        .into_iter()
        .flat_map(|v| v.values())
        .filter_map(|v| v["value"].as_f64())
        .fold(0., f64::max)
        / 65536.
        * 100.
}
// 0.1.0
fn balance(item: &Value) -> i32 {
    let channel = |name: &str| item["volume"][name]["value"].as_f64().unwrap_or(0.);
    let left = channel("front-left");
    let right = channel("front-right");
    if left.max(right) == 0. {
        0
    } else {
        ((right - left) / left.max(right) * 100.).round() as i32
    }
}
// 0.1.0
fn volumen_mostrado(item: &Value) -> u32 {
    if es_altavoz(item["name"].as_str().unwrap_or_default()) {
        de_altavoz(porcentaje_exacto(item)).round() as u32
    } else {
        percent(item)
    }
}
// 0.1.0
fn device(item: &Value, default: &str) -> Value {
    json!({"index":item["index"],"name":item["name"],"description":item["description"],
        "state":item["state"],"volume":volumen_mostrado(item),"balance":balance(item),"muted":item["mute"],"isDefault":item["name"] == default,
        "ports":item["ports"],"activePort":item["active_port"],
        // El códec del enlace Bluetooth (sbc, aac, ldac…) y el formato del nodo: los enseña la vista de lo que suena.
        "codec":item["properties"]["api.bluez5.codec"],"spec":item["sample_specification"]})
}
// 0.1.0
pub async fn state() -> Result<Value, String> {
    let (sinks, sources, apps, cards, out, input) = tokio::try_join!(
        list("sinks"),
        list("sources"),
        list("sink-inputs"),
        list("cards"),
        run("pactl", &["get-default-sink"]),
        run("pactl", &["get-default-source"])
    )?;
    let sinks = sinks.as_array().ok_or(bookos_system::t(
        "Respuesta de audio inválida",
        "Invalid audio response",
    ))?;
    let real = salida_real(sinks, &out).to_owned();
    if real != out {
        // Con el filtro de salida por defecto, cualquier otro programa movería su
        // volumen y no el de verdad. WirePlumber lo elige solo al desenchufar los
        // auriculares si alguna vez se escogió a mano.
        run("pactl", &["set-default-sink", &real]).await?;
    }
    let out = real;
    let sinks: Vec<_> = sinks
        .iter()
        .filter(|v| !es_filtro(v))
        .map(|v| device(v, &out))
        .collect();
    let sources: Vec<_> = sources
        .as_array()
        .ok_or(bookos_system::t(
            "Respuesta de audio inválida",
            "Invalid audio response",
        ))?
        .iter()
        .filter(|v| !v["name"].as_str().unwrap_or_default().ends_with(".monitor"))
        .map(|v| device(v, &input))
        .collect();
    let apps: Vec<_> = apps
        .as_array()
        .ok_or(bookos_system::t(
            "Respuesta de audio inválida",
            "Invalid audio response",
        ))?
        .iter()
        .filter(|v| !es_lumina(&v["properties"]))
        .map(|v| {
            json!({"index":v["index"],
        "name":v["properties"]["application.name"],"volume":percent(v),"muted":v["mute"]})
        })
        .collect();
    Ok(
        json!({"output":sinks.iter().find(|v| v["isDefault"] == true),"input":sources.iter().find(|v| v["isDefault"] == true),
        "sinks":sinks,"sources":sources,"defaultSink":out,"defaultSource":input,"apps":apps,"cards":cards}),
    )
}

fn es_lumina(propiedades: &Value) -> bool {
    [
        "application.id",
        "application.process.binary",
        "application.name",
    ]
    .into_iter()
    .filter_map(|clave| propiedades[clave].as_str())
    .any(|nombre| {
        ["com.bookos.lumina", "bookos-lumina"]
            .iter()
            .any(|id| nombre.eq_ignore_ascii_case(id))
    })
}

// 0.1.0
fn target(t: &str) -> Result<(&str, &str), String> {
    match t {
        "@DEFAULT_AUDIO_SINK@" | "output" => Ok(("sink", "@DEFAULT_SINK@")),
        "@DEFAULT_AUDIO_SOURCE@" | "input" => Ok(("source", "@DEFAULT_SOURCE@")),
        _ => Err(bookos_system::t("Destino de audio desconocido", "Unknown audio target").into()),
    }
}
// 0.1.0
pub async fn perform(op: &Operation) -> Result<(), String> {
    match op {
        Operation::Volume { target: t, value } | Operation::VolumePreview { target: t, value } => {
            if *value > 150 {
                return Err(
                    bookos_system::t("Volumen fuera de rango", "Volume out of range").into(),
                );
            }
            let (kind, id) = target(t)?;
            // El volumen va al mismo sink con el que se eligió la escala: con
            // `@DEFAULT_SINK@`, si la salida cambiaba entre medias, el valor del
            // altavoz caía en los auriculares.
            let salida = if kind == "sink" {
                Some(sink_por_defecto().await?)
            } else {
                None
            };
            let valor = if salida.as_deref().is_some_and(es_altavoz) {
                crudo(a_altavoz(*value as f64))
            } else {
                format!("{value}%")
            };
            let id = salida.as_deref().unwrap_or(id);
            run("pactl", &[&format!("set-{kind}-volume"), id, &valor]).await?;
        }
        Operation::VolumeStep { step } => {
            if !(-100..=100).contains(step) {
                return Err(
                    bookos_system::t("Paso de volumen inválido", "Invalid volume step").into(),
                );
            }
            let defecto = sink_por_defecto().await?;
            let ya_desilenciado = if es_altavoz(&defecto) {
                // El paso va en la escala que se ve; sumárselo al porcentaje
                // de PipeWire movería la OSD a saltos irregulares bajo el 50 %.
                let sinks = list("sinks").await?;
                let actual = sinks
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| v["name"] == defecto.as_str())
                    .ok_or(bookos_system::t(
                        "No hay salida de audio",
                        "No audio output",
                    ))?;
                let ya_desilenciado = actual["mute"] == false;
                let visto = de_altavoz(porcentaje_exacto(actual)).round();
                let nuevo = (visto + *step as f64).clamp(0., 100.);
                run(
                    "pactl",
                    &["set-sink-volume", &defecto, &crudo(a_altavoz(nuevo))],
                )
                .await?;
                ya_desilenciado
            } else {
                run(
                    "wpctl",
                    &[
                        "set-volume",
                        "-l",
                        "1.0",
                        "@DEFAULT_AUDIO_SINK@",
                        &format!("{}%{}", step.abs(), if *step >= 0 { "+" } else { "-" }),
                    ],
                )
                .await?;
                false
            };
            if *step > 0 && !ya_desilenciado {
                run("pactl", &["set-sink-mute", &defecto, "0"]).await?;
            }
        }
        Operation::Mute { target: t, muted } | Operation::MutePreview { target: t, muted } => {
            let (kind, id) = target(t)?;
            let salida = if kind == "sink" {
                Some(sink_por_defecto().await?)
            } else {
                None
            };
            let id = salida.as_deref().unwrap_or(id);
            run(
                "pactl",
                &[
                    &format!("set-{kind}-mute"),
                    id,
                    match muted {
                        Some(true) => "1",
                        Some(false) => "0",
                        None => "toggle",
                    },
                ],
            )
            .await?;
        }
        Operation::AudioDefault { target, input } => {
            run(
                "pactl",
                &[
                    if *input {
                        "set-default-source"
                    } else {
                        "set-default-sink"
                    },
                    target,
                ],
            )
            .await?;
        }
        Operation::AppVolume { index, value } => {
            if *value > 150 {
                return Err(
                    bookos_system::t("Volumen fuera de rango", "Volume out of range").into(),
                );
            }
            run(
                "pactl",
                &[
                    "set-sink-input-volume",
                    &index.to_string(),
                    &format!("{value}%"),
                ],
            )
            .await?;
        }
        Operation::AppMute { index, muted } => {
            run(
                "pactl",
                &[
                    "set-sink-input-mute",
                    &index.to_string(),
                    if *muted { "1" } else { "0" },
                ],
            )
            .await?;
        }
        Operation::AudioBalance { balance } => {
            if !(-100..=100).contains(balance) {
                return Err(
                    bookos_system::t("Balance fuera de rango", "Balance out of range").into(),
                );
            }
            let s = state().await?;
            let visto = s["output"]["volume"].as_u64().ok_or(bookos_system::t(
                "No hay salida de audio",
                "No audio output",
            ))? as f64;
            let base = if es_altavoz(s["output"]["name"].as_str().unwrap_or_default()) {
                a_altavoz(visto)
            } else {
                visto
            };
            let balance = *balance as f64;
            let left = if balance > 0. {
                base * (100. - balance) / 100.
            } else {
                base
            };
            let right = if balance < 0. {
                base * (100. + balance) / 100.
            } else {
                base
            };
            run(
                "pactl",
                &[
                    "set-sink-volume",
                    s["defaultSink"].as_str().unwrap_or("@DEFAULT_SINK@"),
                    &crudo(left),
                    &crudo(right),
                ],
            )
            .await?;
        }
        Operation::MicrophonePower { enabled } => {
            let s = state().await?;
            for input in s["sources"].as_array().ok_or(bookos_system::t(
                "No hay entradas de audio",
                "No audio inputs",
            ))? {
                run(
                    "pactl",
                    &[
                        "set-source-mute",
                        input["name"]
                            .as_str()
                            .ok_or(bookos_system::t("Entrada inválida", "Invalid input"))?,
                        if *enabled { "0" } else { "1" },
                    ],
                )
                .await?;
            }
        }
        Operation::AudioProfile { card, profile } => {
            run("pactl", &["set-card-profile", card, profile]).await?;
        }
        _ => {
            return Err(bookos_system::t(
                "Operación de audio no válida",
                "Invalid audio operation",
            )
            .into());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_filtro_de_efectos_cuenta_como_la_salida_que_tiene_detras() {
        let sink = |nombre: &str, prioridad: &str, disponible: &str| {
            json!({"name": nombre, "properties": {"priority.session": prioridad},
                "ports": [{"availability": disponible}]})
        };
        let filtro = json!({"name": "effect_input.bookos_audio", "ports": [], "properties": {
            "filter.smart": "true", "filter.smart.target": "{ node.name = \"alsa.Speaker\" }"}});
        let altavoz = sink("alsa.Speaker", "1000", "availability unknown");
        let cascos = sink("alsa.Headphones", "1009", "available");
        let hdmi = sink("alsa.HDMI1", "2000", "not available");
        let con_altavoz = [hdmi.clone(), filtro.clone(), altavoz];
        assert_eq!(
            salida_real(&con_altavoz, "effect_input.bookos_audio"),
            "alsa.Speaker"
        );
        assert_eq!(salida_real(&con_altavoz, "alsa.HDMI1"), "alsa.HDMI1");
        // Con el jack puesto el altavoz no existe: ni el filtro ni un HDMI vacío.
        let con_cascos = [hdmi, filtro, cascos];
        assert_eq!(
            salida_real(&con_cascos, "effect_input.bookos_audio"),
            "alsa.Headphones"
        );
    }

    #[tokio::test]
    #[ignore = "toca la salida por defecto de la sesión; necesita el filtro de efectos en marcha"]
    async fn repara_la_salida_si_es_el_filtro_en_la_sesion() {
        let filtro = "effect_input.bookos_audio";
        run("pactl", &["set-default-sink", filtro]).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(run("pactl", &["get-default-sink"]).await.unwrap(), filtro);
        let s = state().await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let defecto = run("pactl", &["get-default-sink"]).await.unwrap();
        assert!(!defecto.starts_with("effect_"), "{defecto}");
        assert_eq!(s["defaultSink"], defecto.as_str());
        assert_eq!(s["output"]["name"], defecto.as_str());
        let filtros = s["sinks"].as_array().unwrap().iter();
        assert_eq!(
            filtros
                .filter(|v| v["name"].as_str().unwrap().starts_with("effect_"))
                .count(),
            0
        );
    }

    #[test]
    fn solo_oculta_la_salida_de_lumina_en_el_mezclador() {
        for propiedades in [
            json!({"application.name": "bookos-lumina"}),
            json!({"application.process.binary": "bookos-lumina", "application.name": "WebKit"}),
            json!({"application.id": "com.bookos.lumina"}),
        ] {
            assert!(es_lumina(&propiedades));
        }
        assert!(!es_lumina(&json!({"application.name": "BookOS Player"})));
        assert!(!es_lumina(&json!({"application.name": "Lumina Studio"})));
    }

    #[tokio::test]
    async fn exit_status_is_authoritative() {
        assert!(run("false", &[]).await.is_err());
        assert_eq!(
            run("printf", &["%s", "a:'雪;$(no)"]).await.unwrap(),
            "a:'雪;$(no)"
        );
    }
    #[tokio::test]
    async fn timeout_is_bounded() {
        let start = std::time::Instant::now();
        assert!(
            run_with_timeout("sleep", &["30"], Duration::from_millis(30))
                .await
                .unwrap_err()
                .contains(bookos_system::t("tiempo", "timed out"))
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn balance_does_not_reduce_master_volume() {
        let v = json!({"volume":{"front-left":{"value_percent":"40%","value":40},"front-right":{"value_percent":"80%","value":80}}});
        assert_eq!(percent(&v), 80);
        assert_eq!(balance(&v), 50);
    }
    #[test]
    fn la_escala_del_altavoz_ida_y_vuelta() {
        for p in [0., 1., 5., 20., 49., 50., 75., 100.] {
            assert!((de_altavoz(a_altavoz(p)) - p).abs() < 1e-9, "{p}");
        }
        // 20 % suena a −22,8 dB en vez de −41,9.
        assert!((60. * (a_altavoz(20.) / 100.).log10() + 22.8).abs() < 0.1);
        assert_eq!(a_altavoz(80.), 80.);
        assert!(es_altavoz(
            "alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Speaker__sink"
        ));
        assert!(!es_altavoz(
            "alsa_output.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Headphones__sink"
        ));
    }
    #[test]
    fn parses_structured_volume() {
        assert_eq!(
            percent(&json!({"volume":{"front-left":{"value_percent":"72%"}}})),
            72
        );
    }
}

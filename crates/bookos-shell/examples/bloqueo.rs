//! Previsualiza la pantalla de bloqueo en PNG, sin compositor.
//!
//! `cargo run -p bookos-shell --example bloqueo [carátula]` deja en
//! `/tmp/bloqueo/` una imagen por tema, con y sin música. El buffer del bloqueo
//! es transparente; aquí se compone sobre el fondo de `panel.conf` y el velo
//! de la canción, que en la sesión pone el compositor, para juzgar la tarjeta
//! contra lo que de verdad tiene detrás.

use bookos_shell::bloqueo::{Capa, Estado};
use bookos_shell::tema::Tema;
use bookos_shell::{Config, Shell};

const ESCALA: f32 = 1.75;

fn main() {
    std::fs::create_dir_all("/tmp/bloqueo").expect("crear /tmp/bloqueo");
    let caratula = std::env::args().nth(1);
    let base = Config::cargar();
    for (etiqueta, tema, fondo) in [
        ("oscuro", Tema::Oscuro, base.fondo_oscuro.clone()),
        ("claro", Tema::Claro, base.fondo_claro.clone()),
    ] {
        for (variante, sonando) in [
            ("sin-musica", None),
            ("bateria", None),
            ("wifi", None),
            ("apagar", None),
            ("confirmar", None),
            ("fallo", None),
            ("comprobando", None),
            ("musica", Some(cancion(None))),
            // añadido en la 0.2.4 -- la isla plegada con avisos debajo, y desplegados.
            ("avisos", Some(cancion(None))),
            ("avisos-abiertos", Some(cancion(None))),
            ("caratula", caratula.as_deref().map(|c| cancion(Some(c)))),
            ("agarrada", caratula.as_deref().map(|c| cancion(Some(c)))),
        ] {
            if matches!(variante, "caratula" | "agarrada") && sonando.is_none() {
                continue;
            }
            let mut config = Config {
                tema,
                ..Config::cargar()
            };
            // Con animaciones, la foto saldría a mitad de la entrada.
            config.bloqueo.animaciones = false;
            let pantalla = (2880.0 / ESCALA, 1800.0 / ESCALA);
            let mut shell = Shell::con_config(pantalla.0 as u32, ESCALA, config);
            shell.bloquear("10:42".into(), "lunes, 29 de septiembre".into(), pantalla);
            // La primera pasada asienta la entrada; sin ella no hay nada que pulsar.
            shell.bloqueo_avanzar_entrada(std::time::Instant::now());
            // Con carátula hace de BookOS Player: aleatorio puesto y repetir
            // la canción, para ver los cinco mandos. Sin ella, otro
            // reproductor con los tres de siempre.
            // modificado en la 0.2.3
            let modos = if matches!(variante, "caratula" | "agarrada") {
                (Some(true), Some(bookos_shell::medios::Repetir::Cancion))
            } else {
                (None, None)
            };
            shell.bloqueo_medio(sonando, modos);
            if variante.starts_with("avisos") {
                let b = shell.bloqueo_mut().expect("bloqueo puesto");
                let ahora = std::time::Instant::now();
                b.poner_avisos(
                    ["Mensajes", "Correo", "Calendario", "Firefox"]
                        .iter()
                        .enumerate()
                        .map(|(i, app)| bookos_shell::bloqueo::AvisoBloqueo {
                            id: i as u32 + 1,
                            app: (*app).into(),
                            icono: bookos_shell::icono::propio("notificaciones"),
                            llegada: ahora - std::time::Duration::from_secs(i as u64 * 700),
                            cuantos: i + 1,
                        })
                        .collect(),
                );
                if variante == "avisos-abiertos" {
                    pulsar(&mut shell, Capa::FondoAvisos, 20.0, 20.0);
                }
            }
            // modificado en la 0.2.4 -- los tres menús, contando desde la derecha.
            let boton = match variante {
                "bateria" => Some(120.0),
                "wifi" => Some(66.0),
                "apagar" | "confirmar" => Some(22.0),
                _ => None,
            };
            if let Some(desde_la_derecha) = boton {
                let ancho = shell
                    .bloqueo_trazo(Capa::Energia)
                    .expect("la fila se ve")
                    .rect
                    .2;
                pulsar(&mut shell, Capa::Energia, ancho - desde_la_derecha, 22.0);
            }
            if variante == "confirmar" {
                pulsar(&mut shell, Capa::FondoMenu, 80.0, 28.0);
            }
            match variante {
                "fallo" => {
                    shell.bloqueo_estado(0, Estado::Fallo);
                }
                "comprobando" => {
                    shell.bloqueo_estado(8, Estado::Comprobando);
                }
                _ => {}
            }
            // añadido en la 0.2.3 -- la barra agarrada al 60 %: engorda y los
            // tiempos siguen al dedo. 16 y 308 son sus márgenes y su ancho.
            if matches!(variante, "caratula" | "agarrada") {
                pulsar(&mut shell, Capa::FondoMedios, 100.0, 30.0);
            }
            if variante == "agarrada" {
                pulsar(&mut shell, Capa::FondoMedios, 16.0 + 308.0 * 0.6, 110.0);
            }
            let (w, h) = shell.bloqueo_buffer_size().expect("bloqueo puesto");
            let mut buf = vec![0u8; (w * h * 4) as usize];
            shell.draw_bloqueo(&mut buf);
            // añadido en la 0.2.0 -- los PNG de cada capa permiten detectar recortes sin arrancar una sesión.
            for capa in Capa::TODAS {
                let Some((cw, ch)) = shell.bloqueo_tamano_capa(capa) else {
                    continue;
                };
                let cw = (bookos_shell::a_pixel_entero(cw, ESCALA) * ESCALA) as u32;
                let ch = (bookos_shell::a_pixel_entero(ch, ESCALA) * ESCALA) as u32;
                let mut capa_buf = vec![0u8; (cw * ch * 4) as usize];
                shell.draw_bloqueo_capa(capa, &mut capa_buf);
                volcar(
                    &format!("{variante}-{etiqueta}-{capa:?}"),
                    &capa_buf,
                    cw,
                    ch,
                    None,
                );
            }
            volcar(
                &format!("{variante}-{etiqueta}"),
                &buf,
                w,
                h,
                fondo.as_deref(),
            );
        }
    }
}

/// Un clic en `(dx, dy)` desde la esquina de una capa.
fn pulsar(shell: &mut Shell, capa: Capa, dx: f32, dy: f32) {
    let (x, y, _, _) = shell.bloqueo_trazo(capa).expect("la capa se ve").rect;
    shell.bloqueo_pulsado(x + dx, y + dy);
}

fn cancion(caratula: Option<&str>) -> bookos_shell::medios::Sonando {
    bookos_shell::medios::Sonando {
        bus: "org.mpris.MediaPlayer2.prueba".into(),
        aplicacion: "Prueba".into(),
        caratula: caratula.map(str::to_owned),
        titulo: "Cielo de invierno".into(),
        artista: "La Habitación Roja".into(),
        reproduciendo: true,
        posicion: Some(78),
        duracion: Some(214),
        posicion_ms: Some(78_000),
        duracion_ms: Some(214_000),
        calidad: Some(bookos_shell::medios::Calidad {
            codec: "FLAC".into(),
            frecuencia: 96_000,
            bits: 24,
            tasa: 0,
        }),
    }
}

fn volcar(
    nombre: &str,
    buf: &[u8],
    w: u32,
    h: u32,
    fondo: Option<&str>,
) {
    let mut lienzo = fondo
        .and_then(|f| image::open(f).ok())
        .map(|i| {
            i.resize_to_fill(w, h, image::imageops::FilterType::Triangle)
                .to_rgba8()
        })
        .unwrap_or_else(|| image::RgbaImage::from_pixel(w, h, image::Rgba([40, 40, 48, 255])));
    // El buffer viene en B,G,R,A premultiplicado.
    for (p, q) in lienzo.pixels_mut().zip(buf.as_chunks::<4>().0) {
        let a = q[3] as f32 / 255.0;
        for (c, o) in p.0.iter_mut().zip([q[2], q[1], q[0]]) {
            *c = (o as f32 + *c as f32 * (1.0 - a)).min(255.0) as u8;
        }
    }
    let ruta = format!("/tmp/bloqueo/{nombre}.png");
    lienzo.save(&ruta).expect("escribir PNG");
    println!("{ruta}  {w}×{h}");
}

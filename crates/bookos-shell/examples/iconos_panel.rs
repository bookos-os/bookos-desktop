//! Vuelca el panel con los iconos de estado nuevos (estilo de la batería).
//!
//! `cargo run -p bookos-shell --example iconos_panel` deja
//! `/tmp/iconos_panel/panel.png`. Los estados son los reales de la máquina: red,
//! Bluetooth, volumen y brillo tal como estén ahora.

use image::codecs::png::PngEncoder;
use image::{ExtendedColorType, ImageEncoder as _};

use bookos_shell::{Config, Shell};

fn main() {
    let salida = std::path::Path::new("/tmp/iconos_panel");
    std::fs::create_dir_all(salida).expect("crear la carpeta de salida");
    let derecha = [
        "privacidad",
        "monitor",
        "trafico",
        "consumo",
        "bateria",
        "usuarios",
        "bluetooth",
        "red",
        "volumen",
        "brillo",
        "notificaciones",
        "control",
        "reloj",
    ];
    let config = Config {
        centro: None,
        derecha: derecha.iter().map(|n| (*n).to_owned()).collect(),
        ..Config::default()
    };
    let mut shell = Shell::con_config(1280, 2.0, config);
    // El servicio del sistema tarda en dar la primera instantánea.
    std::thread::sleep(std::time::Duration::from_millis(1500));
    shell.refresh();
    // Espera a que el anillo termine de entrar.
    shell.poner_privacidad(bookos_shell::Privacidad {
        microfono: true,
        camara: true,
        pantalla: false,
    });
    std::thread::sleep(std::time::Duration::from_millis(800));
    shell.refresh();
    let (w, h) = shell.panel_buffer_size();
    let mut buf = vec![0u8; (w * h * 4) as usize];
    shell.draw_panel(&mut buf);
    for p in buf.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let ruta = salida.join("panel.png");
    let fichero = std::fs::File::create(&ruta).expect("carpeta de salida creada");
    PngEncoder::new(std::io::BufWriter::new(fichero))
        .write_image(&buf, w, h, ExtendedColorType::Rgba8)
        .expect("PNG del tamaño del buffer");
    println!("{}  {w}×{h}", ruta.display());
}

//! `org.freedesktop.FileManager1`: el «Mostrar en la carpeta» de navegadores y
//! demás aplicaciones, atendido con bookos-explorer.
//!
//! Lo sirve el compositor y no un fichero de activación del explorador porque
//! Dolphin instala el suyo para el mismo nombre y, con dos en la misma carpeta,
//! gana el que el bus lea antes. Con el nombre tomado desde que arranca la
//! sesión no hay activación que valga.

use std::path::Path;

use smithay::reexports::calloop::channel::Sender;

use crate::portal::Aviso;

pub const NOMBRE: &str = "org.freedesktop.FileManager1";
const RUTA: &str = "/org/freedesktop/FileManager1";

struct GestorArchivos {
    canal: Sender<Aviso>,
}

/// Los argumentos de cada ventana del explorador. De varios elementos de la
/// misma carpeta solo queda el primero: el explorador marca uno por ventana, y
/// diez descargas seleccionadas no pueden abrir diez ventanas iguales.
fn argumentos(uris: Vec<String>, mostrar: bool) -> Vec<Vec<String>> {
    let mut carpetas = Vec::new();
    uris.into_iter()
        // Solo rutas locales; además impide colar opciones (`--…`) por el bus.
        .filter(|uri| uri.starts_with("file://"))
        .filter_map(|uri| {
            let limpia = uri.trim_end_matches('/');
            let carpeta = if mostrar {
                Path::new(limpia).parent()?.to_owned()
            } else {
                limpia.into()
            };
            if carpetas.contains(&carpeta) {
                return None;
            }
            carpetas.push(carpeta);
            Some(if mostrar {
                vec!["--mostrar".into(), uri]
            } else {
                vec![uri]
            })
        })
        .collect()
}

impl GestorArchivos {
    fn abrir(&self, uris: Vec<String>, mostrar: bool) {
        for argumentos in argumentos(uris, mostrar) {
            let _ = self.canal.send(Aviso::Explorador { argumentos });
        }
    }
}

#[zbus::interface(name = "org.freedesktop.FileManager1")]
impl GestorArchivos {
    fn show_folders(&self, uris: Vec<String>, _startup_id: String) {
        self.abrir(uris, false);
    }

    fn show_items(&self, uris: Vec<String>, _startup_id: String) {
        self.abrir(uris, true);
    }

    /// El explorador no abre sus propiedades desde fuera: enseñar el elemento
    /// es lo más cercano, y mejor que un error en la aplicación que lo pide.
    fn show_item_properties(&self, uris: Vec<String>, _startup_id: String) {
        self.abrir(uris, true);
    }
}

/// Se cuelga de la conexión del portal. Si otro gestor tiene ya el nombre,
/// `vigilar_nombres` lo vuelve a pedir hasta que lo suelte.
pub fn arrancar(conexion: &zbus::blocking::Connection, canal: Sender<Aviso>) {
    if let Err(err) = conexion.object_server().at(RUTA, GestorArchivos { canal }) {
        tracing::warn!("sin {NOMBRE} en {RUTA}: {err}");
        return;
    }
    if let Err(err) = conexion.request_name(NOMBRE) {
        tracing::warn!("sin {NOMBRE}: {err}");
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn uris(lista: &[&str]) -> Vec<String> {
        lista.iter().map(|u| u.to_string()).collect()
    }

    #[test]
    fn varios_elementos_de_una_carpeta_abren_una_sola_ventana() {
        assert_eq!(
            argumentos(
                uris(&["file:///d/a.zip", "file:///d/b.zip", "file:///otra/c.zip"]),
                true
            ),
            [
                uris(&["--mostrar", "file:///d/a.zip"]),
                uris(&["--mostrar", "file:///otra/c.zip"]),
            ]
        );
    }

    #[test]
    fn dos_carpetas_hermanas_se_abren_las_dos() {
        assert_eq!(
            argumentos(uris(&["file:///d/uno/", "file:///d/dos"]), false),
            [uris(&["file:///d/uno/"]), uris(&["file:///d/dos"])]
        );
    }

    #[test]
    fn lo_que_no_es_una_ruta_local_se_ignora() {
        assert!(argumentos(uris(&["--bookos-portal", "https://bookos.es"]), true).is_empty());
    }
}

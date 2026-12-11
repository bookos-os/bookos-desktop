use std::io::Read;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use bookos_relevo::{consultar_en, disponible_en, retener_en, soltar_en};

fn carpeta_temporal(etiqueta: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "bookos-relevo-test-{etiqueta}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct GuardiaHijo(Child);
impl Drop for GuardiaHijo {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn esperar_socket(ruta: &std::path::Path) {
    let limite = Instant::now() + Duration::from_secs(3);
    while Instant::now() < limite {
        if disponible_en(ruta) && UnixStream::connect(ruta).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("el demonio no creó el socket a tiempo: {ruta:?}");
}

fn uid_actual() -> u32 {
    // SAFETY: `getuid()` no falla.
    unsafe { libc::getuid() }
}

#[test]
fn ciclo_hold_query_release_cierra_fd_y_termina() {
    let dir = carpeta_temporal("ciclo");
    let sock = dir.join("relevo.sock");
    let bin = env!("CARGO_BIN_EXE_bookos-relevo");
    let child = Command::new(bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--permitir-uid",
            &uid_actual().to_string(),
            "--sin-drm-check",
            "--timeout-ms",
            "4000",
            "--inactivo-ms",
            "4000",
        ])
        .spawn()
        .unwrap();
    let mut guardia = GuardiaHijo(child);
    esperar_socket(&sock);

    let (mut lector, escritor) = std::io::pipe().unwrap();
    retener_en(&sock, escritor.as_fd(), 1, Some((640.5, 480.25))).unwrap();
    drop(escritor);

    let estado = consultar_en(&sock, 1).expect("debe haber relevo activo en vt 1");
    assert_eq!(estado.cursor, Some((640.5, 480.25)));
    assert!(consultar_en(&sock, 2).is_none(), "otro VT no debe ver el relevo");

    soltar_en(&sock, 1).unwrap();

    let mut buf = [0u8; 8];
    let n = lector.read(&mut buf).unwrap();
    assert_eq!(n, 0, "el extremo retenido debe haberse cerrado al soltar");

    let status = guardia.0.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rechaza_hold_si_uid_no_autorizado() {
    let dir = carpeta_temporal("uid");
    let sock = dir.join("relevo.sock");
    let bin = env!("CARGO_BIN_EXE_bookos-relevo");
    let uid_ajeno = uid_actual().saturating_add(12345);
    let child = Command::new(bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--permitir-uid",
            &uid_ajeno.to_string(),
            "--sin-drm-check",
            "--inactivo-ms",
            "400",
        ])
        .spawn()
        .unwrap();
    let mut guardia = GuardiaHijo(child);
    esperar_socket(&sock);

    let (_lector, escritor) = std::io::pipe().unwrap();
    let err = retener_en(&sock, escritor.as_fd(), 1, None).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied);

    let status = guardia.0.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn expira_automaticamente_y_cierra_fd() {
    let dir = carpeta_temporal("timeout");
    let sock = dir.join("relevo.sock");
    let bin = env!("CARGO_BIN_EXE_bookos-relevo");
    let child = Command::new(bin)
        .args([
            "--socket",
            sock.to_str().unwrap(),
            "--permitir-uid",
            &uid_actual().to_string(),
            "--sin-drm-check",
            "--timeout-ms",
            "150",
            "--inactivo-ms",
            "2000",
        ])
        .spawn()
        .unwrap();
    let mut guardia = GuardiaHijo(child);
    esperar_socket(&sock);

    let (mut lector, escritor) = std::io::pipe().unwrap();
    retener_en(&sock, escritor.as_fd(), 1, None).unwrap();
    drop(escritor);

    let mut buf = [0u8; 8];
    let n = lector.read(&mut buf).unwrap();
    assert_eq!(n, 0, "el timeout debe soltar el FD y cerrar el pipe");

    let status = guardia.0.wait().unwrap();
    assert!(status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

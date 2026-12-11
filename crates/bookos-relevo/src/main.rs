use std::ffi::CStr;
use std::io;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bookos_relevo::{
    Codigo, Operacion, Respuesta, enviar_respuesta, es_dispositivo_drm, peer_uid,
    recibir_peticion,
};

static SALIR: AtomicBool = AtomicBool::new(false);

extern "C" fn manejar_senal(_: libc::c_int) {
    SALIR.store(true, Ordering::SeqCst);
}

fn instalar_senales() {
    // SAFETY: `manejar_senal` solo escribe un `AtomicBool` async-signal-safe.
    unsafe {
        let mut sa: libc::sigaction = std::mem::zeroed();
        sa.sa_sigaction = manejar_senal as *const () as usize;
        sa.sa_flags = 0;
        libc::sigaction(libc::SIGTERM, &sa, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &sa, std::ptr::null_mut());
    }
}

fn uid_de_usuario(nombre: &CStr) -> Option<u32> {
    // SAFETY: `getpwnam_r` escribe en `pwd` usando `buf`; sin hilos concurrentes aquí.
    unsafe {
        let mut pwd: libc::passwd = std::mem::zeroed();
        let mut buf = vec![0u8; 4096];
        let mut res: *mut libc::passwd = std::ptr::null_mut();
        let rc = libc::getpwnam_r(
            nombre.as_ptr(),
            &mut pwd,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut res,
        );
        if rc == 0 && !res.is_null() {
            Some(pwd.pw_uid)
        } else {
            None
        }
    }
}

struct RelevoActivo {
    _drm_fd: OwnedFd,
    vt: u32,
    cursor: Option<(f32, f32)>,
    expira: Instant,
}

struct EstadoServidor {
    relevo: Option<RelevoActivo>,
    vtcons_desvinculados: Vec<PathBuf>,
    tocar_vtcon: bool,
}

impl EstadoServidor {
    fn nuevo(tocar_vtcon: bool) -> Self {
        Self {
            relevo: None,
            vtcons_desvinculados: Vec::new(),
            tocar_vtcon,
        }
    }

    fn desvincular_fbcon(&mut self) {
        if !self.tocar_vtcon {
            return;
        }
        let Ok(entradas) = std::fs::read_dir("/sys/class/vtconsole") else {
            return;
        };
        for entrada in entradas.flatten() {
            let ruta = entrada.path();
            let Ok(nombre) = std::fs::read_to_string(ruta.join("name")) else {
                continue;
            };
            if !nombre.contains("frame buffer device") {
                continue;
            }
            let bind = ruta.join("bind");
            let Ok(valor) = std::fs::read_to_string(&bind) else {
                continue;
            };
            if valor.trim() == "1"
                && std::fs::write(&bind, b"0\n").is_ok()
                && !self.vtcons_desvinculados.contains(&bind)
            {
                self.vtcons_desvinculados.push(bind);
            }
        }
    }

    fn restaurar_vtcon(&mut self) {
        for bind in self.vtcons_desvinculados.drain(..) {
            let _ = std::fs::write(&bind, b"1\n");
        }
    }

    fn soltar(&mut self) {
        self.relevo = None;
        self.restaurar_vtcon();
    }
}

impl Drop for EstadoServidor {
    fn drop(&mut self) {
        self.soltar();
    }
}

struct Config {
    socket_ruta: Option<PathBuf>,
    uid_extra: Option<u32>,
    timeout: Duration,
    inactivo: Duration,
    drm_check: bool,
    tocar_vtcon: bool,
}

fn parsear_args() -> Result<Config, String> {
    let mut cfg = Config {
        socket_ruta: None,
        uid_extra: None,
        timeout: Duration::from_millis(8000),
        inactivo: Duration::from_millis(2000),
        drm_check: true,
        tocar_vtcon: true,
    };
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                let ruta = args.next().ok_or("falta la ruta tras --socket")?;
                cfg.socket_ruta = Some(PathBuf::from(ruta));
            }
            "--permitir-uid" => {
                let val = args.next().ok_or("falta el UID tras --permitir-uid")?;
                let uid = val
                    .parse::<u32>()
                    .map_err(|_| format!("UID inválido: {val}"))?;
                cfg.uid_extra = Some(uid);
            }
            "--timeout-ms" => {
                let val = args.next().ok_or("falta el valor tras --timeout-ms")?;
                let ms = val
                    .parse::<u64>()
                    .map_err(|_| format!("timeout inválido: {val}"))?;
                cfg.timeout = Duration::from_millis(ms.max(10));
            }
            "--inactivo-ms" => {
                let val = args.next().ok_or("falta el valor tras --inactivo-ms")?;
                let ms = val
                    .parse::<u64>()
                    .map_err(|_| format!("inactivo inválido: {val}"))?;
                cfg.inactivo = Duration::from_millis(ms.max(10));
            }
            "--sin-drm-check" => {
                cfg.drm_check = false;
                cfg.tocar_vtcon = false;
            }
            "--help" | "-h" => {
                println!(
                    "Uso: bookos-relevo [--socket RUTA] [--permitir-uid UID] [--timeout-ms MS] [--inactivo-ms MS] [--sin-drm-check]"
                );
                std::process::exit(0);
            }
            otro => return Err(format!("argumento desconocido: {otro}")),
        }
    }
    Ok(cfg)
}

fn abrir_listener(ruta: Option<&Path>) -> io::Result<(UnixListener, Option<PathBuf>)> {
    if let Some(ruta) = ruta {
        if let Some(padre) = ruta.parent() {
            std::fs::create_dir_all(padre)?;
        }
        let _ = std::fs::remove_file(ruta);
        let listener = UnixListener::bind(ruta)?;
        listener.set_nonblocking(true)?;
        return Ok((listener, Some(ruta.to_path_buf())));
    }

    let listen_pid = std::env::var("LISTEN_PID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok());
    let listen_fds = std::env::var("LISTEN_FDS")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    if listen_pid == Some(std::process::id()) && listen_fds >= 1 {
        // SAFETY: systemd entrega el primer socket activado en el descriptor 3.
        let listener = unsafe { UnixListener::from_raw_fd(3) };
        listener.set_nonblocking(true)?;
        return Ok((listener, None));
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "sin socket de systemd (LISTEN_PID/LISTEN_FDS) ni --socket",
    ))
}

fn autorizado_hold(uid: u32, greeter_uid: Option<u32>, extra: Option<u32>) -> bool {
    uid == 0 || greeter_uid == Some(uid) || extra == Some(uid)
}

fn responder(stream: &std::os::unix::net::UnixStream, codigo: Codigo, cursor: Option<(f32, f32)>) {
    let _ = enviar_respuesta(stream, &Respuesta { codigo, cursor });
}

fn run() -> io::Result<()> {
    let cfg = parsear_args().map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
    instalar_senales();

    let (listener, ruta_propia) = abrir_listener(cfg.socket_ruta.as_deref())?;
    let greeter_uid = uid_de_usuario(c"bookos-greeter");
    let mut estado = EstadoServidor::nuevo(cfg.tocar_vtcon);
    let mut inactivo_desde = Instant::now();
    let mut terminar_tras_soltar = false;

    while !SALIR.load(Ordering::SeqCst) {
        let ahora = Instant::now();
        if let Some(ref relevo) = estado.relevo {
            if ahora >= relevo.expira {
                eprintln!(
                    "bookos-relevo: tiempo máximo agotado para vt {}, liberando DRM",
                    relevo.vt
                );
                estado.soltar();
                break;
            }
        } else if terminar_tras_soltar || ahora.saturating_duration_since(inactivo_desde) >= cfg.inactivo
        {
            break;
        }

        let espera_ms = if let Some(ref relevo) = estado.relevo {
            relevo
                .expira
                .saturating_duration_since(ahora)
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32
        } else {
            cfg.inactivo
                .saturating_sub(ahora.saturating_duration_since(inactivo_desde))
                .as_millis()
                .clamp(1, i32::MAX as u128) as i32
        };

        let mut pfd = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: `pfd` es válido durante la llamada a `poll`.
        let rc = unsafe { libc::poll(&mut pfd, 1, espera_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if rc == 0 {
            continue;
        }

        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
                    let Ok((pet, fd_recibido)) = recibir_peticion(&stream) else {
                        continue;
                    };
                    let ahora = Instant::now();
                    match pet.operacion {
                        Operacion::Hold => {
                            let ok_uid = peer_uid(&stream).is_ok_and(|uid| {
                                autorizado_hold(uid, greeter_uid, cfg.uid_extra)
                            });
                            if !ok_uid {
                                responder(&stream, Codigo::Denegado, None);
                                continue;
                            }
                            let Some(fd) = fd_recibido else {
                                responder(&stream, Codigo::Invalido, None);
                                continue;
                            };
                            if cfg.drm_check && !es_dispositivo_drm(fd.as_fd()) {
                                responder(&stream, Codigo::Invalido, None);
                                continue;
                            }
                            if pet.vt == 0 {
                                responder(&stream, Codigo::Invalido, None);
                                continue;
                            }
                            estado.desvincular_fbcon();
                            estado.relevo = Some(RelevoActivo {
                                _drm_fd: fd,
                                vt: pet.vt,
                                cursor: pet.cursor,
                                expira: ahora + cfg.timeout,
                            });
                            terminar_tras_soltar = false;
                            responder(&stream, Codigo::Ok, None);
                        }
                        Operacion::Query => {
                            if let Some(ref relevo) = estado.relevo
                                && ahora < relevo.expira
                                && relevo.vt == pet.vt
                            {
                                responder(&stream, Codigo::Ok, relevo.cursor);
                            } else {
                                responder(&stream, Codigo::Inactivo, None);
                            }
                        }
                        Operacion::Release => {
                            if let Some(ref relevo) = estado.relevo {
                                if pet.vt == 0 || relevo.vt == pet.vt {
                                    estado.soltar();
                                    terminar_tras_soltar = true;
                                    responder(&stream, Codigo::Ok, None);
                                    break;
                                }
                                responder(&stream, Codigo::Inactivo, None);
                            } else {
                                responder(&stream, Codigo::Inactivo, None);
                            }
                        }
                    }
                    inactivo_desde = Instant::now();
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    estado.soltar();
    if let Some(ruta) = ruta_propia {
        let _ = std::fs::remove_file(ruta);
    }
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("bookos-relevo: {err}");
        std::process::exit(1);
    }
}

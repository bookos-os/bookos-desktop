//! Protocolo IPC y utilidades para retener el descriptor DRM/KMS entre
//! `bookos-comp --greeter` y el compositor de la sesión del usuario.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

pub const SOCKET_RUTA: &str = "/run/bookos-relevo/socket";
const MAGIA: [u8; 4] = *b"BKR1";
const FLAG_CURSOR: u8 = 1 << 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Operacion {
    Hold = 1,
    Query = 2,
    Release = 3,
}

impl Operacion {
    fn desde_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Hold),
            2 => Some(Self::Query),
            3 => Some(Self::Release),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Codigo {
    Ok = 0,
    Inactivo = 1,
    Denegado = 2,
    Invalido = 3,
}

impl Codigo {
    fn desde_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Ok),
            1 => Some(Self::Inactivo),
            2 => Some(Self::Denegado),
            3 => Some(Self::Invalido),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EstadoRelevo {
    pub cursor: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peticion {
    pub operacion: Operacion,
    pub vt: u32,
    pub cursor: Option<(f32, f32)>,
}

impl Peticion {
    pub const TAM: usize = 24;

    pub fn codificar(&self) -> [u8; Self::TAM] {
        let mut buf = [0u8; Self::TAM];
        buf[0..4].copy_from_slice(&MAGIA);
        buf[4] = self.operacion as u8;
        let (flags, cx, cy) = match self.cursor {
            Some((x, y)) => (FLAG_CURSOR, x, y),
            None => (0, 0.0, 0.0),
        };
        buf[5] = flags;
        buf[8..12].copy_from_slice(&self.vt.to_le_bytes());
        buf[12..16].copy_from_slice(&cx.to_le_bytes());
        buf[16..20].copy_from_slice(&cy.to_le_bytes());
        buf
    }

    pub fn decodificar(buf: &[u8; Self::TAM]) -> Option<Self> {
        if buf[0..4] != MAGIA {
            return None;
        }
        let operacion = Operacion::desde_u8(buf[4])?;
        let flags = buf[5];
        let vt = u32::from_le_bytes(buf[8..12].try_into().ok()?);
        let cursor = if flags & FLAG_CURSOR != 0 {
            let x = f32::from_le_bytes(buf[12..16].try_into().ok()?);
            let y = f32::from_le_bytes(buf[16..20].try_into().ok()?);
            (x.is_finite() && y.is_finite()).then_some((x, y))
        } else {
            None
        };
        Some(Self {
            operacion,
            vt,
            cursor,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Respuesta {
    pub codigo: Codigo,
    pub cursor: Option<(f32, f32)>,
}

impl Respuesta {
    pub const TAM: usize = 16;

    pub fn codificar(&self) -> [u8; Self::TAM] {
        let mut buf = [0u8; Self::TAM];
        buf[0..4].copy_from_slice(&MAGIA);
        buf[4] = self.codigo as u8;
        let (flags, cx, cy) = match self.cursor {
            Some((x, y)) => (FLAG_CURSOR, x, y),
            None => (0, 0.0, 0.0),
        };
        buf[5] = flags;
        buf[8..12].copy_from_slice(&cx.to_le_bytes());
        buf[12..16].copy_from_slice(&cy.to_le_bytes());
        buf
    }

    pub fn decodificar(buf: &[u8; Self::TAM]) -> Option<Self> {
        if buf[0..4] != MAGIA {
            return None;
        }
        let codigo = Codigo::desde_u8(buf[4])?;
        let flags = buf[5];
        let cursor = if flags & FLAG_CURSOR != 0 {
            let x = f32::from_le_bytes(buf[8..12].try_into().ok()?);
            let y = f32::from_le_bytes(buf[12..16].try_into().ok()?);
            (x.is_finite() && y.is_finite()).then_some((x, y))
        } else {
            None
        };
        Some(Self { codigo, cursor })
    }
}

#[repr(C)]
union CmsgBuf {
    _align: libc::cmsghdr,
    buf: [u8; 64],
}

pub fn enviar_peticion(
    stream: &UnixStream,
    pet: &Peticion,
    fd: Option<BorrowedFd<'_>>,
) -> io::Result<()> {
    let mut payload = pet.codificar();
    let mut iov = libc::iovec {
        iov_base: payload.as_mut_ptr().cast(),
        iov_len: payload.len(),
    };
    let mut cmsg_storage = CmsgBuf { buf: [0u8; 64] };
    // SAFETY: `CMSG_SPACE` y `msghdr` inicializados a cero; `fd` prestado vive durante `sendmsg`.
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        if let Some(fd) = fd {
            let space = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as usize;
            assert!(space <= std::mem::size_of::<CmsgBuf>());
            msg.msg_control = cmsg_storage.buf.as_mut_ptr().cast();
            msg.msg_controllen = space as _;
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            if cmsg.is_null() {
                return Err(io::Error::other("CMSG_FIRSTHDR nulo"));
            }
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
            let raw = fd.as_raw_fd();
            std::ptr::copy_nonoverlapping(
                &raw as *const RawFd as *const u8,
                libc::CMSG_DATA(cmsg),
                std::mem::size_of::<RawFd>(),
            );
        }
        loop {
            let n = libc::sendmsg(stream.as_raw_fd(), &msg, libc::MSG_NOSIGNAL);
            if n < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if n as usize != payload.len() {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "envío parcial en sendmsg",
                ));
            }
            return Ok(());
        }
    }
}

pub fn recibir_peticion_antes(
    stream: &UnixStream,
    limite: Instant,
) -> io::Result<(Peticion, Option<OwnedFd>)> {
    let mut payload = [0u8; Peticion::TAM];
    let mut cmsg_storage = CmsgBuf { buf: [0u8; 64] };
    let mut recibido = 0usize;
    let mut fds: Vec<OwnedFd> = Vec::new();

    while recibido < payload.len() {
        let restante = limite.saturating_duration_since(Instant::now());
        if restante.is_zero() {
            return Err(io::Error::from(io::ErrorKind::TimedOut));
        }
        stream.set_read_timeout(Some(restante))?;
        let mut iov = libc::iovec {
            iov_base: payload[recibido..].as_mut_ptr().cast(),
            iov_len: payload.len() - recibido,
        };
        // SAFETY: buffers válidos y `MSG_CMSG_CLOEXEC` marca CLOEXEC en los fds recibidos.
        let n = unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = cmsg_storage.buf.as_mut_ptr().cast();
            msg.msg_controllen = std::mem::size_of::<CmsgBuf>() as _;
            let n = libc::recvmsg(stream.as_raw_fd(), &mut msg, libc::MSG_CMSG_CLOEXEC);
            if n > 0 {
                let mut cmsg = libc::CMSG_FIRSTHDR(&msg);
                while !cmsg.is_null() {
                    if (*cmsg).cmsg_level == libc::SOL_SOCKET
                        && (*cmsg).cmsg_type == libc::SCM_RIGHTS
                    {
                        let hdr_len = libc::CMSG_LEN(0) as usize;
                        let data_len = ((*cmsg).cmsg_len as usize).saturating_sub(hdr_len);
                        let count = data_len / std::mem::size_of::<RawFd>();
                        let data = libc::CMSG_DATA(cmsg);
                        for i in 0..count {
                            let mut raw: RawFd = -1;
                            std::ptr::copy_nonoverlapping(
                                data.add(i * std::mem::size_of::<RawFd>()),
                                (&mut raw as *mut RawFd).cast(),
                                std::mem::size_of::<RawFd>(),
                            );
                            if raw >= 0 {
                                fds.push(OwnedFd::from_raw_fd(raw));
                            }
                        }
                    }
                    cmsg = libc::CMSG_NXTHDR(&msg, cmsg);
                }
            }
            n
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if n == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "cliente cerró antes de completar la petición",
            ));
        }
        recibido += n as usize;
    }

    let peticion = Peticion::decodificar(&payload).ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "cabecera o operación inválida")
    })?;
    let primero = if fds.is_empty() {
        None
    } else {
        Some(fds.swap_remove(0))
    };
    drop(fds);
    Ok((peticion, primero))
}

pub fn enviar_respuesta(stream: &UnixStream, resp: &Respuesta) -> io::Result<()> {
    use std::io::Write;
    let mut s = stream;
    s.write_all(&resp.codificar())
}

pub fn recibir_respuesta(stream: &UnixStream) -> io::Result<Respuesta> {
    use std::io::Read;
    let mut buf = [0u8; Respuesta::TAM];
    let mut s = stream;
    s.read_exact(&mut buf)?;
    Respuesta::decodificar(&buf)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "respuesta inválida"))
}

pub fn peer_credenciales(stream: &UnixStream) -> io::Result<(u32, libc::pid_t)> {
    // SAFETY: `ucred` es POD y `getsockopt` escribe exactamente `len` bytes.
    unsafe {
        let mut cred: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let rc = libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        );
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        if len as usize != std::mem::size_of::<libc::ucred>() || cred.pid <= 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok((cred.uid, cred.pid))
    }
}

pub fn es_dispositivo_drm(fd: BorrowedFd<'_>) -> bool {
    // SAFETY: `stat` es POD y `fstat` valida el descriptor.
    unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd.as_raw_fd(), &mut st) != 0 {
            return false;
        }
        (st.st_mode & libc::S_IFMT) == libc::S_IFCHR && libc::major(st.st_rdev) == 226
    }
}

pub fn disponible() -> bool {
    disponible_en(Path::new(SOCKET_RUTA))
}

pub fn disponible_en(ruta: &Path) -> bool {
    std::fs::symlink_metadata(ruta).is_ok_and(|meta| meta.file_type().is_socket())
}

fn conectar(ruta: &Path, timeout: Duration) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(ruta)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(stream)
}

fn normalizar_cursor(cursor: Option<(f64, f64)>) -> Option<(f32, f32)> {
    cursor.and_then(|(x, y)| (x.is_finite() && y.is_finite()).then_some((x as f32, y as f32)))
}

pub fn retener(drm_fd: BorrowedFd<'_>, vt: u32, cursor: Option<(f64, f64)>) -> io::Result<()> {
    retener_en(Path::new(SOCKET_RUTA), drm_fd, vt, cursor)
}

pub fn retener_en(
    ruta: &Path,
    drm_fd: BorrowedFd<'_>,
    vt: u32,
    cursor: Option<(f64, f64)>,
) -> io::Result<()> {
    let stream = conectar(ruta, Duration::from_millis(250))?;
    let pet = Peticion {
        operacion: Operacion::Hold,
        vt,
        cursor: normalizar_cursor(cursor),
    };
    enviar_peticion(&stream, &pet, Some(drm_fd))?;
    let resp = recibir_respuesta(&stream)?;
    match resp.codigo {
        Codigo::Ok => Ok(()),
        Codigo::Denegado => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "relevo denegado",
        )),
        Codigo::Invalido | Codigo::Inactivo => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "petición de relevo rechazada",
        )),
    }
}

pub fn consultar(vt: u32) -> Option<EstadoRelevo> {
    consultar_en(Path::new(SOCKET_RUTA), vt)
}

pub fn consultar_en(ruta: &Path, vt: u32) -> Option<EstadoRelevo> {
    let stream = conectar(ruta, Duration::from_millis(100)).ok()?;
    let pet = Peticion {
        operacion: Operacion::Query,
        vt,
        cursor: None,
    };
    enviar_peticion(&stream, &pet, None).ok()?;
    let resp = recibir_respuesta(&stream).ok()?;
    (resp.codigo == Codigo::Ok).then(|| EstadoRelevo {
        cursor: resp.cursor.map(|(x, y)| (f64::from(x), f64::from(y))),
    })
}

pub fn soltar(vt: u32) -> io::Result<()> {
    soltar_en(Path::new(SOCKET_RUTA), vt)
}

pub fn soltar_en(ruta: &Path, vt: u32) -> io::Result<()> {
    let stream = conectar(ruta, Duration::from_millis(150))?;
    let pet = Peticion {
        operacion: Operacion::Release,
        vt,
        cursor: None,
    };
    enviar_peticion(&stream, &pet, None)?;
    let resp = recibir_respuesta(&stream)?;
    match resp.codigo {
        Codigo::Ok | Codigo::Inactivo => Ok(()),
        Codigo::Denegado => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "release denegado",
        )),
        Codigo::Invalido => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "release inválido",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recibe_peticion_propia_dentro_del_plazo_y_rechaza_un_plazo_vencido() {
        use std::io::Write;
        let (servidor, mut cliente) = UnixStream::pair().unwrap();
        let peticion = Peticion { operacion: Operacion::Query, vt: 1, cursor: None };
        cliente.write_all(&peticion.codificar()).unwrap();
        let (recibida, descriptor) =
            recibir_peticion_antes(&servidor, Instant::now() + Duration::from_secs(1)).unwrap();
        assert_eq!(recibida, peticion);
        assert!(descriptor.is_none());
        let err = recibir_peticion_antes(&servidor, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
    }

    #[test]
    fn codifica_y_decodifica_peticion_y_respuesta() {
        let pet = Peticion {
            operacion: Operacion::Hold,
            vt: 1,
            cursor: Some((1440.5, 900.25)),
        };
        let bytes = pet.codificar();
        assert_eq!(Peticion::decodificar(&bytes), Some(pet));

        let sin_cursor = Peticion {
            operacion: Operacion::Query,
            vt: 2,
            cursor: None,
        };
        assert_eq!(
            Peticion::decodificar(&sin_cursor.codificar()),
            Some(sin_cursor)
        );

        let resp = Respuesta {
            codigo: Codigo::Ok,
            cursor: Some((12.5, 34.75)),
        };
        assert_eq!(Respuesta::decodificar(&resp.codificar()), Some(resp));

        let mut corrupto = bytes;
        corrupto[0] = b'X';
        assert_eq!(Peticion::decodificar(&corrupto), None);

        let mut op_invalida = bytes;
        op_invalida[4] = 99;
        assert_eq!(Peticion::decodificar(&op_invalida), None);
    }
}

//! `pam_bookos_huella.so`: contraseña **o** huella, lo primero que llegue.
//!
//! Existe por greetd. greetd lleva una sola conversación PAM, y PAM recorre la
//! pila en orden: con `pam_fprintd` delante (lo que pone authselect en
//! `system-auth`) la contraseña no se podía ni escribir hasta que la huella
//! acertaba o se agotaba su tiempo. El bloqueo no lo sufre porque el
//! compositor corre como el usuario y lanza dos servicios a la vez; el greeter
//! corre como `bookos-greeter` y no puede comprobar la contraseña de nadie.
//!
//! Aquí las dos van en paralelo:
//!
//! - Un hilo verifica la huella con fprintd por D-Bus, los mismos pasos que
//!   `pam_fprintd` (`Claim`, `VerifyStart`, `VerifyStatus`, `Release`).
//! - El hilo principal pide la contraseña por la conversación, que bloquea
//!   hasta que el greeter conteste.
//!
//! Una conversación PAM no se puede interrumpir desde dentro. Cuando la huella
//! casa, el hilo lo deja escrito en [`ESTADO`] y el greeter, que lo vigila,
//! contesta vacío para soltarla. Esa respuesta vacía no concede nada: lo que
//! decide es lo que vio este módulo en fprintd.
//!
//! Si llega una contraseña, no se comprueba aquí: se deja en `PAM_AUTHTOK` y se
//! devuelve `PAM_IGNORE` para que la compruebe `pam_unix.so use_first_pass`,
//! que es quien sabe hacerlo (shadow, yescrypt, demoras tras un fallo).
//!
//! Pila prevista, en `session/greeter/bookos-greetd.pam`:
//!
//! ```text
//! auth [success=done ignore=ignore default=die] pam_bookos_huella.so
//! auth required pam_unix.so use_first_pass
//! ```
//!
//! Los permisos de administrador (`session/bookos-polkit.pam`) lo usan con
//! `avisar=conversacion`: ahí el aviso va por la propia conversación y no hay
//! fichero. Ver [`Aviso`].

use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

// Valores de `_pam_types.h` de Linux-PAM. No hay cabeceras instaladas: el
// programa de `examples/probar.rs` comprueba con `pam_strerror` que cada
// código dice lo que se espera de él.
pub const PAM_SUCCESS: c_int = 0;
pub const PAM_SYSTEM_ERR: c_int = 4;
pub const PAM_AUTH_ERR: c_int = 7;
pub const PAM_CONV_ERR: c_int = 19;
pub const PAM_IGNORE: c_int = 25;
const PAM_CONV: c_int = 5;
const PAM_AUTHTOK: c_int = 6;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_TEXT_INFO: c_int = 4;

/// Dónde se deja lo que va pasando con la huella, para el greeter. Se cambia
/// con el argumento `estado=` del módulo (lo usa la prueba, que no es root).
pub const ESTADO: &str = "/run/bookos-huella/estado";

/// Lo que se le pregunta al greeter. Lo compara para traducirlo: el módulo no
/// sabe el idioma de quien va a entrar.
pub const PREGUNTA: &str = "Contraseña o huella";

/// Lo que se dice con `avisar=conversacion`. Lo comparan los agentes que saben
/// contestar solos (`bookos-comp/src/polkit.rs`); los demás se lo enseñan a la
/// persona, y por eso dice qué hacer.
pub const TEXTO_COINCIDE: &str = "Huella reconocida. Pulsa Intro para continuar";
pub const TEXTO_NO_COINCIDE: &str = "Huella no reconocida";

/// Fallos seguidos antes de hacer esperar. Hasta la 0.2.4 apagaban la huella
/// hasta el siguiente inicio; ahora la frenan, como en el bloqueo.
const INTENTOS: u32 = 3;

/// Entre que fprintd da por acabada una lectura y se le pide soltar el lector.
/// Sin ella, el controlador egismoc aún no ha cerrado la anterior y el
/// `VerifyStart` siguiente tumba fprintd (`egismoc_identify`, aserción de
/// `task_ssm`). Medido: a los 0 ms aborta y a los 300 ms rearma bien.
const RESPIRO: Duration = Duration::from_millis(300);

const ESPERANDO: u8 = 0;
const COINCIDE: u8 = 1;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type Conversar = unsafe extern "C" fn(
    c_int,
    *mut *const PamMessage,
    *mut *mut PamResponse,
    *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<Conversar>,
    appdata_ptr: *mut c_void,
}

/// La conversación de la aplicación, para usarla también desde el hilo.
#[derive(Clone, Copy)]
struct Conversacion {
    conversar: Conversar,
    datos: *mut c_void,
}

// SAFETY: quien espera la huella se une al hilo principal antes de devolver el
// control a libpam, así que `datos` sigue vivo. Usarla mientras el hilo
// principal espera en ella solo pasa con `avisar=conversacion`, ver `Aviso`.
unsafe impl Send for Conversacion {}

/// Cómo se entera la aplicación de lo que ve el lector.
#[derive(Clone)]
enum Aviso {
    /// Un fichero que vigila. Es lo de greetd: su conversación no admite un
    /// segundo mensaje mientras espera respuesta al primero.
    Fichero(PathBuf),
    /// Un `PAM_TEXT_INFO` mientras la pregunta sigue abierta. **Solo** vale
    /// para `polkit-agent-helper-1`: su conversación no guarda estado, escribe
    /// el aviso en la salida y lee la respuesta de la entrada (leído en
    /// `polkitagenthelper-pam.c` de polkit 127). Sin fichero no hace falta que
    /// SELinux le deje escribir en /run.
    Conversacion(Conversacion),
}

// Enlazado a `libpam.so.0` por su nombre exacto (`+verbatim`): así no hace
// falta el `libpam.so` de `pam-devel`, y el módulo carga aunque quien lo use
// haya abierto libpam con `dlopen` local (lo hace el compositor). Sin esto,
// medido con `examples/probar.rs`: «undefined symbol: pam_get_user». Es lo que
// hacen los módulos de Linux-PAM, que llevan libpam en su `DT_NEEDED`.
#[link(name = "libpam.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn pam_get_user(pamh: *mut c_void, user: *mut *const c_char, prompt: *const c_char) -> c_int;
    fn pam_get_item(pamh: *const c_void, item: c_int, valor: *mut *const c_void) -> c_int;
    fn pam_set_item(pamh: *mut c_void, item: c_int, valor: *const c_void) -> c_int;
}

/// # Safety
/// La llama libpam con un `pamh` válido y `argv` de `argc` cadenas.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_authenticate(
    pamh: *mut c_void,
    _flags: c_int,
    argc: c_int,
    argv: *const *const c_char,
) -> c_int {
    // Un pánico no puede cruzar a C: tumbaría el worker de greetd.
    std::panic::catch_unwind(|| unsafe { autenticar(pamh, argc, argv) }).unwrap_or(PAM_SYSTEM_ERR)
}

/// # Safety
/// Igual que [`pam_sm_authenticate`].
///
/// `PAM_IGNORE` y no `PAM_SUCCESS`: `pam_setcred` recorre la pila `auth` con
/// las mismas reglas, y con `success=done` un éxito aquí cortaba antes de
/// `pam_unix` y de `postlogin`, que son quienes ponen las credenciales.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pam_sm_setcred(
    _pamh: *mut c_void,
    _flags: c_int,
    _argc: c_int,
    _argv: *const *const c_char,
) -> c_int {
    PAM_IGNORE
}

/// La contraseña recibida, con el nulo final. Se borra al soltarse por
/// cualquier camino, también cuando gana la huella y no se llega a usar.
struct Clave(Vec<u8>);

impl Drop for Clave {
    fn drop(&mut self) {
        unsafe { libc::explicit_bzero(self.0.as_mut_ptr().cast(), self.0.len()) };
    }
}

/// Al registro de autenticación, como los módulos de Linux-PAM. `eprintln!` no
/// vale: en un demonio el descriptor 2 puede estar cerrado y reutilizado por
/// otro fichero.
fn registrar(texto: &str) {
    if let Ok(texto) = std::ffi::CString::new(format!("pam_bookos_huella: {texto}")) {
        unsafe {
            libc::syslog(
                libc::LOG_AUTHPRIV | libc::LOG_WARNING,
                c"%s".as_ptr(),
                texto.as_ptr(),
            )
        };
    }
}

// añadido en la 0.2.0
unsafe fn autenticar(pamh: *mut c_void, argc: c_int, argv: *const *const c_char) -> c_int {
    let conversacion = match unsafe { conversacion(pamh) } {
        Ok(conversacion) => conversacion,
        Err(codigo) => return codigo,
    };
    let aviso = unsafe { argumentos(argc, argv, conversacion) };
    let mut usuario: *const c_char = std::ptr::null();
    if unsafe { pam_get_user(pamh, &mut usuario, std::ptr::null()) } != PAM_SUCCESS
        || usuario.is_null()
    {
        return PAM_AUTH_ERR;
    }
    // Sin `to_string_lossy`: un nombre con bytes no UTF-8 se convertiría en
    // otro, y fprintd verificaría la huella de una cuenta distinta.
    let Ok(usuario) = unsafe { CStr::from_ptr(usuario) }
        .to_str()
        .map(str::to_owned)
    else {
        return PAM_AUTH_ERR;
    };

    aviso.limpiar();
    let resultado = Arc::new(AtomicU8::new(ESPERANDO));
    // Sin bus o sin fprintd queda la contraseña, que es lo que pedía greetd
    // antes de que existiera esto.
    let huella = bus_del_sistema().ok().map(|conexion| {
        let (conexion_hilo, resultado_hilo, aviso_hilo, usuario_hilo) = (
            conexion.clone(),
            Arc::clone(&resultado),
            aviso.clone(),
            usuario.clone(),
        );
        // No se manda nada por él: soltarlo es lo que despierta al hilo de sus
        // esperas, para que la contraseña no tenga que aguardar a que acaben.
        let (vivo, fin) = std::sync::mpsc::channel();
        let hilo = std::thread::spawn(move || {
            vigilar(
                &conexion_hilo,
                &usuario_hilo,
                &resultado_hilo,
                &aviso_hilo,
                &fin,
            );
        });
        (conexion, hilo, vivo)
    });

    let respuesta = unsafe { conversacion.decir(PAM_PROMPT_ECHO_OFF, PREGUNTA) };

    if let Some((conexion, hilo, vivo)) = huella {
        drop(vivo);
        // Solo se cierra la conexión, sin VerifyStop ni Release desde aquí:
        // con fprintd arrancando o colgado esas llamadas bloqueaban la entrada
        // por contraseña. fprintd suelta el lector cuando desaparece quien lo
        // reservó, y el cierre acaba también el iterador de señales en el que
        // espera el hilo.
        let _ = conexion.close();
        let _ = hilo.join();
    }
    aviso.limpiar();

    if resultado.load(Ordering::Acquire) == COINCIDE {
        return PAM_SUCCESS;
    }
    match respuesta {
        Err(codigo) => codigo,
        // Vacía sin huella: o el usuario pulsó Intro sin escribir, o el greeter
        // creyó ver una coincidencia que no hubo. En los dos casos, no.
        Ok(clave) if clave.0.len() <= 1 => PAM_AUTH_ERR,
        Ok(clave) => {
            // pam_set_item guarda su propia copia; la nuestra se borra al
            // salir de aquí.
            let codigo = unsafe { pam_set_item(pamh, PAM_AUTHTOK, clave.0.as_ptr().cast()) };
            if codigo == PAM_SUCCESS {
                PAM_IGNORE
            } else {
                codigo
            }
        }
    }
}

/// El bus del sistema, sin fiarse del entorno en un programa setuid: con
/// `DBUS_SYSTEM_BUS_ADDRESS` a su gusto, cualquiera pondría un fprintd falso
/// que siempre dice «coincide». polkit ya limpia el entorno; el módulo no puede
/// contar con que lo haga quien lo cargue.
// añadido en la 0.2.4
fn bus_del_sistema() -> zbus::Result<zbus::blocking::Connection> {
    if unsafe { libc::getauxval(libc::AT_SECURE) } == 0 {
        return zbus::blocking::Connection::system();
    }
    zbus::blocking::connection::Builder::address("unix:path=/run/dbus/system_bus_socket")?.build()
}

/// `estado=RUTA` cambia [`ESTADO`] y `avisar=conversacion` prescinde de él; lo
/// demás se ignora, como hacen los módulos de Linux-PAM con lo que no conocen.
// añadido en la 0.2.0
unsafe fn argumentos(argc: c_int, argv: *const *const c_char, conversacion: Conversacion) -> Aviso {
    let mut aviso = Aviso::Fichero(PathBuf::from(ESTADO));
    for i in 0..argc.max(0) as usize {
        let arg = unsafe { *argv.add(i) };
        if arg.is_null() {
            continue;
        }
        let Ok(arg) = unsafe { CStr::from_ptr(arg) }.to_str() else {
            continue;
        };
        if let Some(ruta) = arg.strip_prefix("estado=") {
            aviso = Aviso::Fichero(PathBuf::from(ruta));
        } else if arg == "avisar=conversacion" {
            aviso = Aviso::Conversacion(conversacion);
        }
    }
    aviso
}

impl Aviso {
    fn limpiar(&self) {
        if let Aviso::Fichero(estado) = self {
            let _ = std::fs::remove_file(estado);
        }
    }

    fn coincide(&self) -> std::io::Result<()> {
        match self {
            Aviso::Fichero(estado) => avisar(estado, "coincide"),
            Aviso::Conversacion(c) => c.informar(TEXTO_COINCIDE),
        }
    }

    fn no_coincide(&self, fallos: u32) -> std::io::Result<()> {
        match self {
            Aviso::Fichero(estado) => avisar(estado, &format!("no-coincide {fallos}")),
            Aviso::Conversacion(c) => c.informar(TEXTO_NO_COINCIDE),
        }
    }
}

// añadido en la 0.2.4
unsafe fn conversacion(pamh: *mut c_void) -> Result<Conversacion, c_int> {
    let mut conv: *const c_void = std::ptr::null();
    if unsafe { pam_get_item(pamh, PAM_CONV, &mut conv) } != PAM_SUCCESS || conv.is_null() {
        return Err(PAM_CONV_ERR);
    }
    let conv = unsafe { &*conv.cast::<PamConv>() };
    match conv.conv {
        Some(conversar) => Ok(Conversacion {
            conversar,
            datos: conv.appdata_ptr,
        }),
        None => Err(PAM_CONV_ERR),
    }
}

impl Conversacion {
    /// Manda un mensaje y espera la respuesta. Devuelve sus bytes **con** el
    /// nulo final, listos para `pam_set_item`.
    // modificado en la 0.2.4
    unsafe fn decir(self, estilo: c_int, texto: &str) -> Result<Clave, c_int> {
        let texto = std::ffi::CString::new(texto).expect("los textos no llevan nulos");
        let mensaje = PamMessage {
            msg_style: estilo,
            msg: texto.as_ptr(),
        };
        let mut lista: *const PamMessage = &mensaje;
        let mut respuestas: *mut PamResponse = std::ptr::null_mut();
        let codigo = unsafe { (self.conversar)(1, &mut lista, &mut respuestas, self.datos) };
        if codigo != PAM_SUCCESS || respuestas.is_null() {
            return Err(PAM_CONV_ERR);
        }
        let resp = unsafe { (*respuestas).resp };
        let clave = Clave(if resp.is_null() {
            vec![0]
        } else {
            let bytes = unsafe { CStr::from_ptr(resp) }.to_bytes_with_nul().to_vec();
            unsafe {
                libc::explicit_bzero(resp.cast(), bytes.len());
                libc::free(resp.cast());
            }
            bytes
        });
        // La respuesta la reservó la aplicación con malloc y es nuestra.
        unsafe { libc::free(respuestas.cast()) };
        Ok(clave)
    }

    fn informar(self, texto: &str) -> std::io::Result<()> {
        unsafe { self.decir(PAM_TEXT_INFO, texto) }
            .map(drop)
            .map_err(|codigo| std::io::Error::other(format!("la conversación devolvió {codigo}")))
    }
}

/// El dispositivo de huellas por defecto.
// añadido en la 0.2.0
fn dispositivo(
    conexion: &zbus::blocking::Connection,
) -> zbus::Result<zbus::blocking::Proxy<'static>> {
    let gestor = zbus::blocking::Proxy::new(
        conexion,
        "net.reactivated.Fprint",
        "/net/reactivated/Fprint/Manager",
        "net.reactivated.Fprint.Manager",
    )?;
    let ruta: zbus::zvariant::OwnedObjectPath = gestor.call("GetDefaultDevice", &())?;
    zbus::blocking::Proxy::new(
        conexion,
        "net.reactivated.Fprint",
        ruta,
        "net.reactivated.Fprint.Device",
    )
}

/// En qué acaba una lectura.
// añadido en la 0.2.4
enum Lectura {
    Coincide,
    NoCoincide,
    /// Nadie puso el dedo, o el lector dio un error. No es un fallo de nadie.
    SinDedo,
}

/// Lee huellas hasta que una case o se cierre la conversación (se suelta el
/// otro extremo de `fin`). De cada cambio se avisa a la aplicación.
///
/// El lector de este portátil se rinde a los 20 s sin dedo con
/// `verify-unknown-error`. Antes eso acababa el hilo, y quien tardaba más en
/// llegar a la pantalla de acceso ya no podía entrar con la huella.
// modificado en la 0.2.4 -- rearma el lector en vez de rendirse
fn vigilar(
    conexion: &zbus::blocking::Connection,
    usuario: &str,
    resultado: &AtomicU8,
    aviso: &Aviso,
    fin: &Receiver<()>,
) {
    let mut fallos: u32 = 0;
    let mut errores: u32 = 0;
    loop {
        let inicio = Instant::now();
        let lectura = leer(conexion, usuario, fin);
        // La contraseña llegó antes: lo que haya devuelto es del cierre.
        if terminado(fin, Duration::ZERO) {
            return;
        }
        let espera = match lectura {
            Ok(Lectura::Coincide) => {
                // Primero la marca y luego el aviso: el greeter contesta en
                // cuanto lo ve, y la conversación tiene que encontrarla puesta.
                resultado.store(COINCIDE, Ordering::Release);
                // Si no se puede avisar, el greeter no se entera y sigue
                // pidiendo la contraseña; cualquier cosa que conteste entrará,
                // porque la marca ya está puesta. Queda en el registro.
                if let Err(error) = aviso.coincide() {
                    registrar(&format!("no se pudo avisar de la huella: {error}"));
                }
                return;
            }
            Ok(Lectura::NoCoincide) => {
                fallos += 1;
                errores = 0;
                if let Err(error) = aviso.no_coincide(fallos) {
                    registrar(&format!("no se pudo avisar del fallo: {error}"));
                }
                match (fallos % INTENTOS, fallos / INTENTOS) {
                    (0, 1) => 3,
                    (0, 2) => 6,
                    (0, 3) => 15,
                    (0, _) => 30,
                    _ => 0,
                }
            }
            // Sin huellas registradas o sin lector no hay nada que reintentar.
            Err(zbus::Error::MethodError(nombre, _, _))
                if nombre.ends_with(".NoEnrolledPrints") || nombre.ends_with(".NoSuchDevice") =>
            {
                return;
            }
            // Aguantó un buen rato: solo se cansó de esperar el dedo.
            Ok(Lectura::SinDedo) if inicio.elapsed() > Duration::from_secs(5) => {
                errores = 0;
                0
            }
            // Falla al momento: cada vez más despacio, para no machacar al
            // lector ni llenar el registro.
            fallida => {
                errores += 1;
                if errores == 1 {
                    let motivo = match fallida {
                        Err(error) => error.to_string(),
                        Ok(_) => "la lectura acabó sin que hubiera un dedo".into(),
                    };
                    registrar(&format!("huella no disponible, se reintenta: {motivo}"));
                }
                u64::from(errores * 2).min(30)
            }
        };
        if terminado(fin, Duration::from_secs(espera)) {
            return;
        }
    }
}

/// Espera ese tiempo, o menos si se cierra la conversación. Dice si se cerró.
// añadido en la 0.2.4
fn terminado(fin: &Receiver<()>, espera: Duration) -> bool {
    !matches!(fin.recv_timeout(espera), Err(RecvTimeoutError::Timeout))
}

/// Una lectura completa: reserva el lector, espera el resultado y lo suelta.
// añadido en la 0.2.4
fn leer(
    conexion: &zbus::blocking::Connection,
    usuario: &str,
    fin: &Receiver<()>,
) -> zbus::Result<Lectura> {
    let lector = dispositivo(conexion)?;
    lector.call::<_, _, ()>("Claim", &(usuario,))?;
    let lectura = esperar_dedo(conexion, &lector);
    // El acierto no espera: ya no se va a rearmar.
    if !matches!(lectura, Ok(Lectura::Coincide)) {
        terminado(fin, RESPIRO);
    }
    soltar_lector(&lector);
    lectura
}

// añadido en la 0.2.4
fn esperar_dedo(
    conexion: &zbus::blocking::Connection,
    lector: &zbus::blocking::Proxy<'_>,
) -> zbus::Result<Lectura> {
    // Cualquiera puede mandar una señal «coincide» por el bus del sistema:
    // solo vale la de quien tiene el nombre de fprintd. El remitente lo pone
    // el propio bus, no quien la manda.
    let fprintd = zbus::blocking::fdo::DBusProxy::new(conexion)?
        .get_name_owner(lector.destination().clone())?;
    // Un solo iterador para el resultado y para el dedo: con uno para cada
    // cosa se perdería el orden entre ellos. Y antes de `VerifyStart`: con el
    // chip de este portátil el «coincide» llega a los 53 ms del toque y podría
    // adelantarse a la suscripción.
    let regla = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(lector.destination().clone())?
        .path(lector.path().clone())?
        .build();
    let senales = zbus::blocking::MessageIterator::for_match_rule(regla, conexion, None)?;
    // Un usuario sin huellas registradas falla aquí (`NoEnrolledPrints`).
    lector.call::<_, _, ()>("VerifyStart", &("any",))?;
    let mut hubo_dedo = false;
    for senal in senales {
        let senal = senal?;
        let cabecera = senal.header();
        if cabecera.sender().map(|s| s.as_str()) != Some(fprintd.as_str()) {
            continue;
        }
        match cabecera.member().map(|m| m.as_str()) {
            Some("PropertiesChanged") => {
                let cuerpo = senal.body();
                let (_, cambios, _): (
                    String,
                    std::collections::HashMap<String, zbus::zvariant::Value<'_>>,
                    Vec<String>,
                ) = cuerpo.deserialize()?;
                hubo_dedo |= matches!(
                    cambios.get("finger-present"),
                    Some(zbus::zvariant::Value::Bool(true))
                );
            }
            Some("VerifyStatus") => {
                let (que, terminado): (String, bool) = senal.body().deserialize()?;
                match que.as_str() {
                    "verify-match" => return Ok(Lectura::Coincide),
                    // fprintd también dice «no coincide» cuando se cancela la
                    // lectura o el chip no encuentra sus plantillas
                    // (`verify_result_to_name`), sin que nadie lo toque.
                    "verify-no-match" if hubo_dedo => return Ok(Lectura::NoCoincide),
                    "verify-no-match" => return Ok(Lectura::SinDedo),
                    // Dedo mal puesto o deslizado corto: fprintd sigue leyendo.
                    _ if !terminado => {}
                    _ => return Ok(Lectura::SinDedo),
                }
            }
            _ => {}
        }
    }
    Ok(Lectura::SinDedo)
}

/// Errores ignorados: si ya estaba parado o soltado, fprintd lo dice y da igual.
// añadido en la 0.2.0
fn soltar_lector(lector: &zbus::blocking::Proxy<'_>) {
    let _ = lector.call::<_, _, ()>("VerifyStop", &());
    let _ = lector.call::<_, _, ()>("Release", &());
}

/// Escribe y renombra: el greeter lee el fichero cada 100 ms y nunca debe ver
/// uno a medio escribir.
///
/// Corre como root en /run, así que la carpeta tiene que ser de quien ejecuta
/// el módulo, no un enlace, y sin escritura para nadie más: si otro pudiera
/// escribir en ella, podría poner un enlace en lugar del temporal o un
/// «coincide» falso. Ese «coincide» no abriría la sesión (la marca la pone este
/// módulo), pero cortaría la contraseña a medio escribir.
// añadido en la 0.2.0
fn avisar(estado: &Path, texto: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};

    let carpeta = estado
        .parent()
        .ok_or_else(|| std::io::Error::other("ruta de estado sin carpeta"))?;
    match std::fs::DirBuilder::new().mode(0o755).create(carpeta) {
        Err(error) if error.kind() != std::io::ErrorKind::AlreadyExists => return Err(error),
        _ => {}
    }
    let datos = std::fs::symlink_metadata(carpeta)?;
    if !datos.is_dir() || datos.uid() != unsafe { libc::geteuid() } || datos.mode() & 0o022 != 0 {
        return Err(std::io::Error::other(format!(
            "{} no es una carpeta propia y cerrada",
            carpeta.display()
        )));
    }
    let temporal = estado.with_extension("tmp");
    let _ = std::fs::remove_file(&temporal);
    let mut fichero = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temporal)?;
    fichero.write_all(texto.as_bytes())?;
    std::fs::rename(&temporal, estado)
}

use super::*;
use crate::protocolo::{escribir, leer};

use iced::Color;
use iced::futures::{StreamExt, executor::block_on};
use iced_runtime::Action;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::thread::JoinHandle;

struct Servidor {
    directorio: PathBuf,
    hilo: Option<JoinHandle<anyhow::Result<()>>>,
}

impl Servidor {
    // 0.1.1
    fn nuevo(
        atender: impl FnOnce(UnixStream) -> anyhow::Result<()> + Send + 'static,
    ) -> anyhow::Result<(Acceso, Self)> {
        Self::con_personas(Vec::new(), atender)
    }

    // 0.1.1
    fn con_personas(
        personas: Vec<Persona>,
        atender: impl FnOnce(UnixStream) -> anyhow::Result<()> + Send + 'static,
    ) -> anyhow::Result<(Acceso, Self)> {
        let identificador = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let directorio = std::env::temp_dir().join(format!(
            "bookos-greeter-{}-{identificador}",
            std::process::id()
        ));
        std::fs::create_dir(&directorio)?;
        let ruta = directorio.join("greetd.sock");
        let escucha = UnixListener::bind(&ruta)?;
        let hilo = std::thread::spawn(move || {
            let (socket, _) = escucha.accept()?;
            socket.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
            atender(socket)
        });
        let (mut acceso, _) =
            Acceso::nuevo(Some(ruta), "/usr/local/bin/bookos-session".into(), Vec::new());
        // Con cuentas, `nuevo` abre ya la conversación de la primera; aquí las
        // pone la prueba para que cada una diga con cuál empieza.
        acceso.manual = personas.is_empty();
        acceso.personas = personas;
        acceso.abiertas.clear();
        Ok((
            acceso,
            Self {
                directorio,
                hilo: Some(hilo),
            },
        ))
    }

    // 0.1.1
    fn terminar(mut self) -> anyhow::Result<()> {
        self.hilo
            .take()
            .expect("servidor pendiente de verificar")
            .join()
            .expect("servidor simulado sin pánicos")
    }
}

impl Drop for Servidor {
    // 0.1.1
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.directorio);
    }
}

// 0.1.1
fn recibir(tarea: Task<Mensaje>) -> Mensaje {
    let mut acciones =
        iced_runtime::task::into_stream(tarea).expect("la petición produce una respuesta");
    block_on(async {
        while let Some(accion) = acciones.next().await {
            // Elegir de la lista pide también el fondo; aquí interesa greetd.
            if let Action::Output(mensaje @ Mensaje::Recibido(..)) = accion {
                return mensaje;
            }
        }
        panic!("la petición no termina sin respuesta")
    })
}

// 0.1.1
fn pregunta(socket: &mut UnixStream, tipo: AuthMessageType, texto: &str) -> anyhow::Result<()> {
    escribir(
        socket,
        &Response::AuthMessage {
            auth_message_type: tipo,
            auth_message: texto.into(),
        },
    )?;
    Ok(())
}

// 0.1.1
fn comprobar_respuesta(socket: &mut UnixStream, esperada: Option<&str>) -> anyhow::Result<()> {
    match leer::<Request>(socket)? {
        Request::PostAuthMessageResponse { response } => assert_eq!(response.as_deref(), esperada),
        _ => panic!("PAM recibe una respuesta a su pregunta"),
    }
    Ok(())
}

// 0.1.1
fn comenzar(socket: &mut UnixStream) -> anyhow::Result<Request> {
    assert!(matches!(leer::<Request>(socket)?, Request::CancelSession));
    escribir(socket, &Response::Success)?;
    leer(socket)
}

/// Pide el foco para el campo, deja que `antes` cambie la pantalla y pulsa Intro.
fn intro_tras(acceso: &mut Acceso, antes: impl FnOnce(&mut Acceso)) -> Vec<Mensaje> {
    use iced::keyboard::{
        Event, Key, Location, Modifiers,
        key::{Code, Named, Physical},
    };
    use iced_runtime::core::widget::{Id, operation::focusable};
    use iced_runtime::user_interface::{Cache, UserInterface};

    let mut renderer = iced_tiny_skia::Renderer::new(iced::Font::DEFAULT, iced::Pixels(16.0));
    let mut vista = UserInterface::build(
        acceso.vista(),
        acceso.pantalla,
        Cache::default(),
        &mut renderer,
    );
    vista.operate(&renderer, &mut focusable::focus(Id::new("respuesta")));
    let cache = vista.into_cache();
    antes(acceso);
    let mut vista = UserInterface::build(acceso.vista(), acceso.pantalla, cache, &mut renderer);
    let mut mensajes = Vec::new();
    let _ = vista.update(
        &[iced::Event::Keyboard(Event::KeyPressed {
            key: Key::Named(Named::Enter),
            modified_key: Key::Named(Named::Enter),
            physical_key: Physical::Code(Code::Enter),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
            text: None,
            repeat: false,
        })],
        iced::mouse::Cursor::Unavailable,
        &mut renderer,
        &mut iced_runtime::core::clipboard::Null,
        &mut mensajes,
    );
    mensajes
}

fn intro_en_el_campo(acceso: &mut Acceso) -> Mensaje {
    let mut mensajes = intro_tras(acceso, |_| {});
    assert!(matches!(mensajes.as_slice(), [Mensaje::Continuar]));
    mensajes.remove(0)
}

/// Al encender, la foto tarda más que PAM: si al llegar cambiaba el sitio del
/// campo, este perdía el foco y no se podía escribir sin hacer clic.
// añadido en la 0.2.4
#[test]
fn el_campo_conserva_el_foco_al_llegar_el_fondo() -> anyhow::Result<()> {
    let ruta = std::env::temp_dir().join(format!("bookos-foco-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(64, 40, image::Rgba([90, 120, 160, 255])).save(&ruta)?;
    let personas = de_pega(&[("ana", "Ana"), ("luis", "Luis")]);
    let (mut acceso, _) = Acceso::nuevo(None, "/usr/bin/true".into(), personas);
    acceso.fondo = None;
    let fondo = usuarios::cargar_fondo(
        &ruta,
        (64, 40),
        1.0,
        false,
        bookos_shell::EncajeFondo::Rellenar,
        usuarios::Acabado {
            claro: false,
            velo: true,
            cristal: Some(0.34),
            px: 1.0,
        },
    );
    let _ = std::fs::remove_file(&ruta);
    assert!(fondo.is_some(), "fondo de prueba");
    let mensajes = intro_tras(&mut acceso, |acceso| acceso.fondo = fondo);
    assert!(matches!(mensajes.as_slice(), [Mensaje::Continuar]));
    Ok(())
}

#[test]
// 0.1.1
fn autentica_con_varias_preguntas_y_sale_solo_tras_arrancar() -> anyhow::Result<()> {
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "eve")
        );
        pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
        comprobar_respuesta(&mut socket, Some("secreto"))?;
        pregunta(&mut socket, AuthMessageType::Visible, "Código de acceso:")?;
        comprobar_respuesta(&mut socket, Some("123456"))?;
        pregunta(&mut socket, AuthMessageType::Info, "Bienvenida")?;
        comprobar_respuesta(&mut socket, None)?;
        escribir(&mut socket, &Response::Success)?;
        assert!(
            matches!(leer::<Request>(&mut socket)?, Request::StartSession { cmd, .. } if cmd == ["/usr/local/bin/bookos-session"])
        );
        escribir(&mut socket, &Response::Success)?;
        Ok(())
    })?;
    let _ = acceso.actualizar(Mensaje::Usuario(" eve ".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    // Enter repetido mientras PAM responde no puede duplicar la petición.
    assert!(iced_runtime::task::into_stream(acceso.actualizar(Mensaje::Continuar)).is_none());
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(
        acceso.estado,
        Estado::Pregunta {
            tipo: TipoEntrada::Secreta,
            ..
        }
    ));
    let _ = acceso.actualizar(Mensaje::Respuesta("secreto".into()));
    let intro = intro_en_el_campo(&mut acceso);
    let tarea = acceso.actualizar(intro);
    assert!(acceso.respuesta.is_empty());
    assert!(
        acceso.carga_sesion.is_some(),
        "Intro aparta la interfaz antes de esperar a PAM"
    );
    let mensaje = recibir(tarea);
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(
        acceso.estado,
        Estado::Pregunta {
            tipo: TipoEntrada::Visible,
            ..
        }
    ));
    assert!(acceso.carga_sesion.is_none(), "la segunda pregunta devuelve el formulario");
    let _ = acceso.actualizar(Mensaje::Respuesta("123456".into()));
    let tarea = acceso.actualizar(Mensaje::Continuar);
    let _ = acceso.actualizar(Mensaje::FotogramaCarga(Instant::now()));
    let mensaje = recibir(tarea);
    // El aviso se contesta solo: pam_fprintd no lee el lector hasta entonces.
    let tarea = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Aviso(_)));
    let mensaje = recibir(tarea);
    let _ = acceso.actualizar(mensaje);
    let _ = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let tarea = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    assert!(matches!(acceso.estado, Estado::Ocupado(Operacion::Iniciar)));
    let mensaje = recibir(tarea);
    let tarea = acceso.actualizar(mensaje);
    let mut acciones =
        iced_runtime::task::into_stream(tarea).expect("el login confirmado cierra el greeter");
    assert!(matches!(block_on(acciones.next()), Some(Action::Exit)));
    servidor.terminar()
}

#[test]
// 0.1.1
fn cancela_pam_antes_de_permitir_cambiar_de_usuario() -> anyhow::Result<()> {
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        assert!(matches!(
            comenzar(&mut socket)?,
            Request::CreateSession { .. }
        ));
        pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
        assert!(matches!(
            leer::<Request>(&mut socket)?,
            Request::CancelSession
        ));
        escribir(&mut socket, &Response::Success)?;
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "otra")
        );
        escribir(
            &mut socket,
            &Response::Error {
                error_type: ErrorType::AuthError,
                description: "Rechazada".into(),
            },
        )?;
        Ok(())
    })?;
    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    let _ = acceso.actualizar(mensaje);
    let _ = acceso.actualizar(Mensaje::Respuesta("secreto".into()));
    let tarea = acceso.actualizar(Mensaje::Cancelar);
    assert!(acceso.respuesta.is_empty());
    assert!(matches!(
        acceso.estado,
        Estado::Ocupado(Operacion::Cancelar)
    ));
    let mensaje = recibir(tarea);
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Usuario));
    let _ = acceso.actualizar(Mensaje::Usuario("otra".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Usuario));
    assert!(acceso.error.is_some());
    servidor.terminar()
}

#[test]
// 0.1.1
// modified 0.2.4 -- comprueba que el fallo no corta el fundido
fn un_fallo_al_arrancar_mantiene_el_greeter_abierto() -> anyhow::Result<()> {
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        assert!(matches!(
            comenzar(&mut socket)?,
            Request::CreateSession { .. }
        ));
        escribir(&mut socket, &Response::Success)?;
        assert!(matches!(
            leer::<Request>(&mut socket)?,
            Request::StartSession { .. }
        ));
        escribir(
            &mut socket,
            &Response::Error {
                error_type: ErrorType::Error,
                description: "No se pudo arrancar".into(),
            },
        )?;
        Ok(())
    })?;
    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    let confirmacion = acceso.actualizar(mensaje);
    assert!(
        iced_runtime::task::into_stream(confirmacion).is_none(),
        "aunque PAM confirme enseguida, el compositor espera al primer dibujo"
    );
    let inicio = acceso
        .carga_sesion
        .as_ref()
        .expect("la carga queda preparada")
        .desde;
    assert!(
        iced_runtime::task::into_stream(
            acceso.actualizar(Mensaje::FotogramaCarga(inicio - Duration::from_millis(1)))
        )
        .is_none()
    );
    assert!(
        iced_runtime::task::into_stream(acceso.actualizar(Mensaje::FotogramaCarga(Instant::now())))
            .is_none(),
        "el VT no se cede hasta que el fondo llega a negro"
    );
    let _ = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let arranque = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let mensaje = recibir(arranque);
    let tarea = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Usuario));
    assert!(acceso.carga_sesion.is_none(), "el fallo revela el formulario y su mensaje");
    if !bookos_shell::tema::efectos_reducidos() {
        assert!(
            acceso.vuelta_desde.is_some(),
            "el formulario vuelve animado"
        );
        assert!(
            acceso.entradas()[1] < 0.5,
            "el bloque de acceso empieza a entrar"
        );
        assert!(
            acceso.atenuado_de_vuelta() > 0.0,
            "el fondo se va aclarando"
        );
    }
    assert!(
        acceso
            .error
            .as_deref()
            .is_some_and(|texto| texto.contains("No se pudo arrancar"))
    );
    let mut acciones =
        iced_runtime::task::into_stream(tarea).expect("se devuelve el foco al usuario");
    assert!(matches!(block_on(acciones.next()), Some(Action::Widget(_))));
    servidor.terminar()
}

#[test]
// 0.1.1
fn la_vista_previa_no_autentica_y_los_diagnosticos_ocultan_respuestas() {
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), Vec::new());
    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    assert!(iced_runtime::task::into_stream(acceso.actualizar(Mensaje::Continuar)).is_none());
    assert!(matches!(acceso.estado, Estado::Usuario));
    assert!(
        acceso
            .error
            .as_deref()
            .is_some_and(|texto| texto.starts_with(acceso.idioma.t("Vista previa", "Preview mode")))
    );
    assert!(!format!("{:?}", Mensaje::Respuesta("secreto".into())).contains("secreto"));
}

// 0.1.1
fn de_pega(cuentas: &[(&str, &str)]) -> Vec<Persona> {
    cuentas
        .iter()
        .map(|(cuenta, nombre)| Persona::nueva(cuenta, nombre, None, Path::new("/no-existe")))
        .collect()
}

#[test]
// 0.1.1
// modificado en la 0.2.4 -- la cuenta se elige pasando a ella, sin lista aparte
fn pasar_a_otra_cuenta_abre_su_conversacion_pam() -> anyhow::Result<()> {
    let personas = de_pega(&[("daniel", "Daniel"), ("laura", "Laura")]);
    let (mut acceso, servidor) = Servidor::con_personas(personas, |mut socket| {
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "laura")
        );
        pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
        Ok(())
    })?;
    let mensaje = recibir(acceso.actualizar(Mensaje::Flecha(1)));
    let _ = acceso.actualizar(mensaje);
    assert_eq!(acceso.usuario, "laura");
    assert_eq!(acceso.fila.destino(), 1.0);
    assert!(matches!(acceso.estado, Estado::Pregunta { .. }));

    // Con algo escrito, las flechas son del texto.
    let _ = acceso.actualizar(Mensaje::Respuesta("a".into()));
    let _ = acceso.actualizar(Mensaje::Flecha(-1));
    assert_eq!(acceso.usuario, "laura");
    // Esc borra lo escrito y se queda en la misma cuenta.
    let _ = acceso.actualizar(Mensaje::Cancelar);
    assert!(acceso.respuesta.is_empty());
    assert_eq!(acceso.usuario, "laura");
    assert!(matches!(acceso.estado, Estado::Pregunta { .. }));
    servidor.terminar()
}

#[test]
// añadido en la 0.2.4
fn cambiar_de_cuenta_con_pam_en_vuelo_solo_abre_la_ultima() -> anyhow::Result<()> {
    let personas = de_pega(&[
        ("daniel", "Daniel"),
        ("laura", "Laura"),
        ("alvaro", "Álvaro"),
    ]);
    let (mut acceso, servidor) = Servidor::con_personas(personas, |mut socket| {
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "daniel")
        );
        // Aunque diga que sí, esa sesión ya no es la que se quiere.
        escribir(&mut socket, &Response::Success)?;
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "alvaro")
        );
        pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
        Ok(())
    })?;
    let primera = acceso.actualizar(Mensaje::Elegir(0));
    let _ = acceso.actualizar(Mensaje::Elegir(1));
    let _ = acceso.actualizar(Mensaje::Elegir(2));
    // Se puede escribir ya, y no se pierde al llegar la pregunta.
    let _ = acceso.actualizar(Mensaje::Respuesta("cla".into()));
    let caducada = recibir(primera);
    let buena = acceso.actualizar(caducada);
    assert!(
        acceso.carga_sesion.is_none(),
        "el sí de la cuenta anterior no puede iniciar sesión"
    );
    let mensaje = recibir(buena);
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Pregunta { .. }));
    assert_eq!(acceso.usuario, "alvaro");
    assert_eq!(acceso.respuesta, "cla");
    servidor.terminar()
}

#[test]
// añadido en la 0.2.4
fn una_cuenta_con_la_sesion_abierta_no_abre_otra() -> anyhow::Result<()> {
    let personas = de_pega(&[("daniel", "Daniel"), ("laura", "Laura")]);
    let (mut acceso, servidor) = Servidor::con_personas(personas, |mut socket| {
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "laura")
        );
        pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
        Ok(())
    })?;
    acceso.abiertas = vec!["laura".into()];
    let _ = acceso.actualizar(Mensaje::Elegir(1));
    assert!(acceso.sesion_abierta());
    assert!(matches!(acceso.estado, Estado::Usuario));
    assert!(!acceso.en_vuelo, "PAM no se abre para una sesión que ya existe");
    // Se cerró justo antes de pulsar: se entra como siempre.
    let mensaje =
        recibir(acceso.actualizar(Mensaje::SesionRecuperada("laura".into(), false)));
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(acceso.estado, Estado::Pregunta { .. }));
    servidor.terminar()
}

#[test]
// 0.1.1
fn una_contrasena_mala_vuelve_a_preguntar_sin_salir_del_usuario() -> anyhow::Result<()> {
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        for _ in 0..2 {
            assert!(
                matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "eve")
            );
            pregunta(&mut socket, AuthMessageType::Secret, "Contraseña:")?;
            comprobar_respuesta(&mut socket, Some("mala"))?;
            escribir(
                &mut socket,
                &Response::Error {
                    error_type: ErrorType::AuthError,
                    description: "Rechazada".into(),
                },
            )?;
        }
        // La segunda vez se rechaza la cuenta sin preguntar: ahí ya no se insiste.
        assert!(matches!(
            comenzar(&mut socket)?,
            Request::CreateSession { .. }
        ));
        escribir(
            &mut socket,
            &Response::Error {
                error_type: ErrorType::AuthError,
                description: "Bloqueada".into(),
            },
        )?;
        Ok(())
    })?;
    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    let _ = acceso.actualizar(mensaje);
    for _ in 0..2 {
        let _ = acceso.actualizar(Mensaje::Respuesta("mala".into()));
        let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
        let reintento = acceso.actualizar(mensaje);
        assert!(acceso.error.is_some());
        assert!(matches!(
            acceso.estado,
            Estado::Ocupado(Operacion::Autenticar)
        ));
        let mensaje = recibir(reintento);
        let _ = acceso.actualizar(mensaje);
    }
    assert!(matches!(acceso.estado, Estado::Usuario));
    assert!(acceso.error.is_some());
    servidor.terminar()
}

#[test]
// añadido en la 0.2.0
fn la_huella_suelta_la_pregunta_de_pam_bookos_huella() -> anyhow::Result<()> {
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        assert!(matches!(
            comenzar(&mut socket)?,
            Request::CreateSession { .. }
        ));
        pregunta(&mut socket, AuthMessageType::Secret, PREGUNTA_HUELLA)?;
        // Con la huella casada la respuesta es vacía: solo suelta la
        // conversación, el módulo ya sabe que casó.
        comprobar_respuesta(&mut socket, Some(""))?;
        escribir(&mut socket, &Response::Success)?;
        assert!(matches!(
            leer::<Request>(&mut socket)?,
            Request::StartSession { .. }
        ));
        escribir(&mut socket, &Response::Success)?;
        Ok(())
    })?;
    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    let mensaje = recibir(acceso.actualizar(Mensaje::Continuar));
    let _ = acceso.actualizar(mensaje);
    assert!(matches!(&acceso.estado, Estado::Pregunta { texto, .. } if texto == PREGUNTA_HUELLA));
    // Un fallo del lector avisa sin contestar: la contraseña sigue valiendo.
    let _ = acceso.actualizar(Mensaje::Huella("no-coincide 1".into()));
    assert!(acceso.error.is_some());
    assert!(matches!(acceso.estado, Estado::Pregunta { .. }));
    assert!(acceso.carga_sesion.is_none(), "una huella rechazada conserva la contraseña");
    let tarea = acceso.actualizar(Mensaje::Huella("coincide".into()));
    assert!(
        acceso.carga_sesion.is_some(),
        "una huella válida también aparta la interfaz"
    );
    let _ = acceso.actualizar(Mensaje::FotogramaCarga(Instant::now()));
    let mensaje = recibir(tarea);
    let _ = acceso.actualizar(mensaje);
    let _ = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let inicio = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let _ = acceso.actualizar(recibir(inicio));
    servidor.terminar()
}

#[test]
// 0.1.1
fn solo_se_listan_las_cuentas_de_persona() {
    let passwd = "root:x:0:0:Super User:/root:/bin/bash\n\
        sddm:x:977:977:SDDM:/var/lib/sddm:/usr/sbin/nologin\n\
        eve:x:1000:1000:Evelyn,,,:/home/eve:/bin/bash\n\
        invitada:x:1001:1001::/home/invitada:/usr/bin/zsh\n\
        copia:x:1002:1002:Copias:/srv/copia:/sbin/nologin\n\
        nobody:x:65534:65534:Kernel Overflow User:/:/usr/sbin/nologin\n";
    assert_eq!(
        usuarios::listables(passwd),
        [
            ("eve".to_string(), 1000, "Evelyn".to_string()),
            ("invitada".to_string(), 1001, "invitada".to_string()),
        ]
    );
}

#[test]
// 0.1.1
fn lo_publicado_por_otro_usuario_no_se_acepta() -> anyhow::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let carpeta = std::env::temp_dir().join(format!("bookos-greeter-pub-{}", std::process::id()));
    std::fs::create_dir_all(&carpeta)?;
    let archivo = carpeta.join("panel.conf");
    std::fs::write(&archivo, "tema = claro\n")?;
    let yo = std::fs::metadata(&archivo)?.uid();
    let enlace = carpeta.join("enlace");
    std::os::unix::fs::symlink(&archivo, &enlace)?;
    assert!(usuarios::publicado_valido(&archivo, yo, 1024).is_some());
    assert!(usuarios::publicado_valido(&archivo, yo + 1, 1024).is_none());
    assert!(usuarios::publicado_valido(&archivo, yo, 4).is_none());
    assert!(usuarios::publicado_valido(&enlace, yo, 1024).is_none());
    std::fs::remove_dir_all(&carpeta)?;
    Ok(())
}

#[test]
// 0.1.1
fn la_apariencia_publicada_viste_a_su_usuario() -> anyhow::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let raiz = std::env::temp_dir().join(format!("bookos-greeter-ap-{}", std::process::id()));
    let carpeta = raiz.join("laura");
    std::fs::create_dir_all(&carpeta)?;
    std::fs::write(
        carpeta.join("panel.conf"),
        concat!(
            "tema = claro\nacento = rojo\nbloqueo_reloj_fuente = mono\n",
            "superficies = cristal\ncristal_transparencia = 83\nalto_contraste = si\n",
        ),
    )?;
    std::fs::write(carpeta.join("fondo-claro"), b"no es una imagen")?;
    let yo = std::fs::metadata(&carpeta)?.uid();
    let propia = Persona::nueva("laura", "Laura", Some(yo), &raiz);
    assert_eq!(propia.apariencia.tema, bookos_shell::tema::Tema::Claro);
    assert_eq!(propia.apariencia.acento, bookos_shell::tema::Acento::Rojo);
    assert_eq!(propia.apariencia.superficies, Superficies::Cristal);
    assert_eq!(propia.apariencia.cristal_transparencia, 83);
    assert!(propia.apariencia.alto_contraste);
    assert_eq!(
        propia.apariencia.bloqueo.reloj_fuente,
        bookos_shell::FuenteReloj::Mono
    );
    assert_eq!(propia.apariencia.fondo, Some(carpeta.join("fondo-claro")));
    // La misma carpeta a nombre de otro uid es la de alguien que se hace pasar
    // por Laura: se ignora entera.
    let ajena = Persona::nueva("laura", "Laura", Some(yo + 1), &raiz);
    assert_eq!(ajena.apariencia.tema, bookos_shell::tema::Tema::Oscuro);
    assert_eq!(ajena.apariencia.superficies, Superficies::Opaco);
    assert!(ajena.apariencia.fondo.is_none());
    std::fs::remove_dir_all(&raiz)?;
    Ok(())
}

#[test]
// 0.1.1
// modificado en la 0.2.4 -- clic, arrastre y rueda sobre la fila de avatares
fn la_fila_atiende_al_clic_al_arrastre_y_a_la_rueda() {
    let personas = de_pega(&[
        ("daniel", "Daniel"),
        ("laura", "Laura"),
        ("alvaro", "Álvaro"),
    ]);
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), personas);
    acceso.pantalla = iced::Size::new(1280.0, 800.0);
    let y = acceso.centro_fila();
    let a = |x: f32| Mensaje::Puntero(Some(Point::new(x, y)));
    assert_eq!(acceso.usuario, "daniel", "entra con una cuenta ya elegida");

    // Clic en la de al lado, con el pulso de una mano.
    let _ = acceso.actualizar(a(768.0));
    let _ = acceso.actualizar(Mensaje::Pulsar(None));
    let _ = acceso.actualizar(a(771.0));
    let _ = acceso.actualizar(Mensaje::Soltar);
    assert_eq!(acceso.usuario, "laura");

    // Arrastrar la fila hacia la derecha trae la anterior.
    acceso.fila.fijar(1.0);
    let _ = acceso.actualizar(a(640.0));
    let _ = acceso.actualizar(Mensaje::Pulsar(None));
    let _ = acceso.actualizar(a(700.0));
    let _ = acceso.actualizar(a(770.0));
    assert!(acceso.fila.valor() < 0.5, "sigue al puntero");
    let _ = acceso.actualizar(Mensaje::Soltar);
    assert_eq!(acceso.usuario, "daniel");

    // Un gesto de rueda es una cuenta, aunque mande muchos avisos.
    for _ in 0..6 {
        let _ = acceso.actualizar(Mensaje::Rueda(5.0));
    }
    assert_eq!(acceso.usuario, "laura");

    // Fuera de la fila no se agarra nada.
    let _ = acceso.actualizar(Mensaje::Pulsar(Some(Point::new(768.0, 100.0))));
    assert!(acceso.arrastre.is_none());
}

#[test]
// añadido en la 0.2.4
fn otro_usuario_vuelve_a_la_cuenta_que_estaba_elegida() {
    let personas = de_pega(&[("daniel", "Daniel"), ("laura", "Laura")]);
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), personas);
    let _ = acceso.actualizar(Mensaje::Elegir(1));
    let _ = acceso.actualizar(Mensaje::Elegir(2));
    assert!(acceso.manual);
    assert!(acceso.usuario.is_empty());
    let _ = acceso.actualizar(Mensaje::VolverALaFila);
    assert!(!acceso.manual);
    assert_eq!(acceso.usuario, "laura");
}

#[test]
// añadido en la 0.2.4
fn el_velo_y_la_tinta_dependen_de_lo_clara_que_es_la_foto() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("bookos-greeter-velo-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let cargar = |gris: u8, claro: bool| -> anyhow::Result<usuarios::Fondo> {
        let ruta = dir.join(format!("{gris}-{claro}.png"));
        image::RgbaImage::from_pixel(320, 200, image::Rgba([gris, gris, gris, 255])).save(&ruta)?;
        let acabado = usuarios::Acabado {
            claro,
            velo: true,
            cristal: Some(0.34),
            px: 1.0,
        };
        let encaje = bookos_shell::EncajeFondo::Rellenar;
        usuarios::cargar_fondo(&ruta, (320, 200), 1.0, false, encaje, acabado)
            .ok_or_else(|| anyhow::anyhow!("fondo de prueba"))
    };
    let abajo = [0.3, 0.7, 0.4, 0.2];
    let arriba = [0.7, 0.0, 0.3, 0.1];
    assert!(!cargar(60, false)?.pide_tinta_oscura(abajo));
    // En claro el velo es de abajo: arriba manda la foto.
    let medio = cargar(170, true)?;
    assert!(medio.pide_tinta_oscura(arriba));
    assert!(!medio.pide_tinta_oscura(abajo));
    let blanco = cargar(250, true)?;
    assert!(blanco.pide_tinta_oscura(abajo));

    // El cristal sale con las esquinas recortadas y opaco por dentro.
    let trozo = blanco
        .vidrio((10, 10), (40, 20), 10.0, Color::from_rgba(0.0, 0.0, 0.0, 0.5))
        .expect("el fondo se cargó con cristal");
    let iced::widget::image::Handle::Rgba { pixels, .. } = trozo else {
        panic!("el cristal son píxeles");
    };
    assert_eq!(pixels[3], 0, "esquina");
    assert_eq!(pixels[(10 * 40 + 20) * 4 + 3], 255, "centro");
    std::fs::remove_dir_all(&dir)?;
    Ok(())
}

#[test]
// 0.1.1
// modified 0.2.4 -- la vuelta conserva parte del velo y altera los píxeles de las losas
fn renderiza_las_vistas_para_inspeccion() -> anyhow::Result<()> {
    use bookos_shell::tema::Tema;
    use iced::mouse::Cursor;
    use iced::{Font, Pixels, Rectangle, Size};
    use iced_graphics::Viewport;
    use iced_runtime::core::renderer::Style;
    use iced_runtime::user_interface::{Cache, UserInterface};

    let Some(directorio) = std::env::var_os("BOOKOS_GREETER_PREVIEW_DIR") else {
        return Ok(());
    };
    let directorio = PathBuf::from(directorio);
    std::fs::create_dir_all(&directorio)?;
    // La escala que pone BookOS en este panel: la que el greeter recibe ahora publicada.
    let (ancho, alto, escala) = (2880, 1800, 2.0);
    let solo = std::env::var("BOOKOS_GREETER_PREVIEW_VISTA").ok();
    let publicada = std::env::var_os("BOOKOS_GREETER_PREVIEW_PUBLICADO").map(PathBuf::from);
    let cristal = std::env::var_os("BOOKOS_GREETER_PREVIEW_CRISTAL").is_some();
    fn pregunta() -> Estado {
        Estado::Pregunta {
            texto: "Contraseña:".into(),
            tipo: TipoEntrada::Secreta,
        }
    }
    for (nombre, tema_de, preparar) in [
        ("fila", Tema::Oscuro, (|_| {}) as fn(&mut Acceso)),
        ("fila-claro", Tema::Claro, |_| {}),
        ("una", Tema::Oscuro, |a| {
            a.personas.truncate(1);
            a.señalada = 0;
            a.fila.fijar(0.0);
        }),
        ("muchas", Tema::Oscuro, |a| {
            a.personas.extend(de_pega(&[
                ("marta", "Marta"),
                ("nora", "Nora"),
                ("hugo", "Hugo"),
                ("iker", "Iker"),
            ]));
        }),
        ("a-medias", Tema::Oscuro, |a| a.fila.fijar(1.4)),
        ("sesion", Tema::Oscuro, |a| {
            a.abiertas = vec!["laura".into(), "daniel".into()];
            a.estado = Estado::Usuario;
        }),
        ("mayusculas", Tema::Claro, |a| a.caps_lock = true),
        ("acceso", Tema::Oscuro, |a| a.respuesta = "Prueba123".into()),
        ("acceso-claro", Tema::Claro, |a| a.respuesta = "Prueba123".into()),
        ("fallo", Tema::Oscuro, |a| {
            a.respuesta = "Prueba123".into();
            a.estado = pregunta();
            a.error = Some("Contraseña incorrecta".into());
        }),
        ("confirmar", Tema::Oscuro, |a| {
            a.respuesta = "Prueba123".into();
            a.confirmacion = Some((Peticion::Apagar, false));
        }),
        ("menu", Tema::Oscuro, |a| {
            a.panel_abierto = Some(Panel::Energia);
            a.panel_visible = Some(Panel::Energia);
            a.menu.fijar(1.0);
        }),
        ("bateria", Tema::Oscuro, |a| {
            a.panel_abierto = Some(Panel::Bateria);
            a.panel_visible = Some(Panel::Bateria);
            a.bateria_detalle.dato = Some(bookos_shell::Battery {
                percent: 49,
                charging: false,
                plugged: false,
                minutes: Some(74),
            });
            a.bateria_detalle.perfil = "balanced".into();
            a.pulgar.fijar(1.0);
            a.menu.fijar(1.0);
        }),
        ("bateria-claro", Tema::Claro, |a| {
            a.panel_abierto = Some(Panel::Bateria);
            a.panel_visible = Some(Panel::Bateria);
            a.bateria_detalle.dato = Some(bookos_shell::Battery {
                percent: 49,
                charging: false,
                plugged: false,
                minutes: Some(74),
            });
            a.bateria_detalle.perfil = "balanced".into();
            a.pulgar.fijar(1.0);
            a.menu.fijar(1.0);
        }),
        ("red", Tema::Oscuro, |a| {
            a.panel_abierto = Some(Panel::Red);
            a.panel_visible = Some(Panel::Red);
            a.wifi_switch.fijar(1.0);
            a.menu.fijar(1.0);
        }),
        ("red-claro", Tema::Claro, |a| {
            a.panel_abierto = Some(Panel::Red);
            a.panel_visible = Some(Panel::Red);
            a.wifi_switch.fijar(1.0);
            a.menu.fijar(1.0);
        }),
        ("idioma", Tema::Oscuro, |a| {
            a.panel_abierto = Some(Panel::Idioma);
            a.panel_visible = Some(Panel::Idioma);
            a.menu.fijar(1.0);
        }),
        ("otro", Tema::Claro, |a| {
            let _ = a.actualizar(Mensaje::Elegir(a.personas.len()));
        }),
        ("fundido", Tema::Oscuro, |a| {
            // Lo peor de cambiar de cuenta: dos fondos enteros mezclados.
            a.fondo_previo = a.fondo.clone().map(|f| (f, Some(Instant::now())));
        }),
        ("apartando", Tema::Oscuro, |a| {
            // A media salida de la interfaz (D_TARJETA). La última pasada se
            // construye ~280 ms después de esto (medido), así que se adelanta
            // el inicio: la imagen es aproximada, depende de lo que tarde.
            a.respuesta = "Prueba123".into();
            a.estado = Estado::Ocupado(Operacion::Autenticar);
            a.mostrar_carga_sesion().desde = Instant::now() + Duration::from_millis(170);
        }),
        ("vuelta", Tema::Oscuro, |a| {
            // A media vuelta del formulario tras una contraseña mal; mismo
            // adelanto que «apartando».
            a.respuesta = "Prueba123".into();
            a.fallo_desde = Some(Instant::now());
            a.vuelta_desde = Some(Instant::now() - Duration::from_millis(60));
        }),
        ("verificando", Tema::Oscuro, |a| {
            a.estado = Estado::Ocupado(Operacion::Autenticar);
            a.mostrar_carga_sesion();
        }),
        ("iniciando", Tema::Claro, |a| {
            a.estado = Estado::Ocupado(Operacion::Iniciar);
            // A medio camino del negro con el que se cede el VT.
            a.mostrar_carga_sesion().confirmado =
                Some(Instant::now() - bookos_shell::tema::D_PAGINA / 2);
        }),
    ] {
        if solo.as_deref().is_some_and(|elegida| elegida != nombre) {
            continue;
        }
        let personas = de_pega(&[
            ("daniel", "Daniel"),
            ("laura", "Laura"),
            ("alvaro", "Álvaro de la Fuente y Larguísimo Apellido"),
        ]);
        let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), personas);
        bookos_shell::tema::aplicar(tema_de);
        acceso.pantalla = Size::new(ancho as f32, alto as f32);
        acceso.escala = escala;
        acceso.entrada_desde -= std::time::Duration::from_secs(5);
        acceso.cambio_desde -= std::time::Duration::from_secs(5);
        // Con BOOKOS_GREETER_PREVIEW_PUBLICADO se viste como una carpeta
        // publicada de verdad: fondo, tema y paleta de esa sesión.
        if let Some(publicada) = &publicada {
            use std::os::unix::fs::MetadataExt;
            let uid = std::fs::metadata(publicada)?.uid();
            let cuenta = publicada
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("eve");
            let raiz = publicada.parent().unwrap_or(Path::new("/"));
            acceso.personas[0] = Persona::nueva(cuenta, "Daniel", Some(uid), raiz);
            acceso.personas[0].cuenta = "daniel".into();
            acceso.vestir(0);
        }
        let ruta_fondo = acceso.personas[0]
            .apariencia
            .fondo
            .clone()
            .or_else(|| usuarios::fondo_por_defecto(tema_de));
        let cargar = |densidad| {
            ruta_fondo
                .as_deref()
                .and_then(|ruta| {
                    usuarios::cargar_fondo(
                        ruta,
                        (ancho, alto),
                        densidad,
                        false,
                        bookos_shell::EncajeFondo::Rellenar,
                        usuarios::Acabado {
                            claro: tema_de == Tema::Claro,
                            velo: true,
                            cristal: bookos_shell::tema::cristal()
                                .then(bookos_shell::tema::adaptacion_cristal),
                            px: escala,
                        },
                    )
                })
        };
        let _ = acceso.actualizar(Mensaje::Elegir(1));
        acceso.fila.fijar(1.0);
        acceso.cambio_desde -= std::time::Duration::from_secs(5);
        // Al elegir se viste a la cuenta de mentira, que no trae nada publicado.
        acceso.vestir(0);
        bookos_shell::tema::aplicar(tema_de);
        if publicada.is_none() {
            bookos_shell::tema::aplicar_cristal(cristal);
        }
        acceso.fondo = cargar(1.0);
        acceso.tintar();
        acceso.teclado = Some("ES".into());
        preparar(&mut acceso);
        let mut renderer = iced_tiny_skia::Renderer::new(Font::DEFAULT, Pixels(16.0));
        let viewport = Viewport::with_physical_size(Size::new(ancho, alto), 1.0);
        let mut pixmap = tiny_skia::Pixmap::new(ancho, alto)
            .expect("dimensiones positivas para la vista previa");
        let mut mascara = tiny_skia::Mask::new(ancho, alto).expect("máscara del tamaño del pixmap");
        // Dos pasadas: la primera paga rasterizar SVG y subir imágenes a la
        // caché; la segunda es lo que cuesta un fotograma de animación.
        for pasada in 0..3 {
            // La tercera repinta solo la zona de la lista, que es lo que hace
            // el compositor de iced con el daño de un fotograma de la fila.
            let zona = if pasada == 2 {
                Rectangle::new(iced::Point::new(1100.0, 1100.0), Size::new(700.0, 650.0))
            } else {
                Rectangle::with_size(viewport.logical_size())
            };
            let inicio = std::time::Instant::now();
            let mut interfaz = UserInterface::build(
                acceso.vista(),
                viewport.logical_size(),
                Cache::default(),
                &mut renderer,
            );
            let _ = interfaz.update(
                &[iced::Event::Window(iced::window::Event::RedrawRequested(
                    std::time::Instant::now(),
                ))],
                Cursor::Unavailable,
                &mut renderer,
                &mut iced_runtime::core::clipboard::Null,
                &mut Vec::new(),
            );
            interfaz.draw(
                &mut renderer,
                &crate::tema_iced(&acceso),
                &Style {
                    text_color: Color::WHITE,
                },
                Cursor::Unavailable,
            );
            let interfaz_en = inicio.elapsed();
            renderer.draw(
                &mut pixmap.as_mut(),
                &mut mascara,
                &viewport,
                &[zona],
                vista::FONDO,
            );
            println!(
                "{nombre} pasada {pasada}: interfaz {interfaz_en:?}, total {:?}",
                inicio.elapsed()
            );
        }
        for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        // Las losas tienen que dar el mismo fondo que la imagen en una pieza:
        // una fila y una columna que las cruzan todas delatan una costura o
        // una losa corrida un píxel.
        if let Some(carga) = &acceso.carga_sesion
            && let Some(usuarios::Fondo { losas, .. }) = cargar(64.0)
            && let iced::widget::image::Handle::Rgba { pixels, .. } = &losas[0][0].0
        {
            // El fondo sigue detrás, atenuado; al iniciar, camino del negro.
            let suma = |datos: &[u8]| datos[..3].iter().map(|&c| u32::from(c)).sum::<u32>();
            let (pintado, original) = (suma(&pixmap.data()[..4]), suma(&pixels[..4]));
            assert!(pintado <= original, "{nombre}: el fondo no se aclara");
            if carga.confirmado.is_some() {
                assert!(pintado < original / 2, "{nombre}: va hacia negro");
            }
        } else if acceso.vuelta_desde.is_none()
            && acceso.confirmacion.is_none()
            && let Some(usuarios::Fondo { losas, .. }) = cargar(64.0)
            && let iced::widget::image::Handle::Rgba { pixels, .. } = &losas[0][0].0
        {
            let en = |x: u32, y: u32| ((y * ancho + x) * 4) as usize;
            for (x, y) in (0..ancho).map(|x| (x, 3)).chain((0..alto).map(|y| (3, y))) {
                assert_eq!(
                    pixmap.data()[en(x, y)..en(x, y) + 3],
                    pixels[en(x, y)..en(x, y) + 3],
                    "{nombre}: el fondo no coincide en ({x}, {y})"
                );
            }
        }
        pixmap.save_png(directorio.join(format!("{nombre}.png")))?;
    }
    Ok(())
}

#[test]
// 0.1.1
fn cambia_idioma_teclado_y_visibilidad_de_contrasena() {
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), Vec::new());
    let _ = acceso.actualizar(Mensaje::AbrirPanel(Some(Panel::Idioma)));
    assert_eq!(acceso.panel_abierto, Some(Panel::Idioma));
    assert!(acceso.menu.destino() > 0.0);

    let _ = acceso.actualizar(Mensaje::ElegirIdioma(Idioma::En));
    assert_eq!(acceso.idioma, Idioma::En);
    assert_eq!(acceso.idioma_pulgar.destino(), 1.0);

    let _ = acceso.actualizar(Mensaje::ElegirTeclado("us".into()));
    assert_eq!(acceso.teclado.as_deref(), Some("US"));
    assert_eq!(acceso.teclado_codigo, "us");

    // Alt+Shift avanza a la siguiente distribución de la lista.
    let _ = acceso.actualizar(Mensaje::SiguienteTeclado);
    assert_eq!(acceso.teclado_codigo, "gb");

    // Alternar visibilidad de contraseña y Bloq Mayús.
    assert!(!acceso.mostrar_respuesta);
    let _ = acceso.actualizar(Mensaje::AlternarMostrarClave);
    assert!(acceso.mostrar_respuesta);
    let _ = acceso.actualizar(Mensaje::AlternarMayusculas);
    assert!(acceso.caps_lock);

    // Esc con un panel abierto cierra el panel sin cancelar la sesión.
    let _ = acceso.actualizar(Mensaje::Cancelar);
    assert_eq!(acceso.panel_abierto, None);
    assert_eq!(acceso.menu.destino(), 0.0);
}

#[test]
// 0.1.1
fn gestiona_redes_wifi_y_perfiles_de_energia_en_vista_previa() {
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), Vec::new());
    let _ = acceso.actualizar(Mensaje::AbrirPanel(Some(Panel::Red)));
    assert_eq!(acceso.panel_abierto, Some(Panel::Red));
    assert_eq!(acceso.wifi_estado.ssid_actual.as_deref(), Some("BookOS-5G"));

    // Elegir una red segura no guardada pide contraseña antes de conectar.
    let _ = acceso.actualizar(Mensaje::WifiElegir(1));
    assert_eq!(acceso.wifi_conectar_a.as_deref(), Some("Invitados"));
    let _ = acceso.actualizar(Mensaje::WifiClave("clave1234".into()));
    let _ = acceso.actualizar(Mensaje::WifiConectar);
    assert_eq!(acceso.wifi_conectar_a, None);
    assert_eq!(acceso.wifi_estado.ssid_actual.as_deref(), Some("Invitados"));

    // Desconectar y apagar Wi-Fi.
    let _ = acceso.actualizar(Mensaje::WifiDesconectar);
    assert_eq!(acceso.wifi_estado.ssid_actual, None);
    let _ = acceso.actualizar(Mensaje::WifiAlternar(false));
    assert!(!acceso.wifi_estado.encendida);
    assert_eq!(acceso.wifi_switch.destino(), 0.0);

    // Cambiar el modo de energía en el panel de batería.
    let _ = acceso.actualizar(Mensaje::AbrirPanel(Some(Panel::Bateria)));
    assert_eq!(acceso.panel_abierto, Some(Panel::Bateria));
    let _ = acceso.actualizar(Mensaje::PerfilEnergia("performance".into()));
    assert_eq!(acceso.bateria_detalle.perfil, "performance");
    assert_eq!(acceso.pulgar.destino(), 2.0);
}

#[test]
fn apagar_y_reiniciar_piden_confirmacion_antes_de_ejecutar() {
    let (mut acceso, _) = Acceso::nuevo(None, "/sesion-no-utilizada".into(), Vec::new());
    let _ = acceso.actualizar(Mensaje::Energia(Peticion::Apagar));
    assert_eq!(acceso.confirmacion, Some((Peticion::Apagar, false)));
    assert_eq!(acceso.error, None);

    // Esc cancela sin ejecutar.
    let _ = acceso.actualizar(Mensaje::Cancelar);
    assert_eq!(acceso.confirmacion, None);
    assert_eq!(acceso.error, None);

    // Confirmar con teclado (Derecha + Intro) ejecuta (en vista previa deja aviso).
    let _ = acceso.actualizar(Mensaje::Energia(Peticion::Reiniciar));
    assert_eq!(acceso.confirmacion, Some((Peticion::Reiniciar, false)));
    let _ = acceso.actualizar(Mensaje::ConfirmarFoco(true));
    assert_eq!(acceso.confirmacion, Some((Peticion::Reiniciar, true)));
    let _ = acceso.actualizar(Mensaje::Continuar);
    assert_eq!(acceso.confirmacion, None);
    assert!(acceso.error.as_deref().is_some_and(|e| e.contains("reboot")));

    // Suspender es reversible y no pide confirmación.
    acceso.error = None;
    let _ = acceso.actualizar(Mensaje::Energia(Peticion::Suspender));
    assert_eq!(acceso.confirmacion, None);
    assert!(acceso.error.as_deref().is_some_and(|e| e.contains("suspend")));
}

#[test]
fn el_tema_claro_adapta_fondo_y_tinta_del_campo() {
    bookos_shell::tema::aplicar(bookos_shell::tema::Tema::Oscuro);
    let oscuro_fondo = bookos_shell::bloqueo::fondo_campo();
    let oscuro_tinta = bookos_shell::bloqueo::tinta_campo();
    bookos_shell::tema::aplicar(bookos_shell::tema::Tema::Claro);
    let claro_fondo = bookos_shell::bloqueo::fondo_campo();
    let claro_tinta = bookos_shell::bloqueo::tinta_campo();
    assert_ne!(oscuro_fondo, claro_fondo);
    assert_ne!(oscuro_tinta, claro_tinta);
    bookos_shell::tema::aplicar(bookos_shell::tema::Tema::Oscuro);
}

#[test]
fn recuerda_el_ultimo_usuario_al_autenticar() -> anyhow::Result<()> {
    let personas = de_pega(&[("daniel", "Daniel"), ("laura", "Laura")]);
    let (mut acceso, servidor) = Servidor::con_personas(personas, |mut socket| {
        assert!(
            matches!(comenzar(&mut socket)?, Request::CreateSession { username } if username == "laura")
        );
        escribir(&mut socket, &Response::Success)?;
        Ok(())
    })?;
    let mensaje = recibir(acceso.actualizar(Mensaje::Elegir(1)));
    assert!(matches!(
        mensaje,
        Mensaje::Recibido(Operacion::Autenticar, Ok(Respuesta::Confirmado))
    ));
    assert_eq!(acceso.usuario, "laura");

    // Comprueba que `greeter.env` guarda y conserva el último usuario al cambiar teclado/idioma.
    let dir = std::env::temp_dir().join(format!("bookos-greeter-last-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let ruta = dir.join("greeter.env");
    sistema::guardar_preferencias_en(&ruta, "es", "es_ES.UTF-8", Some("laura"));
    assert_eq!(sistema::leer_ultimo_usuario_en(&ruta).as_deref(), Some("laura"));
    sistema::guardar_preferencias_en(&ruta, "us", "en_US.UTF-8", None);
    assert_eq!(sistema::leer_ultimo_usuario_en(&ruta).as_deref(), Some("laura"));
    std::fs::remove_dir_all(&dir)?;
    servidor.terminar()
}

#[test]
fn la_entrada_del_greeter_se_funde_desde_negro_y_respeta_efectos_reducidos() {
    let (acceso, _) = Acceso::nuevo(None, "/s".into(), Vec::new());
    assert!(acceso.velo_entrada_para(std::time::Duration::ZERO, false) == 1.0);
    assert!(acceso.velo_entrada_para(std::time::Duration::from_secs(2), false) == 0.0);
    assert_eq!(
        acceso.velo_entrada_para(std::time::Duration::ZERO, true),
        0.0
    );
}

#[test]
fn relevo_escribe_marcador_al_iniciar_y_cede_en_efectos_reducidos() -> anyhow::Result<()> {
    let dir = std::env::temp_dir().join(format!("bookos-greeter-relevo-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let listo = dir.join("listo");
    let (mut acceso, servidor) = Servidor::nuevo(|mut socket| {
        assert!(matches!(
            comenzar(&mut socket)?,
            Request::CreateSession { .. }
        ));
        escribir(&mut socket, &Response::Success)?;
        assert!(matches!(
            leer::<Request>(&mut socket)?,
            Request::StartSession { .. }
        ));
        escribir(&mut socket, &Response::Success)?;
        Ok(())
    })?;
    acceso.relevo = true;
    acceso.listo_ruta = Some(listo.clone());

    let _ = acceso.actualizar(Mensaje::Usuario("eve".into()));
    let confirmar = recibir(acceso.actualizar(Mensaje::Continuar));
    let _ = acceso.actualizar(confirmar);
    assert!(matches!(
        acceso.carga_sesion.as_ref().map(|c| &c.fase),
        Some(FaseCarga::ArranquePendiente)
    ));

    // Primer fotograma: pasa a Cediendo (pinta el fotograma limpio) sin llamar aún a StartSession.
    let primer = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    assert!(iced_runtime::task::into_stream(primer).is_none());
    assert!(matches!(
        acceso.carga_sesion.as_ref().map(|c| &c.fase),
        Some(FaseCarga::Cediendo)
    ));

    // Segundo fotograma: dispara StartSession.
    let segundo = acceso.actualizar(Mensaje::FotogramaCarga(
        Instant::now() + bookos_shell::tema::D_PAGINA,
    ));
    let msg = recibir(segundo);
    let salida = acceso.actualizar(msg);
    let mut acciones = iced_runtime::task::into_stream(salida).expect("cierra greeter");
    assert!(matches!(block_on(acciones.next()), Some(Action::Exit)));
    assert_eq!(std::fs::read_to_string(&listo)?, "ok");

    // Comprueba también el comportamiento inmediato en efectos reducidos.
    bookos_shell::tema::aplicar_efectos_reducidos(true);
    let carga = CargaSesion {
        desde: Instant::now(),
        fase: FaseCarga::ArranquePendiente,
        confirmado: Some(Instant::now()),
    };
    assert_eq!(carga.progreso_confirmado(Instant::now()), 1.0);
    assert!(carga.puede_ceder(Instant::now()));
    bookos_shell::tema::aplicar_efectos_reducidos(false);

    std::fs::remove_dir_all(&dir)?;
    servidor.terminar()
}

#[test]
fn evita_doble_escalado_con_compositor_o_densidad_mayor_que_uno() {
    let (mut acceso, _) = Acceso::nuevo(None, "/s".into(), Vec::new());
    acceso.escala_fijada = false;
    let _ = acceso.actualizar(Mensaje::Densidad(2.0));
    let _ = acceso.actualizar(Mensaje::Pantalla(Size::new(1440.0, 900.0)));
    assert_eq!(acceso.escala, 1.0);

    acceso.escala_fijada = true;
    let _ = acceso.actualizar(Mensaje::Densidad(1.0));
    let _ = acceso.actualizar(Mensaje::Pantalla(Size::new(2880.0, 1800.0)));
    assert_eq!(acceso.escala, 1.0);
}


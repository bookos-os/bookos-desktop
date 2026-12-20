//! Aislamiento y enrutado de audio por aplicación en PipeWire al compartir una ventana.
//!
//! Cuando el usuario elige compartir una ventana concreta con «Compartir audio
//! de esta aplicación», `bookos-pipewire` crea una fuente virtual dedicada
//! (`Audio/Source/Virtual` respaldada por `support.null-audio-sink` con
//! `monitor.passthrough = true`) y:
//!
//! 1. Enlaza en el grafo de PipeWire todos los flujos de reproducción
//!    (`Stream/Output/Audio`) que pertenecen a la aplicación de la ventana
//!    compartida (por árbol de PIDs, cgroup de aplicación, `application.id` o
//!    identidad de binario/app).
//! 2. Redirige mediante la metadata `default` (`target.object = <object.serial>`)
//!    los flujos de captura de escritorio (`Stream/Input/Audio` con
//!    `stream.capture.sink = true` o conectados al `.monitor` de un sumidero —por
//!    ejemplo Discord, Vesktop/Venmic o Chromium—) hacia esa fuente virtual,
//!    **sin tocar jamás micrófonos ni medidores `stream.monitor`**.
//!
//! Al cerrar la sesión de captura se restauran las redirecciones y se destruyen
//! todos los enlaces y el nodo virtual creados.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use pipewire as pw;

/// Identidad de la aplicación cuyo audio se quiere aislar para una sesión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjetivoAudio {
    pub pid: Option<u32>,
    pub cgroup: Option<String>,
    pub binario: Option<String>,
    pub app_id: String,
    pub app_nombre: String,
    /// Quién pidió compartir pantalla (para no enlazar su propio audio salvo que
    /// el usuario esté compartiendo precisamente una ventana suya).
    pub solicitante_app_id: String,
    pub solicitante_pid: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InfoProceso {
    pub ancestros: Vec<u32>,
    pub cgroup: Option<String>,
    pub binario: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InfoNodo {
    pub id: u32,
    pub cliente: Option<u32>,
    pub serial: Option<String>,
    pub media_class: String,
    pub node_name: String,
    pub app_name: String,
    pub app_id: String,
    pub process_binary: String,
    pub pid: Option<u32>,
    pub capture_sink: bool,
    pub stream_monitor: bool,
    pub target_object: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InfoPuerto {
    pub id: u32,
    pub node_id: u32,
    pub direction: String,
    pub channel: String,
    pub monitor: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct InfoEnlace {
    pub out_node: u32,
    pub out_port: u32,
    pub in_node: u32,
    pub in_port: u32,
}

/// Ejecutable base de un proceso (`/proc/<pid>/exe` o `/proc/<pid>/comm`) en minúsculas.
pub fn binario_de_pid(pid: u32) -> Option<String> {
    if let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe"))
        && let Some(nombre) = exe.file_name().and_then(|n| n.to_str())
    {
        // Linux añade « (deleted)» cuando el binario se actualizó en caliente.
        let limpio = nombre.strip_suffix(" (deleted)").unwrap_or(nombre).trim();
        if !limpio.is_empty() {
            return Some(limpio.to_lowercase());
        }
    }
    let comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    let limpio = comm.trim();
    (!limpio.is_empty()).then(|| limpio.to_lowercase())
}

/// Ámbito de aplicación de `/proc/<pid>/cgroup`, solo si distingue una app concreta.
///
/// Las unidades genéricas de sesión (`session-`, `bookos-session`, `user@`,
/// `init.scope`) devuelven `None`: agrupan demasiadas aplicaciones distintas.
pub fn cgroup_app_de_pid(pid: u32) -> Option<String> {
    let texto = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    parsear_cgroup_app(&texto)
}

fn parsear_cgroup_app(texto: &str) -> Option<String> {
    for linea in texto.lines() {
        let ruta = linea.rsplit(':').next().unwrap_or(linea).trim();
        let unidad = ruta.rsplit('/').find(|s| !s.is_empty())?;
        if unidad.starts_with("session-")
            || unidad.starts_with("bookos-session")
            || unidad.starts_with("user@")
            || unidad == "init.scope"
        {
            continue;
        }
        if unidad.starts_with("app-") || unidad.starts_with("flatpak-") {
            return Some(unidad.to_string());
        }
    }
    None
}

/// Cadena de ancestros del proceso `pid` (sin incluir `pid` ni el propio compositor).
pub fn ancestros_pid(pid: u32) -> Vec<u32> {
    let mut salida = Vec::new();
    let mut actual = pid;
    let propio = std::process::id();
    for _ in 0..12 {
        let Some(ppid) = leer_ppid(actual) else {
            break;
        };
        if ppid <= 1 || ppid == actual || ppid == propio || salida.contains(&ppid) {
            break;
        }
        salida.push(ppid);
        actual = ppid;
    }
    salida
}

fn leer_ppid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let cierre = stat.rfind(')')?;
    let resto = stat.get(cierre + 1..)?.trim_start();
    // Después de `)` van: state, ppid, ...
    let mut partes = resto.split_whitespace();
    let _estado = partes.next()?;
    partes.next()?.parse::<u32>().ok()
}

fn leer_info_proceso(pid: u32) -> InfoProceso {
    InfoProceso {
        ancestros: ancestros_pid(pid),
        cgroup: cgroup_app_de_pid(pid),
        binario: binario_de_pid(pid),
    }
}

fn normalizar_id(s: &str) -> String {
    let sin_desktop = s.trim().strip_suffix(".desktop").unwrap_or(s.trim());
    let cola = sin_desktop.rsplit('.').next().unwrap_or(sin_desktop);
    cola.to_lowercase()
}

fn tokens_identidad(s: &str) -> Vec<String> {
    let limpio = s.trim().strip_suffix(".desktop").unwrap_or(s.trim());
    let mut out = Vec::new();
    let base = limpio.to_lowercase();
    if base.len() >= 3 {
        out.push(base.clone());
    }
    if let Some(cola) = base.rsplit('.').next()
        && cola.len() >= 3
        && !out.iter().any(|t| t == cola)
    {
        out.push(cola.to_string());
    }
    for tok in base
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 3)
    {
        if !out.iter().any(|t| t == tok) {
            out.push(tok.to_string());
        }
    }
    out
}

fn identidades_coinciden(a: &[String], b: &[String]) -> bool {
    a.iter().any(|ta| b.iter().any(|tb| ta == tb))
}

/// Decide si un nodo PipeWire de salida de audio pertenece a la aplicación de la
/// ventana compartida.
pub(crate) fn coincide_nodo_salida(
    objetivo: &ObjetivoAudio,
    nodo: &InfoNodo,
    info_pid: &dyn Fn(u32) -> InfoProceso,
) -> bool {
    if nodo.media_class != "Stream/Output/Audio" {
        return false;
    }

    let info_nodo = nodo.pid.map(info_pid);

    if let (Some(obj_pid), Some(nodo_pid)) = (objetivo.pid, nodo.pid) {
        if nodo_pid == obj_pid {
            return true;
        }
        let info_obj = info_pid(obj_pid);
        if let Some(ref info_n) = info_nodo
            && (info_n.ancestros.contains(&obj_pid) || info_obj.ancestros.contains(&nodo_pid))
        {
            return true;
        }
        if let (Some(cg_obj), Some(cg_nodo)) = (
            objetivo.cgroup.as_deref(),
            info_nodo.as_ref().and_then(|i| i.cgroup.as_deref()),
        ) {
            return cg_obj == cg_nodo;
        }
    }

    if !objetivo.app_id.trim().is_empty()
        && !nodo.app_id.trim().is_empty()
        && normalizar_id(&objetivo.app_id) == normalizar_id(&nodo.app_id)
    {
        return true;
    }

    let mut tokens_obj = Vec::new();
    for fuente in [
        objetivo.app_id.as_str(),
        objetivo.app_nombre.as_str(),
        objetivo.binario.as_deref().unwrap_or(""),
    ] {
        for tok in tokens_identidad(fuente) {
            if !tokens_obj.contains(&tok) {
                tokens_obj.push(tok);
            }
        }
    }
    if tokens_obj.is_empty() {
        return false;
    }

    let binario_nodo = if !nodo.process_binary.trim().is_empty() {
        nodo.process_binary.as_str()
    } else {
        info_nodo
            .as_ref()
            .and_then(|i| i.binario.as_deref())
            .unwrap_or("")
    };

    let mut tokens_nodo = Vec::new();
    for fuente in [
        binario_nodo,
        nodo.app_id.as_str(),
        nodo.app_name.as_str(),
        nodo.node_name.as_str(),
    ] {
        for tok in tokens_identidad(fuente) {
            if !tokens_nodo.contains(&tok) {
                tokens_nodo.push(tok);
            }
        }
    }

    // Evitar arrastrar audio del propio cliente que comparte (p. ej. Vesktop/Discord)
    // si la aplicación objetivo no es él mismo.
    if !objetivo.solicitante_app_id.trim().is_empty() {
        let tokens_sol = tokens_identidad(&objetivo.solicitante_app_id);
        let obj_es_solicitante = identidades_coinciden(&tokens_obj, &tokens_sol);
        if !obj_es_solicitante && identidades_coinciden(&tokens_nodo, &tokens_sol) {
            return false;
        }
    }

    identidades_coinciden(&tokens_obj, &tokens_nodo)
}

/// Decide si un flujo `Stream/Input/Audio` está capturando el audio del escritorio
/// (monitor de un sink) para compartirlo y puede redirigirse a nuestra fuente virtual.
///
/// Nunca devuelve `true` para micrófonos ni para medidores `stream.monitor`.
pub(crate) fn es_bucle_escritorio_redirigible(
    nodo: &InfoNodo,
    enlaces: &HashMap<u32, InfoEnlace>,
    puertos: &HashMap<u32, InfoPuerto>,
    nodos: &HashMap<u32, InfoNodo>,
    nombre_propio: &str,
) -> bool {
    if nodo.media_class != "Stream/Input/Audio" || nodo.stream_monitor {
        return false;
    }
    let bajo = nodo.node_name.to_lowercase();
    let bin = nodo.process_binary.to_lowercase();
    if bajo.starts_with("bookos-") || bin == "wf-recorder" || bin == "pavucontrol" {
        return false;
    }
    if nodo.node_name == nombre_propio {
        return false;
    }

    if nodo.capture_sink || nodo.target_object.ends_with(".monitor") {
        return true;
    }

    enlaces.values().any(|l| {
        if l.in_node != nodo.id {
            return false;
        }
        let Some(puerto_out) = puertos.get(&l.out_port) else {
            return false;
        };
        let Some(nodo_out) = nodos.get(&l.out_node) else {
            return false;
        };
        puerto_out.monitor
            && nodo_out.media_class == "Audio/Sink"
            && nodo_out.node_name != nombre_propio
    })
}

fn pertenece_al_solicitante(
    objetivo: &ObjetivoAudio,
    nodo: &InfoNodo,
    ancestros: impl FnOnce(u32) -> Vec<u32>,
) -> bool {
    if let (Some(solicitante), Some(pid)) = (objetivo.solicitante_pid, nodo.pid) {
        return solicitante == pid || ancestros(pid).contains(&solicitante);
    }
    !objetivo.solicitante_app_id.is_empty() && objetivo.solicitante_app_id == nodo.app_id
}

/// Empareja puertos de salida de la aplicación con puertos de entrada del nodo virtual.
pub(crate) fn emparejar_puertos(
    salida: &[&InfoPuerto],
    entrada: &[&InfoPuerto],
) -> Vec<(u32, u32)> {
    let mut pares = Vec::new();
    let buscar_in = |canal: &str| {
        entrada
            .iter()
            .find(|p| p.channel.eq_ignore_ascii_case(canal))
            .map(|p| p.id)
    };

    for p_out in salida {
        let canal = p_out.channel.to_ascii_uppercase();
        match canal.as_str() {
            "FL" | "FR" => {
                if let Some(p_in) = buscar_in(&canal) {
                    pares.push((p_out.id, p_in));
                }
            }
            "MONO" | "FC" | "LFE" => {
                if let Some(fl) = buscar_in("FL") {
                    pares.push((p_out.id, fl));
                }
                if let Some(fr) = buscar_in("FR") {
                    pares.push((p_out.id, fr));
                }
            }
            "RL" | "SL" => {
                if let Some(fl) = buscar_in("FL") {
                    pares.push((p_out.id, fl));
                }
            }
            "RR" | "SR" => {
                if let Some(fr) = buscar_in("FR") {
                    pares.push((p_out.id, fr));
                }
            }
            _ => {}
        }
    }

    if pares.is_empty() && !salida.is_empty() && !entrada.is_empty() {
        for (i, p_out) in salida.iter().enumerate() {
            let p_in = entrada[i % entrada.len()];
            pares.push((p_out.id, p_in.id));
        }
    }

    pares
}

struct EnlaceActivo {
    link: pw::link::Link,
    out_port: u32,
    in_port: u32,
}

struct SesionAudio {
    objetivo: ObjetivoAudio,
    nombre_nodo: String,
    nodo_virtual: pw::node::Node,
    enlaces: Vec<EnlaceActivo>,
    redirigidos: HashSet<u32>,
}

/// Estado del grafo PipeWire en el hilo `bookos-pipewire` para compartir audio por app.
pub struct GestorAudio {
    _reg_oyente: pw::registry::Listener,
    estado: Rc<std::cell::RefCell<EstadoGrafo>>,
}

#[derive(Default)]
struct EstadoGrafo {
    nodos: HashMap<u32, InfoNodo>,
    clientes: HashMap<u32, (pw::client::ClientListener, pw::client::Client)>,
    pid_clientes: HashMap<u32, u32>,
    puertos: HashMap<u32, InfoPuerto>,
    enlaces: HashMap<u32, InfoEnlace>,
    metadata_default: Option<(u32, pw::metadata::Metadata)>,
    sesiones: HashMap<u32, SesionAudio>,
    /// Última sesión abierta: gobierna la redirección del bucle de escritorio
    /// cuando hay más de una emisión con audio simultánea.
    activa_principal: Option<u32>,
}

impl GestorAudio {
    /// Engancha el registro de PipeWire al hilo existente de vídeo/capturas.
    pub fn new(core: &pw::core::CoreRc) -> anyhow::Result<Self> {
        let registry = core.get_registry_rc()?;
        let estado = Rc::new(std::cell::RefCell::new(EstadoGrafo::default()));
        let estado_add = estado.clone();
        let estado_rm = estado.clone();
        let registry_bind = registry.clone();
        let core_add = core.clone();

        let _reg_oyente =
            registry
                .add_listener_local()
                .global(move |obj| {
                    let Some(props) = obj.props else {
                        return;
                    };
                    if obj.type_ == pw::types::ObjectType::Client {
                        if let Ok(cliente) = registry_bind.bind::<pw::client::Client, _>(obj) {
                            let id = obj.id;
                            let estado = Rc::downgrade(&estado_add);
                            let core = core_add.clone();
                            let oyente = cliente
                                .add_listener_local()
                                .info(move |info| {
                                    let Some(estado) = estado.upgrade() else {
                                        return;
                                    };
                                    let Some(pid) = info
                                        .props()
                                        .and_then(|props| props.get("pipewire.sec.pid"))
                                        .and_then(|pid| pid.parse().ok())
                                    else {
                                        return;
                                    };
                                    let anterior = estado.borrow_mut().pid_clientes.insert(id, pid);
                                    if anterior != Some(pid) {
                                        reconciliar_estado(&core, &estado);
                                    }
                                })
                                .register();
                            estado_add
                                .borrow_mut()
                                .clientes
                                .insert(id, (oyente, cliente));
                        }
                        return;
                    }
                    let relevante = {
                        let mut g = estado_add.borrow_mut();
                        match obj.type_ {
                            pw::types::ObjectType::Node => {
                                let media_class = props.get("media.class").unwrap_or("");
                                if matches!(
                                    media_class,
                                    "Stream/Output/Audio"
                                        | "Stream/Input/Audio"
                                        | "Audio/Source/Virtual"
                                        | "Audio/Sink"
                                ) {
                                    let pid = props
                                        .get("application.process.id")
                                        .and_then(|s| s.parse::<u32>().ok());
                                    let info = InfoNodo {
                                        id: obj.id,
                                        cliente: props
                                            .get("client.id")
                                            .and_then(|s| s.parse().ok()),
                                        serial: props.get("object.serial").map(str::to_string),
                                        media_class: media_class.to_string(),
                                        node_name: props.get("node.name").unwrap_or("").to_string(),
                                        app_name: props
                                            .get("application.name")
                                            .unwrap_or("")
                                            .to_string(),
                                        app_id: props
                                            .get("application.id")
                                            .or_else(|| props.get("pipewire.access.portal.app_id"))
                                            .unwrap_or("")
                                            .to_string(),
                                        process_binary: props
                                            .get("application.process.binary")
                                            .unwrap_or("")
                                            .to_string(),
                                        pid,
                                        capture_sink: props.get("stream.capture.sink")
                                            == Some("true"),
                                        stream_monitor: props.get("stream.monitor") == Some("true"),
                                        target_object: props
                                            .get("target.object")
                                            .unwrap_or("")
                                            .to_string(),
                                    };
                                    g.nodos.insert(obj.id, info);
                                    !g.sesiones.is_empty()
                                } else {
                                    false
                                }
                            }
                            pw::types::ObjectType::Port => {
                                if let Some(node_id) =
                                    props.get("node.id").and_then(|s| s.parse::<u32>().ok())
                                {
                                    let info = InfoPuerto {
                                        id: obj.id,
                                        node_id,
                                        direction: props
                                            .get("port.direction")
                                            .unwrap_or("")
                                            .to_string(),
                                        channel: props
                                            .get("audio.channel")
                                            .unwrap_or("")
                                            .to_string(),
                                        monitor: props.get("port.monitor") == Some("true"),
                                    };
                                    g.puertos.insert(obj.id, info);
                                    !g.sesiones.is_empty()
                                } else {
                                    false
                                }
                            }
                            pw::types::ObjectType::Link => {
                                if let (
                                    Some(out_node),
                                    Some(out_port),
                                    Some(in_node),
                                    Some(in_port),
                                ) = (
                                    props
                                        .get("link.output.node")
                                        .and_then(|s| s.parse::<u32>().ok()),
                                    props
                                        .get("link.output.port")
                                        .and_then(|s| s.parse::<u32>().ok()),
                                    props
                                        .get("link.input.node")
                                        .and_then(|s| s.parse::<u32>().ok()),
                                    props
                                        .get("link.input.port")
                                        .and_then(|s| s.parse::<u32>().ok()),
                                ) {
                                    let info = InfoEnlace {
                                        out_node,
                                        out_port,
                                        in_node,
                                        in_port,
                                    };
                                    g.enlaces.insert(obj.id, info);
                                    !g.sesiones.is_empty()
                                } else {
                                    false
                                }
                            }
                            pw::types::ObjectType::Metadata => {
                                if props.get("metadata.name") == Some("default")
                                    && let Ok(meta) =
                                        registry_bind.bind::<pw::metadata::Metadata, _>(obj)
                                {
                                    g.metadata_default = Some((obj.id, meta));
                                    !g.sesiones.is_empty()
                                } else {
                                    false
                                }
                            }
                            _ => false,
                        }
                    };
                    if relevante {
                        reconciliar_estado(&core_add, &estado_add);
                    }
                })
                .global_remove(move |id| {
                    let mut g = estado_rm.borrow_mut();
                    g.nodos.remove(&id);
                    g.clientes.remove(&id);
                    g.pid_clientes.remove(&id);
                    g.puertos.remove(&id);
                    g.enlaces.remove(&id);
                    if g.metadata_default
                        .as_ref()
                        .is_some_and(|(meta_id, _)| *meta_id == id)
                    {
                        g.metadata_default = None;
                    }
                    for sesion in g.sesiones.values_mut() {
                        sesion.redirigidos.remove(&id);
                    }
                })
                .register();

        Ok(Self {
            _reg_oyente,
            estado,
        })
    }

    /// Crea la fuente virtual para una sesión y enlaza los flujos actuales de su app.
    pub fn abrir(&mut self, core: &pw::core::CoreRc, sesion: u32, objetivo: ObjetivoAudio) {
        self.cerrar(core, sesion);

        let nombre_nodo = format!("bookos-audio-compartido-{sesion}");
        let etiqueta = if objetivo.app_nombre.trim().is_empty() {
            objetivo.app_id.as_str()
        } else {
            objetivo.app_nombre.as_str()
        };
        let descripcion = format!(
            "{}: {}",
            bookos_shell::t("Audio compartido", "Shared audio"),
            if etiqueta.trim().is_empty() {
                bookos_shell::t("Aplicación", "Application")
            } else {
                etiqueta
            }
        );

        let props = pw::properties::properties! {
            "factory.name" => "support.null-audio-sink",
            "node.name" => nombre_nodo.as_str(),
            "node.description" => descripcion.as_str(),
            "application.name" => descripcion.as_str(),
            "media.class" => "Audio/Source/Virtual",
            "audio.position" => "FL,FR",
            "monitor.passthrough" => "true",
            "adapter.auto-port-config" => "{ mode = dsp monitor = true position = preserve }",
            "priority.session" => "0",
            "object.linger" => "false",
        };
        let Ok(nodo_virtual) = core
            .create_object::<pw::node::Node>("adapter", &props)
            .inspect_err(|err| tracing::warn!(sesion, "no se pudo crear fuente de audio virtual: {err}"))
        else {
            return;
        };

        tracing::info!(
            sesion,
            %nombre_nodo,
            app = %objetivo.app_nombre,
            pid = ?objetivo.pid,
            "fuente virtual de audio por aplicación creada"
        );

        {
            let mut g = self.estado.borrow_mut();
            g.sesiones.insert(
                sesion,
                SesionAudio {
                    objetivo,
                    nombre_nodo,
                    nodo_virtual,
                    enlaces: Vec::new(),
                    redirigidos: HashSet::new(),
                },
            );
            g.activa_principal = Some(sesion);
        }
        reconciliar_estado(core, &self.estado);
    }

    /// Destruye la fuente virtual, sus enlaces y restaura `target.object`.
    pub fn cerrar(&mut self, core: &pw::core::CoreRc, sesion: u32) {
        let mut g = self.estado.borrow_mut();
        let Some(s) = g.sesiones.remove(&sesion) else {
            return;
        };
        if g.activa_principal == Some(sesion) {
            g.activa_principal = g.sesiones.keys().copied().max();
        }
        if let Some((_, ref metadata)) = g.metadata_default {
            for id in s.redirigidos {
                metadata.set_property(id, "target.object", None, None);
            }
        }
        for e in s.enlaces {
            let _ = core.destroy_object(e.link);
        }
        let _ = core.destroy_object(s.nodo_virtual);
        tracing::info!(sesion, "fuente virtual de audio por aplicación cerrada");
    }
}

/// Sincroniza enlaces `Stream/Output/Audio -> fuente virtual` y redirecciones `target.object`.
fn reconciliar_estado(
    core: &pw::core::CoreRc,
    estado: &Rc<std::cell::RefCell<EstadoGrafo>>,
) {
    let mut nuevos_enlaces: Vec<(u32, EnlaceActivo)> = Vec::new();
    let mut g = estado.borrow_mut();
    if g.sesiones.is_empty() {
        return;
    }

    let puertos = g.puertos.clone();
    let mut nodos = g.nodos.clone();
    // Los flujos nativos de PipeWire pueden omitir application.process.id en
    // el nodo. En su conexión el servidor sí publica el PID autenticado.
    for nodo in nodos.values_mut() {
        nodo.pid = nodo
            .pid
            .or_else(|| g.pid_clientes.get(&nodo.cliente?).copied());
    }
    let enlaces = g.enlaces.clone();
    let activa_principal = g.activa_principal;
    let meta = g
        .metadata_default
        .as_ref()
        .map(|(_, m)| m as *const pw::metadata::Metadata);

    let ids_sesion: Vec<u32> = g.sesiones.keys().copied().collect();
    for sid in ids_sesion {
        let (nombre_nodo, objetivo, ya_enlazados, redirigidos) = {
            let Some(s) = g.sesiones.get_mut(&sid) else {
                continue;
            };
            s.enlaces
                .retain(|e| puertos.contains_key(&e.out_port) && puertos.contains_key(&e.in_port));
            let pares: HashSet<(u32, u32)> =
                s.enlaces.iter().map(|e| (e.out_port, e.in_port)).collect();
            (
                s.nombre_nodo.clone(),
                s.objetivo.clone(),
                pares,
                s.redirigidos.clone(),
            )
        };

        let Some(virtual_nodo) = nodos.values().find(|n| n.node_name == nombre_nodo) else {
            continue;
        };
        let virtual_id = virtual_nodo.id;
        let puertos_in: Vec<&InfoPuerto> = puertos
            .values()
            .filter(|p| p.node_id == virtual_id && p.direction == "in")
            .collect();

        if !puertos_in.is_empty() {
            for nodo_app in nodos.values() {
                if !coincide_nodo_salida(&objetivo, nodo_app, &leer_info_proceso) {
                    continue;
                }
                let puertos_out: Vec<&InfoPuerto> = puertos
                    .values()
                    .filter(|p| p.node_id == nodo_app.id && p.direction == "out")
                    .collect();
                for (out_port, in_port) in emparejar_puertos(&puertos_out, &puertos_in) {
                    if ya_enlazados.contains(&(out_port, in_port))
                        || enlaces
                            .values()
                            .any(|l| l.out_port == out_port && l.in_port == in_port)
                    {
                        continue;
                    }
                    let out_node_s = nodo_app.id.to_string();
                    let out_port_s = out_port.to_string();
                    let in_node_s = virtual_id.to_string();
                    let in_port_s = in_port.to_string();
                    let props = pw::properties::properties! {
                        "link.output.node" => out_node_s.as_str(),
                        "link.output.port" => out_port_s.as_str(),
                        "link.input.node" => in_node_s.as_str(),
                        "link.input.port" => in_port_s.as_str(),
                        "object.linger" => "false",
                    };
                    if let Ok(link) = core.create_object::<pw::link::Link>("link-factory", &props)
                    {
                        nuevos_enlaces.push((
                            sid,
                            EnlaceActivo {
                                link,
                                out_port,
                                in_port,
                            },
                        ));
                    }
                }
            }
        }

        // Redirigir flujos de captura de escritorio solo si somos la sesión principal
        // y tenemos `object.serial` numérico (requerido por WirePlumber `find-defined-target.lua`
        // para cruzar `stream.capture.sink=true` con `Audio/Source/Virtual`).
        if activa_principal == Some(sid)
            && let (Some(meta_ptr), Some(serial)) = (meta, virtual_nodo.serial.as_deref())
        {
            // SAFETY: `meta_ptr` apunta a `g.metadata_default`, que sigue vivo dentro de
            // este bloque mientras solo mutamos `g.sesiones` después.
            let metadata = unsafe { &*meta_ptr };
            let mut nuevos_redirigidos = Vec::new();
            for nodo in nodos.values() {
                if redirigidos.contains(&nodo.id) {
                    continue;
                }
                if es_bucle_escritorio_redirigible(nodo, &enlaces, &puertos, &nodos, &nombre_nodo)
                    && pertenece_al_solicitante(&objetivo, nodo, ancestros_pid)
                {
                    metadata.set_property(
                        nodo.id,
                        "target.object",
                        Some("Spa:String"),
                        Some(serial),
                    );
                    nuevos_redirigidos.push(nodo.id);
                    tracing::info!(
                        sesion = sid,
                        capture_node = nodo.id,
                        capture_app = %nodo.app_name,
                        target_serial = serial,
                        "audio de escritorio redirigido a fuente virtual de app"
                    );
                }
            }
            if let Some(s) = g.sesiones.get_mut(&sid) {
                s.redirigidos.extend(nuevos_redirigidos);
            }
        }
    }

    for (sid, enlace) in nuevos_enlaces {
        if let Some(s) = g.sesiones.get_mut(&sid) {
            s.enlaces.push(enlace);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_solo_cgroups_de_aplicacion() {
        let app = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox@123.scope\n";
        assert_eq!(
            parsear_cgroup_app(app).as_deref(),
            Some("app-firefox@123.scope")
        );

        let sesion = "0::/user.slice/user-1000.slice/session-2.scope\n";
        assert_eq!(parsear_cgroup_app(sesion), None);

        let flatpak = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/flatpak-org.videolan.VLC-999.scope";
        assert_eq!(
            parsear_cgroup_app(flatpak).as_deref(),
            Some("flatpak-org.videolan.VLC-999.scope")
        );
    }

    #[test]
    fn empareja_audio_por_pid_ancestro_cgroup_y_nombre_excluyendo_solicitante() {
        let objetivo = ObjetivoAudio {
            pid: Some(1000),
            cgroup: Some("app-firefox@1.scope".into()),
            binario: Some("firefox".into()),
            app_id: "org.mozilla.firefox".into(),
            app_nombre: "Firefox".into(),
            solicitante_app_id: "vesktop".into(),
            solicitante_pid: Some(2000),
        };
        let captura = InfoNodo {
            pid: Some(2001),
            ..InfoNodo::default()
        };
        assert!(pertenece_al_solicitante(&objetivo, &captura, |_| vec![
            2000
        ]));
        assert!(!pertenece_al_solicitante(&objetivo, &captura, |_| vec![1]));

        let mut nodos_por_pid = HashMap::new();
        nodos_por_pid.insert(
            1000,
            InfoProceso {
                ancestros: vec![500],
                cgroup: Some("app-firefox@1.scope".into()),
                binario: Some("firefox".into()),
            },
        );
        nodos_por_pid.insert(
            1050,
            InfoProceso {
                ancestros: vec![1000, 500],
                cgroup: Some("app-firefox@1.scope".into()),
                binario: Some("firefox".into()),
            },
        );
        nodos_por_pid.insert(
            2000,
            InfoProceso {
                ancestros: vec![500],
                cgroup: Some("app-vesktop@2.scope".into()),
                binario: Some("vesktop".into()),
            },
        );
        let lookup = |pid: u32| nodos_por_pid.get(&pid).cloned().unwrap_or_default();

        let stream_firefox = InfoNodo {
            id: 40,
            media_class: "Stream/Output/Audio".into(),
            node_name: "Firefox".into(),
            app_name: "Firefox".into(),
            pid: Some(1050),
            ..Default::default()
        };
        assert!(coincide_nodo_salida(&objetivo, &stream_firefox, &lookup));

        let stream_vesktop = InfoNodo {
            id: 41,
            media_class: "Stream/Output/Audio".into(),
            node_name: "Chromium".into(),
            app_name: "vesktop".into(),
            pid: Some(2000),
            ..Default::default()
        };
        assert!(!coincide_nodo_salida(&objetivo, &stream_vesktop, &lookup));

        let stream_sin_pid_firefox = InfoNodo {
            id: 42,
            media_class: "Stream/Output/Audio".into(),
            app_id: "org.mozilla.firefox".into(),
            ..Default::default()
        };
        assert!(coincide_nodo_salida(
            &objetivo,
            &stream_sin_pid_firefox,
            &lookup
        ));
    }

    #[test]
    fn redirige_solo_captura_de_escritorio_y_nunca_microfono_ni_vumetro() {
        let nombre_propio = "bookos-audio-compartido-1";
        let mut nodos = HashMap::new();
        let mut puertos = HashMap::new();
        let mut enlaces = HashMap::new();

        nodos.insert(
            10,
            InfoNodo {
                id: 10,
                media_class: "Audio/Sink".into(),
                node_name: "alsa_output.pci.stereo".into(),
                ..Default::default()
            },
        );
        puertos.insert(
            100,
            InfoPuerto {
                id: 100,
                node_id: 10,
                direction: "out".into(),
                channel: "FL".into(),
                monitor: true,
            },
        );

        let captura_sink = InfoNodo {
            id: 20,
            media_class: "Stream/Input/Audio".into(),
            node_name: "Chromium input".into(),
            process_binary: "vesktop".into(),
            capture_sink: true,
            ..Default::default()
        };
        assert!(es_bucle_escritorio_redirigible(
            &captura_sink,
            &enlaces,
            &puertos,
            &nodos,
            nombre_propio
        ));

        let captura_enlazada_monitor = InfoNodo {
            id: 21,
            media_class: "Stream/Input/Audio".into(),
            node_name: "discord-capture".into(),
            ..Default::default()
        };
        enlaces.insert(
            500,
            InfoEnlace {
                out_node: 10,
                out_port: 100,
                in_node: 21,
                in_port: 200,
            },
        );
        assert!(es_bucle_escritorio_redirigible(
            &captura_enlazada_monitor,
            &enlaces,
            &puertos,
            &nodos,
            nombre_propio
        ));

        let microfono = InfoNodo {
            id: 22,
            media_class: "Stream/Input/Audio".into(),
            node_name: "WEBRTC VoiceEngine".into(),
            ..Default::default()
        };
        assert!(!es_bucle_escritorio_redirigible(
            &microfono,
            &enlaces,
            &puertos,
            &nodos,
            nombre_propio
        ));

        let vumetro = InfoNodo {
            id: 23,
            media_class: "Stream/Input/Audio".into(),
            node_name: "Peak detect".into(),
            capture_sink: true,
            stream_monitor: true,
            ..Default::default()
        };
        assert!(!es_bucle_escritorio_redirigible(
            &vumetro,
            &enlaces,
            &puertos,
            &nodos,
            nombre_propio
        ));
    }

    #[test]
    fn empareja_puertos_estereo_y_mono() {
        let out_fl = InfoPuerto {
            id: 1,
            node_id: 10,
            direction: "out".into(),
            channel: "FL".into(),
            monitor: false,
        };
        let out_fr = InfoPuerto {
            id: 2,
            node_id: 10,
            direction: "out".into(),
            channel: "FR".into(),
            monitor: false,
        };
        let in_fl = InfoPuerto {
            id: 3,
            node_id: 20,
            direction: "in".into(),
            channel: "FL".into(),
            monitor: false,
        };
        let in_fr = InfoPuerto {
            id: 4,
            node_id: 20,
            direction: "in".into(),
            channel: "FR".into(),
            monitor: false,
        };
        assert_eq!(
            emparejar_puertos(&[&out_fl, &out_fr], &[&in_fl, &in_fr]),
            vec![(1, 3), (2, 4)]
        );

        let out_mono = InfoPuerto {
            id: 5,
            node_id: 11,
            direction: "out".into(),
            channel: "MONO".into(),
            monitor: false,
        };
        assert_eq!(
            emparejar_puertos(&[&out_mono], &[&in_fl, &in_fr]),
            vec![(5, 3), (5, 4)]
        );
    }
}

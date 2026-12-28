//! Atajos que atiende el compositor antes que nadie.
//!
//! Hasta ahora `input.rs` reenviaba **todas** las teclas al cliente con foco.
//! Eso deja la sesión en un callejón sin salida: sin cambio de TTY no se puede
//! volver a un terminal de texto ni a la sesión de KDE, y sin forma de lanzar
//! nada, cerrar la última ventana te deja delante de un escritorio que no
//! responde. Las dos cosas se arreglan aquí, en el único sitio que ve las
//! teclas antes de que salgan hacia un cliente.
//!
//! Criterio de qué entra: solo lo que **no se puede hacer de otra manera** una
//! vez el compositor tiene el KMS. El resto de atajos son cosa del escritorio y
//! llegarán con la configuración, no cableados en el compositor.

use smithay::desktop::Window;
use smithay::input::keyboard::{KeysymHandle, ModifiersState, keysyms};
use smithay::utils::{IsAlive, SERIAL_COUNTER};

use crate::state::BookosComp;

/// Terminal que abre Meta+Return si `BOOKOS_TERMINAL` no dice otra cosa: la
/// propia de BookOS, no la de KDE.
const TERMINAL: &str = "bookos-shell";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Accion {
    MenuVentana,
    SiempreEncima,
    /// Ctrl+Alt+F1..F12 — saltar a otro terminal virtual.
    CambiarVt(i32),
    /// Meta+Return — abrir un terminal dentro de la sesión.
    Terminal,
    /// Meta+E — abrir el explorador de archivos de BookOS.
    Explorador,
    /// Meta+Q — cerrar la ventana con foco (petición educada al cliente).
    CerrarVentana,
    /// Meta+Alt+Retroceso — terminar el compositor y devolver el TTY.
    Salir,
    /// Meta+Espacio — abrir o cerrar el launchpad.
    Launchpad,
    /// El buscador de Meta+Espacio: aplicaciones, comandos y estados.
    Buscador,
    Emojis,
    /// Meta+, — historial del portapapeles con fotos y textos.
    Portapapeles,
    /// Meta+Alt+C — coger un color de la pantalla.
    Cuentagotas,
    /// Meta+W — vista general y gestión de escritorios.
    VistaEscritorios,
    /// Meta+F — maximizar la ventana con foco, o devolverla a su sitio.
    Maximizar,
    /// Meta+H — mandar la ventana con foco al dock. Vuelve pulsando su icono.
    Minimizar,
    /// Meta+Alt+B y Meta+Alt+D — alternar si la barra se aparta de las ventanas
    /// o está siempre a la vista.
    AlternarBarra(crate::shell::Barra),
    /// El foco de teclado al panel (y de ahí, con Tab, al dock).
    // añadido en la 0.2.2
    EnfocarPanel,
    /// Meta+Alt+L — encender o apagar el lector de pantalla (Orca).
    // añadido en la 0.2.2
    LectorPantalla,
    /// Impr, o Meta+Mayús+S — abrir la capa de captura de pantalla.
    Captura,
    /// Meta+L — echar la pantalla de bloqueo.
    Bloquear,
    ApagarPantalla,
    Salvapantallas,
    /// El estilo que no está configurado, para probarlo sin editar nada.
    SalvapantallasOtro,
    /// Quitar el bloqueo. La pide el ayudante de PAM cuando la contraseña vale.
    Desbloquear,
    /// Apagar, reiniciar o suspender desde el menú de la pantalla de bloqueo.
    Energia(bookos_shell::bloqueo::Peticion),
    /// Un carácter más en la contraseña del bloqueo.
    BloqueoEscribir(char),
    BloqueoBorrar,
    BloqueoLimpiar,
    BloqueoComprobar,
    BloqueoHuella,
    /// Las teclas de función del portátil: volumen, brillo, touchpad.
    Multimedia(crate::multimedia::Tecla),
    /// Meta+flechas — encajar la ventana con foco, como en KDE: la primera
    /// pulsación la manda a media pantalla y la siguiente, en perpendicular, a
    /// un cuarto. Es la única forma de llegar a un cuarto sin apuntar a una
    /// esquina con el ratón.
    Encajar(crate::ventanas::Direccion),
    /// Alt+Tab abre aplicaciones; Meta+Tab, ventanas con miniaturas. El entero
    /// es el sentido: `-1` con Mayús.
    Conmutar(bookos_shell::conmutador::Modo, i32),
    /// Soltar el modificador: se va a la aplicación elegida.
    ConmutarFin,
    /// Escape con el conmutador abierto: se cierra sin ir a ninguna parte.
    ConmutarCancelar,
    /// Ir a un escritorio concreto: Meta+1..5.
    Escritorio(usize),
    /// Moverse uno a la izquierda o a la derecha: Meta+Ctrl+flechas y el gesto
    /// de cuatro dedos a los lados. Va aparte de [`Accion::Escritorio`] porque
    /// el destino depende de dónde estés, y eso no se sabe al resolver la tecla.
    EscritorioRelativo(i32),
    /// Meta+Ctrl+Mayús+flechas: enviar la ventana con foco al escritorio
    /// vecino sin cambiar la vista.
    MoverEscritorioRelativo(i32),
    /// Meta+Ctrl+D y el gesto de cuatro dedos abajo: apartar todas las ventanas
    /// para ver el escritorio, o devolverlas.
    MostrarEscritorio,
    /// Lo que ha pedido una superficie emergente del shell. Llega por aquí y no
    /// se ejecuta en el sitio porque se decide dentro del filtro de
    /// `kbd.input`, con el estado del compositor ya prestado.
    DelShell(bookos_shell::Accion),
    /// El diálogo del botón de encendido: dormir, bloquear, salir, reiniciar,
    /// apagar.
    DialogoEnergia,
    /// Meta+Z — el menú del logo de BookOS (Acerca de, Ajustes…).
    MenuBookos,
    /// Meta+X — el centro de control del panel.
    CentroControl,
    /// Fn+F4 / XF86Display — selector rápido de proyección.
    Proyeccion,
    /// Meta+Alt+F — poner o quitar el panel de diagnóstico de fotogramas.
    Diagnostico,
    /// Meta+Ctrl+Mayús+B — rehacer la pantalla y, repetido, reiniciar la GPU. El
    /// mismo atajo que Windows, que es donde se aprende.
    // añadido en la 0.2.4
    ReiniciarGraficos,
    /// Abrir la isla de actividades si está compacta, o recogerla. No tiene
    /// atajo propio: llega desde un remapeo de `teclas.conf`.
    Actividades,
    /// Meta+Alt+A, o una tecla remapeada, activa la escucha del asistente.
    /// El proceso mantiene fuera del compositor el audio y la inferencia.
    Asistente,
    /// El comando de un remapeo de `teclas.conf`.
    Lanzar(String),
}

/// El conmutador de aplicaciones: `Alt+Tab` y `Meta+Tab`, con Mayús al revés.
///
/// Está aparte de [`resolver`] para poder probarlo: `resolver` necesita un
/// `KeysymHandle`, que envuelve el estado de xkb y no se construye en un test.
/// Sin esto, "el atajo no responde" y "la tecla no llega al compositor" son
/// indistinguibles desde fuera — y anidado dentro de Plasma pasa lo segundo, que
/// es lo que hay que poder descartar.
// 0.1.0
fn conmutador_de(sym: u32, modifiers: &ModifiersState) -> Option<Accion> {
    if !matches!(sym, keysyms::KEY_Tab | keysyms::KEY_ISO_Left_Tab) {
        return None;
    }
    // Con Ctrl no: `Ctrl+Alt+Tab` es de otra cosa en varios escritorios y no
    // conviene pisarlo.
    if modifiers.ctrl || modifiers.alt == modifiers.logo {
        return None;
    }
    // Con Mayús se recorre al revés, como en todas partes. Se mira el
    // modificador y no el keysym porque xkb ya convierte el tabulador en
    // `ISO_Left_Tab` al entrar Mayús, y los dos llegan aquí.
    let modo = if modifiers.alt {
        bookos_shell::conmutador::Modo::Aplicaciones
    } else {
        bookos_shell::conmutador::Modo::Ventanas
    };
    Some(Accion::Conmutar(modo, if modifiers.shift { -1 } else { 1 }))
}

/// Teclas que el firmware puede usar para el selector de pantallas.
///
/// La mayoría de portátiles emite `KEY_SWITCHVIDEOMODE` (227), que XKB
/// convierte en `XF86Display`. Otros emiten el más reciente
/// `KEY_DISPLAYTOGGLE` (431). Miramos también el código físico XKB (evdev + 8)
/// porque un mapa de teclado sin las reglas `inet` deja ambos como `NoSymbol`.
// 0.1.0
fn es_tecla_de_pantalla(sym: u32, codigo_xkb: u32) -> bool {
    const XF86_DISPLAY_TOGGLE: u32 = 0x1008_11AF;
    const SWITCH_VIDEO_MODE_XKB: u32 = 227 + 8;
    const DISPLAY_TOGGLE_XKB: u32 = 431 + 8;

    matches!(sym, keysyms::KEY_XF86Display | XF86_DISPLAY_TOGGLE)
        || matches!(codigo_xkb, SWITCH_VIDEO_MODE_XKB | DISPLAY_TOGGLE_XKB)
}

/// Reconoce teclas dedicadas de ajustes (`Fn+F1` / `XF86Launch1` y `XF86Tools`).
// añadido en la 0.2.3
fn es_tecla_de_ajustes(sym: u32, codigo_xkb: u32) -> bool {
    const XF86_LAUNCH1: u32 = 0x1008_FF41;
    const XF86_TOOLS: u32 = 0x1008_FF81;
    const PROG1_XKB: u32 = 148 + 8;
    const CONFIG_XKB: u32 = 171 + 8;

    matches!(sym, XF86_LAUNCH1 | XF86_TOOLS) || matches!(codigo_xkb, PROG1_XKB | CONFIG_XKB)
}

/// Abre el conmutador o avanza en él.
///
/// Alt toma la ventana más reciente de cada aplicación; Meta conserva todas
/// las ventanas. Por eso dos terminales no hacen nada con Alt —solo hay una
/// aplicación—, pero aparecen separadas y con título propio en Meta.
///
/// Solo entran las ventanas **de este escritorio**: las de los demás están
/// desmapeadas, y saltar a una cambiaría de escritorio sin avisar, que no es lo
/// que espera quien abre cualquiera de los dos selectores.
// 0.1.0
// modified 0.1.1 -- una celda por grupo, sin menús X11 ni ventanas minimizándose
fn conmutar(state: &mut BookosComp, modo: bookos_shell::conmutador::Modo, sentido: i32) {
    // La vista de escritorios y el launchpad son modales a pantalla completa:
    // abrir el conmutador encima dejaba dos selectores a la vez o cambiaba de
    // ventana detrás del launchpad.
    if state
        .shell
        .as_ref()
        .is_some_and(|s| s.vista_escritorios_abierta() || s.emergente_tapa_la_pantalla())
    {
        return;
    }
    // añadido en la 0.2.0 -- la exposición de tres dedos que está volviendo
    // lleva una acción pendiente que se resuelve al reposar el muelle. Si
    // entonces se abre otro selector, esa acción leía la celda elegida del
    // nuevo y llevaba a una app distinta de la que se eligió en la exposición.
    // Se resuelve ya, con su propio selector, antes de sustituirlo.
    if let Some(pendiente) = state.conmutador_salida.take() {
        state.conmutador_pegado = false;
        state.conmutador_entrada = None;
        ejecutar(state, pendiente);
    }
    if state.shell.as_ref().is_some_and(|s| s.hay_conmutador()) {
        if state.conmutador_modo != Some(modo) {
            // Sin esto la exposición seguía "pegada" y soltar Alt no cerraba
            // el selector nuevo.
            state.conmutador_pegado = false;
            state.conmutador_entrada = None;
            state.exposicion_gesto = None;
            state.exposicion_salida_escritorio = None;
            state.exposicion_escritorio_sujeto = false;
            state.arrastre_exposicion = None;
            state.exposicion_desplazamiento_x.fijar(0.0);
            state.conmutador_destinos.clear();
            state.conmutador_modo = None;
            if let Some(shell) = state.shell.as_mut() {
                shell.cancelar_conmutador();
            }
        } else {
            if let Some(shell) = state.shell.as_mut() {
                shell.conmutador_mover(sentido);
            }
            state.needs_redraw = true;
            return;
        }
    }

    let ventanas: Vec<Window> = state
        .space
        .elements()
        .filter(|w| w.alive() && !w.x11_surface().is_some_and(|x| x.is_override_redirect()))
        .filter(|w| !state.minimizando.iter().any(|(m, _)| m == *w))
        .filter(|w| !crate::escritorios::saliendo(state, w))
        .cloned()
        .collect();
    let sellos: Vec<_> = ventanas.iter().map(crate::ventanas::enfocada_en).collect();
    let app_ids: Vec<_> = ventanas
        .iter()
        .map(|w| crate::handlers::app_id(w).unwrap_or_default())
        .collect();
    let maximo = match modo {
        bookos_shell::conmutador::Modo::Aplicaciones => bookos_shell::conmutador::MAXIMO,
        bookos_shell::conmutador::Modo::Ventanas => usize::MAX,
    };
    let mut orden = Vec::new();
    for i in crate::conmutador::orden(&sellos, usize::MAX) {
        if !orden
            .iter()
            .any(|j: &usize| crate::multitarea::misma_unidad(state, &ventanas[i], &ventanas[*j]))
        {
            orden.push(i);
        }
    }
    orden.truncate(maximo);

    let entradas: Vec<_> = orden
        .iter()
        .map(|i| {
            let window = &ventanas[*i];
            let app_id = &app_ids[*i];
            // El título también en Alt: es lo único que distingue dos ventanas
            // de la misma aplicación, que ahora tienen celda propia.
            let titulo = crate::handlers::titulo(window).unwrap_or_default();
            bookos_shell::entrada_de_ventana(app_id, &titulo)
        })
        .collect();
    state.conmutador_destinos = orden.iter().map(|i| ventanas[*i].clone()).collect();

    let abierto = state
        .shell
        .as_mut()
        .is_some_and(|s| s.abrir_conmutador(modo, entradas));
    if !abierto {
        // Nunca en silencio: que este atajo fallara sin decir nada es lo que
        // hizo que diagnosticarlo costara una tarde.
        tracing::info!(
            ventanas = ventanas.len(),
            celdas = orden.len(),
            hay_shell = state.shell.is_some(),
            "el conmutador no se abre"
        );
        state.conmutador_destinos.clear();
        state.conmutador_modo = None;
        return;
    }
    state.conmutador_modo = Some(modo);
    // El modelo nace señalando la ventana actual (índice 0); esta primera
    // pulsación aplica el mismo paso que las repeticiones. Hacia atrás cae así
    // directamente en la última celda.
    if let Some(shell) = state.shell.as_mut() {
        shell.conmutador_mover(sentido);
    }
    tracing::debug!(celdas = orden.len(), "conmutador abierto");
    state.needs_redraw = true;
}

/// Cierra la exposición de tres dedos con el viaje de vuelta y deja la acción
/// para cuando las ventanas han llegado. `true` si se encarga ella.
///
/// Solo la exposición: Alt+Tab se resuelve al soltar la tecla y esperar 260 ms
/// para cambiar de ventana se notaría como retraso, no como animación.
// 0.1.1
fn salir_de_la_exposicion(state: &mut BookosComp, accion: &Accion) -> bool {
    // Ya saliendo, una segunda orden —Esc con el gesto, un clic— no hace nada:
    // el temporizador ya va a resolver la primera.
    if state.conmutador_salida.is_some() {
        return true;
    }
    if !state.conmutador_pegado
        || state.conmutador_modo != Some(bookos_shell::conmutador::Modo::Ventanas)
        || bookos_shell::tema::efectos_reducidos()
        || !state.shell.as_ref().is_some_and(|s| s.hay_conmutador())
    {
        return false;
    }
    // modificado en la 0.2.0 -- conserva el impulso si se cierra a mitad de la entrada.
    state.exposicion_gesto = None;
    state.conmutador_salida = Some(accion.clone());
    state
        .conmutador_entrada
        .get_or_insert_with(|| bookos_shell::tema::Muelle::nuevo(1.0, bookos_shell::tema::M_SUAVE))
        .ir_a(0.0);
    // añadido en la 0.2.0 -- la elegida sube al frente ya, no al reposar: si no,
    // la vuelta la pintaba en el orden de la rejilla y al llegar saltaba encima
    // de golpe. `conmutar_fin` la vuelve a enfocar al final, sin efecto visible.
    if matches!(accion, Accion::ConmutarFin)
        && let Some(window) = state
            .shell
            .as_ref()
            .and_then(|s| s.conmutador_elegida())
            .and_then(|i| state.conmutador_destinos.get(i).cloned())
        && window.alive()
    {
        state.enfocar(&window);
    }
    state.needs_redraw = true;
    true
}

/// La celda bajo el puntero. Abriéndose, mira lo que se ve y no la rejilla
/// final: con la mano a medias, pulsar la Konsole en (900, 300) subía la
/// calculadora, porque ahí es donde la calculadora iba a acabar.
// añadido en la 0.2.0
pub(crate) fn celda_bajo(state: &BookosComp, x: f64, y: f64) -> Option<usize> {
    let shell = state.shell.as_ref()?;
    let entrada = state
        .conmutador_entrada
        .as_ref()
        .map_or(1.0, |m| m.valor().clamp(0.0, 1.0) as f64);
    let desplazamiento_x = f64::from(state.exposicion_desplazamiento_x.valor());
    let salida_esc = state
        .exposicion_salida_escritorio
        .as_ref()
        .map_or(0.0, |m| m.valor().clamp(0.0, 1.0) as f64);
    // El final del muelle ya coincide con la rejilla a la vista, y solo esta
    // sabe de la celda completa, con su nombre debajo de la miniatura.
    if (entrada >= 0.98 && desplazamiento_x.abs() <= 0.001 && salida_esc <= 0.001)
        || state.conmutador_modo != Some(bookos_shell::conmutador::Modo::Ventanas)
    {
        return shell.conmutador_en(x, y);
    }
    let origen = state
        .salida_del_puntero()
        .and_then(|o| state.space.output_geometry(o))
        .map(|g| g.loc)
        .unwrap_or_default();
    let punto = smithay::utils::Point::<f64, smithay::utils::Logical>::from((x - f64::from(origen.x), y - f64::from(origen.y)));
    // En este orden se pinta: la primera que contiene el punto es la de delante.
    state
        .conmutador_destinos
        .iter()
        .zip(shell.conmutador_miniaturas())
        .position(|(w, hueco)| {
            crate::conmutador::hueco_pintado_vivo(
                state.space.element_geometry(w),
                hueco,
                origen,
                entrada,
                desplazamiento_x,
                salida_esc,
            )
            .to_f64()
            .contains(punto)
        })
}

/// Se ha soltado el modificador: a la ventana elegida.
// 0.1.0
fn conmutar_fin(state: &mut BookosComp) {
    state.conmutador_pegado = false;
    state.arrastre_exposicion = None;
    let elegida = state.shell.as_mut().and_then(|s| s.cerrar_conmutador());
    let destinos = std::mem::take(&mut state.conmutador_destinos);
    state.conmutador_modo = None;
    // Repintar pase lo que pase: la tarjeta ya no está y alguien tiene que
    // borrarla de la pantalla, se haya elegido algo o no.
    state.needs_redraw = true;
    let Some(window) = elegida.and_then(|i| destinos.get(i).cloned()) else {
        return;
    };
    // La ventana pudo cerrarse con el conmutador abierto: el `Window` clonado
    // sigue vivo aquí aunque su cliente se haya ido, así que enfocarlo sin
    // comprobarlo daría el foco a un fantasma. Antes esto no hacía falta porque
    // se rebuscaba en el `Space`, que ya solo tiene ventanas vivas.
    if !window.alive() {
        tracing::warn!("la ventana elegida se cerró mientras se elegía");
        return;
    }
    state.enfocar(&window);
}

/// Decide si una tecla es un atajo del compositor.
///
/// Se llama **solo con la pulsación**, no con la suelta: interceptar también la
/// suelta dejaría al cliente con la tecla marcada como pulsada para siempre.
// 0.1.0
// modified 0.1.1 -- atajos de salvapantallas, apagar pantalla, emojis (Meta+.) y cuentagotas (Meta+Alt+C)
pub fn resolver(
    modifiers: &ModifiersState,
    handle: &KeysymHandle<'_>,
    codigo_xkb: u32,
) -> Option<Accion> {
    let sym = handle.modified_sym().raw();

    // Ctrl+Alt+Fn. Con la configuración de xkb por defecto la propia capa de
    // teclado ya traduce esa combinación a XF86Switch_VT_n, así que no hay que
    // mirar los modificadores: si llega este keysym, es que la quería.
    const VT1: u32 = keysyms::KEY_XF86Switch_VT_1;
    const VT12: u32 = keysyms::KEY_XF86Switch_VT_12;
    if (VT1..=VT12).contains(&sym) {
        return Some(Accion::CambiarVt((sym - VT1 + 1) as i32));
    }

    // Red de seguridad para distribuciones de teclado que no traen la regla
    // `srvr_ctrl` y por tanto nunca emiten XF86Switch_VT_n. Ahí Ctrl+Alt+F3
    // llega como una F3 normal y hay que reconocerla a mano, mirando el símbolo
    // **sin** modificadores: con Ctrl+Alt aplicados podría no ser ya una F.
    if modifiers.ctrl && modifiers.alt {
        let base = handle.raw_syms().first().map(|s| s.raw()).unwrap_or(sym);
        const F1: u32 = keysyms::KEY_F1;
        const F12: u32 = keysyms::KEY_F12;
        if (F1..=F12).contains(&base) {
            return Some(Accion::CambiarVt((base - F1 + 1) as i32));
        }
        // Ctrl+Alt+T, el atajo de terminal de GNOME y de Plasma. Va aquí y no
        // en el brazo de Meta porque es el gesto que traen los dedos de quien
        // viene de otro escritorio.
        if base == keysyms::KEY_t || base == keysyms::KEY_T {
            return Some(Accion::Terminal);
        }
        if base == keysyms::KEY_Delete {
            return Some(Accion::DelShell(bookos_shell::Accion::CerrarSesion));
        }
    }

    // El botón de encendido y `Meta+Esc`, los dos al mismo diálogo. El segundo
    // existe porque en un sobremesa el botón está en la caja, debajo de la
    // mesa, y porque en un portátil puede que logind se quede la tecla antes
    // de que llegue aquí (`HandlePowerKey`).
    if sym == XF86_ENCENDIDO || (modifiers.logo && sym == keysyms::KEY_Escape) {
        return Some(Accion::DialogoEnergia);
    }
    if es_tecla_de_pantalla(sym, codigo_xkb)
        || handle
            .raw_syms()
            .iter()
            .any(|raw| es_tecla_de_pantalla(raw.raw(), codigo_xkb))
    {
        return Some(Accion::Proyeccion);
    }

    if !modifiers.ctrl
        && !modifiers.alt
        && !modifiers.logo
        && (es_tecla_de_ajustes(sym, codigo_xkb)
            || handle
                .raw_syms()
                .iter()
                .any(|raw| es_tecla_de_ajustes(raw.raw(), codigo_xkb)))
    {
        return Some(Accion::Lanzar("bookos-settings".into()));
    }

    // Las teclas de función no llevan modificador y valen aunque el foco lo
    // tenga una aplicación a pantalla completa: subir el volumen en un vídeo
    // tiene que funcionar sin salir de él.
    if let Some(tecla) = crate::multimedia::resolver(sym) {
        return Some(Accion::Multimedia(tecla));
    }

    // Alt+Tab, el de toda la vida. Estaba solo en Meta+Tab y eso es pedirle al
    // usuario que desaprenda el atajo que usa desde hace veinte años: aquí lo
    // que hay que teclear tiene que ser lo que ya sabe.
    //
    // Con Alt pulsada, xkb entrega el tabulador como ISO_Left_Tab en cuanto
    // entra Mayús, así que se aceptan los dos. Va **antes** que el brazo de
    // Ctrl+Alt para que no lo intercepte el cambio de VT.
    if let Some(accion) = conmutador_de(sym, modifiers) {
        return Some(accion);
    }

    // Meta+Ctrl, para los escritorios: va antes que Meta a secas por lo mismo
    // que Meta+Alt —si no, `Meta+Ctrl+Izquierda` encajaría la ventana a medio
    // lado en vez de cambiar de escritorio—. Son los atajos de KDE.
    if modifiers.logo && modifiers.ctrl {
        match sym {
            keysyms::KEY_Left if modifiers.shift => {
                return Some(Accion::MoverEscritorioRelativo(-1));
            }
            keysyms::KEY_Right if modifiers.shift => {
                return Some(Accion::MoverEscritorioRelativo(1));
            }
            keysyms::KEY_Left => return Some(Accion::EscritorioRelativo(-1)),
            keysyms::KEY_Right => return Some(Accion::EscritorioRelativo(1)),
            keysyms::KEY_d | keysyms::KEY_D => return Some(Accion::MostrarEscritorio),
            keysyms::KEY_b | keysyms::KEY_B if modifiers.shift => {
                return Some(Accion::ReiniciarGraficos);
            }
            _ => {}
        }
    }

    // Impr, en sus varias formas. Va fuera de los brazos de Meta porque no
    // lleva ninguno.
    //
    // Son tres keysyms y no uno porque **Fn no llega hasta aquí**: la resuelve
    // el firmware del teclado, así que `Fn+Impr` puede aparecer como `Print` a
    // secas —lo normal en un portátil donde Impr comparte tecla— o como
    // `Sys_Req`, que es lo que da xkb cuando la combinación lleva Alt. El
    // tercero es el de los terminales 3270 y no cuesta nada.
    //
    // Si en alguna máquina Fn+Impr manda otra cosa, la traza de más abajo lo
    // dice: no hay forma de saberlo desde el código y adivinar no vale.
    if matches!(
        sym,
        keysyms::KEY_Print | keysyms::KEY_Sys_Req | keysyms::KEY_3270_PrintScreen
    ) {
        return Some(Accion::Captura);
    }
    // Las teclas sin nombre imprimible que no ha reclamado nadie: se apuntan a
    // nivel de traza para poder averiguar qué manda una tecla rara —Fn+algo—
    // sin tener que instalar herramientas.
    if sym >= 0xff00 && !modifiers.logo && !modifiers.ctrl && !modifiers.alt {
        tracing::trace!(
            keysym = format_args!("{sym:#06x}"),
            "tecla especial sin atajo"
        );
    }
    // Y Meta+Mayús+S, que es lo que tienen en los dedos los que vienen de
    // Windows o de GNOME. Antes que el brazo de Meta a secas por lo mismo que
    // Meta+Alt: si no, entraría por él y no llegaría aquí.
    // Con Alt también, el salvapantallas en el otro estilo. Va antes que la
    // captura: Meta+Mayús+S entraría también con Alt pulsado.
    if modifiers.logo
        && modifiers.shift
        && modifiers.alt
        && matches!(sym, keysyms::KEY_s | keysyms::KEY_S)
    {
        return Some(Accion::SalvapantallasOtro);
    }
    if modifiers.logo && modifiers.shift && matches!(sym, keysyms::KEY_s | keysyms::KEY_S) {
        return Some(Accion::Captura);
    }

    // Meta+Alt va antes que Meta a secas: si no, `Meta+Alt+D` entraría por el
    // brazo de Meta y no llegaría nunca aquí.
    if modifiers.logo && modifiers.alt {
        // Salida de emergencia. Antes era Ctrl+Alt+Retroceso, pero Ctrl+Retroceso
        // es «borrar la palabra» en cualquier campo y con Alt rozado se cerraba
        // la sesión. Se mira el símbolo sin modificadores por lo mismo que arriba.
        if handle.raw_syms().first().map(|s| s.raw()).unwrap_or(sym) == keysyms::KEY_BackSpace {
            return Some(Accion::Salir);
        }
        match sym {
            keysyms::KEY_o | keysyms::KEY_O => return Some(Accion::ApagarPantalla),
            keysyms::KEY_s | keysyms::KEY_S => return Some(Accion::Salvapantallas),
            keysyms::KEY_a | keysyms::KEY_A => return Some(Accion::Asistente),
            // Meta+Alt y no Meta a secas: con la tecla Meta haciendo de Cmd,
            // Meta+C es «copiar» para quien viene de macOS.
            keysyms::KEY_c | keysyms::KEY_C => return Some(Accion::Cuentagotas),
            keysyms::KEY_t | keysyms::KEY_T => return Some(Accion::SiempreEncima),
            keysyms::KEY_b | keysyms::KEY_B => {
                return Some(Accion::AlternarBarra(crate::shell::Barra::Panel));
            }
            keysyms::KEY_d | keysyms::KEY_D => {
                return Some(Accion::AlternarBarra(crate::shell::Barra::Dock));
            }
            // P de panel, como en Plasma. Sin esto el panel y el dock solo se
            // usaban con el puntero (HIG §11, teclado).
            keysyms::KEY_p | keysyms::KEY_P => return Some(Accion::EnfocarPanel),
            // L de lector. Tiene que estar aquí: si no, Meta+Alt+L cae al
            // brazo de Meta a secas y es Meta+L, que bloquea la pantalla.
            keysyms::KEY_l | keysyms::KEY_L => return Some(Accion::LectorPantalla),
            // F de fotogramas. Va en el brazo de Meta+Alt, así que no le quita
            // nada a Meta+F, que sigue maximizando.
            keysyms::KEY_f | keysyms::KEY_F => return Some(Accion::Diagnostico),
            _ => {}
        }
    }

    if modifiers.alt && !modifiers.logo && !modifiers.ctrl && sym == keysyms::KEY_F3 {
        return Some(Accion::MenuVentana);
    }
    if modifiers.logo {
        match sym {
            keysyms::KEY_Return | keysyms::KEY_KP_Enter => return Some(Accion::Terminal),
            keysyms::KEY_q | keysyms::KEY_Q => return Some(Accion::CerrarVentana),
            // Meta+Espacio abre el **buscador**, que es donde lo tiene KRunner
            // y donde lo busca cualquiera que venga de Plasma o de macOS. El
            // launchpad se quedó con Meta sola, que ya funcionaba: son dos
            // gestos distintos para dos cosas distintas —ver todo lo instalado
            // frente a escribir lo que quieres.
            keysyms::KEY_space => return Some(Accion::Buscador),
            keysyms::KEY_period if !modifiers.alt && !modifiers.ctrl && !modifiers.shift => {
                return Some(Accion::Emojis);
            }
            keysyms::KEY_comma if !modifiers.alt && !modifiers.ctrl && !modifiers.shift => {
                return Some(Accion::Portapapeles);
            }
            keysyms::KEY_z | keysyms::KEY_Z => return Some(Accion::MenuBookos),
            keysyms::KEY_x | keysyms::KEY_X => return Some(Accion::CentroControl),
            keysyms::KEY_e | keysyms::KEY_E => return Some(Accion::Explorador),
            keysyms::KEY_w | keysyms::KEY_W => return Some(Accion::VistaEscritorios),
            keysyms::KEY_f | keysyms::KEY_F => return Some(Accion::Maximizar),
            // H de *hide*, como en macOS: Meta+M es «minimizar» en Windows pero
            // aquí Meta+M ya no está libre en cuanto haya un menú.
            keysyms::KEY_h | keysyms::KEY_H => return Some(Accion::Minimizar),
            keysyms::KEY_l | keysyms::KEY_L => {
                return Some(Accion::DelShell(bookos_shell::Accion::Bloquear));
            }
            // Alternativa deliberada para equipos cuyo firmware se queda Fn
            // antes de crear un evento de teclado. No sustituye Fn+F4: permite
            // abrir el mismo selector con un atajo que siempre llega.
            keysyms::KEY_p | keysyms::KEY_P => return Some(Accion::Proyeccion),
            keysyms::KEY_Left => {
                return Some(Accion::Encajar(crate::ventanas::Direccion::Izquierda));
            }
            keysyms::KEY_Right => {
                return Some(Accion::Encajar(crate::ventanas::Direccion::Derecha));
            }
            keysyms::KEY_Up => return Some(Accion::Encajar(crate::ventanas::Direccion::Arriba)),
            keysyms::KEY_Down => return Some(Accion::Encajar(crate::ventanas::Direccion::Abajo)),
            // Meta+1..5, el atajo directo a cada escritorio. Los keysyms de los
            // dígitos son consecutivos desde KEY_1, así que la cuenta sale sola
            // y no hace falta un brazo por escritorio.
            _ if (keysyms::KEY_1..keysyms::KEY_1 + crate::escritorios::MAXIMO as u32)
                .contains(&sym) =>
            {
                return Some(Accion::Escritorio((sym - keysyms::KEY_1) as usize));
            }
            _ => {}
        }
    }

    None
}

impl Accion {
    /// ¿Es una salida de emergencia? Son las únicas que siguen funcionando con
    /// el bloqueo echado: sin ellas, un fallo del bloqueo deja la máquina
    /// inservible hasta apagarla a lo bruto.
    // 0.1.0
    pub fn es_emergencia(&self) -> bool {
        matches!(
            self,
            Accion::CambiarVt(_) | Accion::Salir | Accion::ReiniciarGraficos
        )
    }
}

pub(crate) fn menu_separador(state: &mut BookosComp, ventana: Window) {
    use bookos_shell::{Accion, OrdenPareja, t};
    let girar = match crate::multitarea::eje_de(state, &ventana) {
        Some(crate::multitarea::Eje::Columnas) => t("Una encima de la otra", "Stack them"),
        Some(crate::multitarea::Eje::Filas) => t("Una al lado de la otra", "Side by side"),
        None => return,
    };
    state.menu_ventana = Some(ventana);
    if let Some(shell) = state.shell.as_mut() {
        shell.menu_ventana(vec![
            (
                t("Partes iguales", "Equal halves").into(),
                Accion::VentanaPareja(OrdenPareja::Iguales),
            ),
            (girar.into(), Accion::VentanaPareja(OrdenPareja::Girar)),
            (
                t("Intercambiar", "Swap").into(),
                Accion::VentanaPareja(OrdenPareja::Intercambiar),
            ),
            (
                t("Separar ventanas", "Separate windows").into(),
                Accion::VentanaSeparar,
            ),
        ]);
    }
    state.needs_redraw = true;
}

/// «Colocar»: los sitios donde puede ir la ventana.
// añadido en la 0.2.4
fn menu_sitios(state: &mut BookosComp, ventana: Window) {
    use bookos_shell::{Accion, SitioVentana};
    state.menu_ventana = Some(ventana);
    if let Some(shell) = state.shell.as_mut() {
        shell.menu_ventana(
            SitioVentana::TODOS
                .map(|s| (s.nombre().to_owned(), Accion::VentanaColocar(s)))
                .into(),
        );
    }
    state.needs_redraw = true;
}

/// Pone la ventana en `zona` y pregunta con cuál comparte la pantalla. Solo se
/// pregunta si hay más de una posible: con una, la respuesta es obvia.
// añadido en la 0.2.4
pub(crate) fn elegir_companera(
    state: &mut BookosComp,
    ventana: Window,
    zona: crate::ventanas::Zona,
) {
    use bookos_shell::t;
    let ventana = crate::multitarea::raiz(state, &ventana);
    // Con pareja, su compañera vuelve a contar: se puede elegir la misma.
    crate::multitarea::separar(state, &ventana);
    let candidatas = crate::multitarea::candidatas(state, &ventana);
    if candidatas.len() < 2 {
        crate::multitarea::emparejar_con(state, &ventana, zona, candidatas.first().cloned());
        return;
    }
    let opciones = candidatas
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let titulo =
                crate::handlers::titulo(w).unwrap_or_else(|| t("Aplicación", "Application").into());
            (
                format!("{} «{titulo}»", t("Junto a", "Next to")),
                bookos_shell::Accion::VentanaCompanera(i),
            )
        })
        .collect();
    state.menu_ventana = Some(ventana);
    state.menu_companeras = Some((zona, candidatas));
    if let Some(shell) = state.shell.as_mut() {
        shell.menu_ventana(opciones);
    }
    state.needs_redraw = true;
}

// 0.1.0
// modified 0.1.1 -- opciones para unir, separar y cambiar la disposición de grupos
pub fn menu_ventana(state: &mut BookosComp, window: Window) {
    use bookos_shell::t;
    crate::escritorios::terminar_todos(state);
    let salida = crate::escritorios::salida_de(state, &window);
    let mut opciones = vec![
        (
            t("Colocar…", "Place…").into(),
            bookos_shell::Accion::VentanaSitios,
        ),
        (
            if crate::ventanas::siempre_encima(&window) {
                t("Dejar de mantener encima", "Remove from top")
            } else {
                t("Siempre encima", "Always on top")
            }
            .into(),
            bookos_shell::Accion::VentanaEncima,
        ),
    ];
    for (n, nombre) in state.escritorios.nombres().iter().enumerate() {
        if salida
            .as_ref()
            .is_some_and(|s| state.escritorios.activo_en(s) == n)
        {
            continue;
        }
        opciones.push((
            format!("{} {nombre}", t("Mover a", "Move to")),
            bookos_shell::Accion::VentanaEscritorio(n),
        ));
    }
    for output in state.space.outputs() {
        let nombre = output.name();
        if salida.as_ref() == Some(&nombre) {
            continue;
        }
        let visible =
            crate::pantallas::nombre_visible(&nombre, &output.physical_properties().model);
        opciones.push((
            format!("{} {visible}", t("Mover a", "Move to")),
            bookos_shell::Accion::VentanaMonitor(nombre),
        ));
    }
    if crate::multitarea::agrupada(state, &window) {
        opciones.push((
            t("Ver como pestañas", "Show as tabs").into(),
            bookos_shell::Accion::VentanaDisposicion(true),
        ));
        if crate::multitarea::admite_dos_paneles(state, &window) {
            opciones.push((
                t("Ver lado a lado", "Show side by side").into(),
                bookos_shell::Accion::VentanaDisposicion(false),
            ));
        }
        opciones.push((
            t("Separar grupo", "Ungroup").into(),
            bookos_shell::Accion::VentanaSeparar,
        ));
    }
    state.menu_ventana_companera = crate::multitarea::candidata(state, &window);
    if let Some(otra) = state.menu_ventana_companera.as_ref() {
        let titulo =
            crate::handlers::titulo(otra).unwrap_or_else(|| t("otra aplicación", "other app").into());
        opciones.push((
            if t("es", "en") == "es" {
                format!("Unir lado a lado con «{titulo}»")
            } else {
                format!("Split side by side with “{titulo}”")
            },
            bookos_shell::Accion::VentanaUnir(false),
        ));
        opciones.push((
            if t("es", "en") == "es" {
                format!("Unir en pestañas con «{titulo}»")
            } else {
                format!("Group as tabs with “{titulo}”")
            },
            bookos_shell::Accion::VentanaUnir(true),
        ));
    }
    state.menu_ventana = Some(window);
    if let Some(shell) = state.shell.as_mut() {
        shell.menu_ventana(opciones);
    }
    state.needs_redraw = true;
}

// 0.1.0
// modified 0.1.1 -- emojis, cuentagotas, salvapantallas y apagar pantalla; salir de la exposición con Esc
pub fn ejecutar(state: &mut BookosComp, accion: Accion) {
    match accion {
        Accion::MenuVentana => {
            if let Some(window) = state.ventana_con_foco() {
                menu_ventana(state, window);
            }
        }
        Accion::SiempreEncima => {
            if let Some(window) = state.ventana_con_foco() {
                state.alternar_encima(&window);
            }
        }
        Accion::CambiarVt(vt) => cambiar_vt(state, vt),
        Accion::Terminal => {
            let cmd = std::env::var("BOOKOS_TERMINAL").unwrap_or_else(|_| TERMINAL.to_string());
            lanzar(state, &cmd);
        }
        Accion::Explorador => lanzar(state, "bookos-explorer"),
        Accion::CerrarVentana => cerrar_ventana(state),
        Accion::Salir => {
            // Dos veces en menos de dos segundos. Una sola cerraba la sesión
            // entera sin preguntar, y en un portátil Ctrl y Alt van pegados:
            // al borrar con Ctrl+Retroceso se rozaba Alt y adiós a todo lo
            // abierto. Sigue sin diálogo a propósito: es la salida de
            // emergencia y tiene que funcionar aunque el shell no responda.
            const VENTANA: std::time::Duration = std::time::Duration::from_secs(2);
            if state.salida_armada.is_some_and(|t| t.elapsed() < VENTANA) {
                tracing::info!("salida pedida con Meta+Alt+Retroceso");
                state.loop_signal.stop();
                return;
            }
            state.salida_armada = Some(std::time::Instant::now());
            crate::notificaciones::mostrar_osd(
                state,
                "salir",
                None,
                Some(
                    bookos_shell::t(
                        "Pulsa otra vez para cerrar la sesión",
                        "Press again to end the session",
                    )
                    .into(),
                ),
            );
            state.needs_redraw = true;
        }
        Accion::Escritorio(n) => crate::escritorios::cambiar_aqui(state, n),
        Accion::EscritorioRelativo(pasos) => {
            let destino = crate::escritorios::destino(
                crate::escritorios::activo_aqui(state),
                pasos,
                state.escritorios.cuantos(),
            );
            crate::escritorios::cambiar_aqui(state, destino);
        }
        Accion::MoverEscritorioRelativo(pasos) => {
            let Some(window) = state.ventana_con_foco() else {
                return;
            };
            let Some(salida) = crate::escritorios::salida_de(state, &window) else {
                return;
            };
            let destino = crate::escritorios::destino(
                state.escritorios.activo_en(&salida),
                pasos,
                state.escritorios.cuantos(),
            );
            crate::escritorios::mover_ventana(state, &window, destino);
        }
        Accion::MostrarEscritorio => crate::escritorios::alternar_despejado(state),
        Accion::Launchpad => {
            if let Some(shell) = state.shell.as_mut() {
                shell.alternar_launchpad();
            }
            state.needs_redraw = true;
        }
        Accion::Buscador => {
            if let Some(shell) = state.shell.as_mut() {
                shell.alternar_buscador();
            }
            state.needs_redraw = true;
        }
        Accion::Emojis => crate::emojis::alternar(state),
        Accion::Portapapeles => crate::portapapeles::alternar(state),
        Accion::Cuentagotas => crate::cuentagotas::alternar(state),
        Accion::VistaEscritorios => alternar_vista_escritorios(state),
        Accion::EnfocarPanel => {
            if state.shell.as_mut().is_some_and(|s| s.enfocar_panel()) {
                state.needs_redraw = true;
            }
        }
        Accion::LectorPantalla => alternar_lector(state),
        Accion::AlternarBarra(cual) => {
            let modo = state.shell.as_mut().map(|s| s.alternar_visibilidad(cual));
            if let Some(modo) = modo {
                tracing::info!(?cual, ?modo, "visibilidad de la barra");
                let clave = match cual {
                    crate::shell::Barra::Panel => "panel_esquiva",
                    crate::shell::Barra::Dock => "dock_esquiva",
                };
                let esquiva = modo == crate::shell::Visibilidad::Esquivando;
                if let Err(err) = bookos_shell::guardar_esquiva(clave, esquiva) {
                    tracing::warn!("no se pudo guardar la visibilidad de la barra: {err}");
                }
                // Al pasar a esquivar, el área útil crece; al volver a fija,
                // mengua. Las ventanas encajadas hay que recolocarlas o se
                // quedan con el hueco del panel de más o de menos.
                state.recolocar_encajadas();
                state.revisar_barras();
                state.needs_redraw = true;
            }
        }
        Accion::Captura => {
            // Pulsar otra vez con la capa abierta la cierra, como cualquier
            // otro conmutador del escritorio.
            let abierta = state.shell.as_ref().is_some_and(|s| s.hay_captura());
            if abierta {
                if let Some(shell) = state.shell.as_mut() {
                    shell.cerrar_captura();
                }
                crate::input::cursor_de_captura(state);
            } else {
                // Una VM suele tener el puntero bloqueado y el cursor del
                // compositor oculto. La captura es una capa modal del sistema:
                // antes de enseñarla se retira el foco de puntero al cliente.
                // Smithay libera con ello el constraint y recupera el cursor
                // normal, para poder ver y mover el selector de la captura.
                liberar_puntero_para_capa(state);
                if let Some(shell) = state.shell.as_mut() {
                    shell.abrir_captura();
                }
                crate::input::cursor_de_captura(state);
            }
            state.needs_redraw = true;
        }
        Accion::Bloquear => bloquear(state),
        Accion::ApagarPantalla => crate::salvapantallas::apagar_pantalla(state),
        Accion::Salvapantallas | Accion::SalvapantallasOtro => {
            if !crate::salvapantallas::retirar(state) {
                let estilo = state.salvapantallas.estilo;
                let estilo = if matches!(accion, Accion::SalvapantallasOtro) {
                    estilo.otro()
                } else {
                    estilo
                };
                crate::salvapantallas::activar(state, crate::salvapantallas::Origen::Atajo, estilo);
            }
        }
        Accion::DialogoEnergia => alternar_dialogo_energia(state),
        Accion::MenuBookos => alternar_tarjeta_del_panel(state, "menu", "menu"),
        Accion::CentroControl => alternar_tarjeta_del_panel(state, "centro", "control"),
        Accion::Diagnostico => diagnostico(state),
        Accion::ReiniciarGraficos => crate::vigia::reiniciar_graficos(state),
        Accion::Actividades => {
            if state.shell.as_mut().is_some_and(|s| s.alternar_actividad()) {
                state.needs_redraw = true;
            } else {
                tracing::info!("no hay actividad publicada que abrir");
            }
        }
        // modificado en la 0.2.0 -- arma pulsar para hablar
        // modificado en la 0.2.4 -- sin Zenith instalado no hace nada
        Accion::Asistente => {
            if !bookos_shell::hay_zenith() {
                tracing::info!("el asistente no está instalado");
                return;
            }
            lanzar(state, "bookos-assistant --toggle");
            state.asistente_armado = true;
        }
        Accion::Lanzar(cmd) => lanzar(state, &cmd),
        Accion::Proyeccion => {
            let conectadas = state.pantallas.compartido.salidas().len();
            tracing::info!(conectadas, "selector de proyección abierto");
            if let Some(shell) = state.shell.as_mut() {
                shell.alternar_proyeccion(conectadas);
            }
            state.needs_redraw = true;
        }
        Accion::Desbloquear => {
            state.bloqueo_generacion = state.bloqueo_generacion.wrapping_add(1);
            cancelar_medios_bloqueo(state);
            marcar_bloqueo_sesion(false);
            crate::backend::cancelar_suspension_inactividad(state);
            // Antes de soltarlo, no después: `Default::default()` reemplaza
            // el `String` entero y lo que había se limita a quedar libre, sin
            // que nadie lo haya puesto a cero.
            state.bloqueo.olvidar_escrito();
            state.bloqueo = Default::default();
            let aviso = state.shell.as_mut().and_then(|shell| shell.desbloquear());
            crate::multimedia::sonar_interfaz(state, "screen-unlock");
            state.last_input = Some(std::time::Instant::now());
            crate::backend::programar_bloqueo_inactividad(state);
            crate::salvapantallas::retirar(state);
            crate::backend::despertar_dpms(state);
            state.needs_redraw = true;
            if let Some(id) = aviso {
                crate::notificaciones::invocar(state, id, "default");
            }
        }
        Accion::BloqueoEscribir(c) => {
            // Mientras se comprueba no se admite nada más: el campo está en
            // "comprobando" y aceptar teclas ahí deja escrito lo que se teclee
            // encima del intento anterior.
            if state.bloqueo.comprobando.is_none() {
                state.bloqueo.fallo = false;
                state.bloqueo.push_secreto(c);
                refrescar_bloqueo(state);
            }
        }
        Accion::BloqueoBorrar => {
            if state.bloqueo.comprobando.is_none() {
                state.bloqueo.fallo = false;
                state.bloqueo.borrar_ultimo();
                refrescar_bloqueo(state);
            }
        }
        Accion::BloqueoLimpiar => {
            if state.bloqueo.comprobando.is_none() {
                state.bloqueo.olvidar_escrito();
                state.bloqueo.fallo = false;
                refrescar_bloqueo(state);
            }
        }
        Accion::BloqueoComprobar => comprobar_bloqueo(state),
        Accion::BloqueoHuella => {
            if state.bloqueo.huella.is_none() {
                state.bloqueo.huella_sin_lector = false;
            }
            comprobar_huella(state);
        }
        Accion::Multimedia(tecla) => {
            if matches!(tecla, crate::multimedia::Tecla::Volumen(_)) {
                crate::multimedia::retener_chasquido(state);
            }
            crate::multimedia::ejecutar(state, tecla);
            crate::multimedia::repetir_al_mantener(state, tecla);
        }
        Accion::Maximizar => {
            if let Some(window) = state.ventana_con_foco() {
                state.alternar_maximizada(&window);
            }
        }
        // Con `-i` para ignorar inhibidores, igual que el menú del panel: desde
        // la pantalla de bloqueo no hay forma de contestarle a un diálogo de
        // «hay una aplicación que impide apagar».
        Accion::Energia(peticion) => {
            use crate::arranque::MotivoSalida;
            use bookos_shell::bloqueo::Peticion;
            match peticion {
                Peticion::CerrarSesion => {
                    crate::arranque::solicitar_salida(state, MotivoSalida::CerrarSesion);
                }
                Peticion::Apagar => {
                    crate::arranque::solicitar_salida(state, MotivoSalida::Apagar);
                }
                Peticion::Reiniciar => {
                    crate::arranque::solicitar_salida(state, MotivoSalida::Reiniciar);
                }
                Peticion::Suspender => {
                    let _ = preparar_para_dormir(state);
                    lanzar(state, "systemctl suspend");
                }
                Peticion::Hibernar => {
                    let _ = preparar_para_dormir(state);
                    lanzar(state, "systemctl hibernate");
                }
                // Sin solicitar_salida: la sesión sigue viva en su terminal.
                // El bloqueo ya está puesto y se mantiene al volver.
                Peticion::CambiarUsuario => lanzar(state, "bookos-cambiar-usuario"),
            }
        }
        Accion::Minimizar => {
            if let Some(window) = state.ventana_con_foco() {
                crate::ventanas::minimizar(state, window);
            }
        }
        Accion::Encajar(hacia) => {
            if let Some(window) = state.ventana_con_foco() {
                let actual = crate::ventanas::zona_de(&window);
                match crate::ventanas::empujar(actual, hacia) {
                    Some(zona) => state.encajar(&window, zona),
                    None => state.desencajar(&window),
                }
            }
        }
        Accion::Conmutar(modo, sentido) => conmutar(state, modo, sentido),
        Accion::ConmutarFin | Accion::ConmutarCancelar
            if salir_de_la_exposicion(state, &accion) => {}
        Accion::ConmutarFin => conmutar_fin(state),
        Accion::ConmutarCancelar => {
            state.conmutador_destinos.clear();
            state.conmutador_modo = None;
            state.conmutador_pegado = false;
            state.exposicion_salida_escritorio = None;
            state.exposicion_escritorio_sujeto = false;
            state.arrastre_exposicion = None;
            state.exposicion_desplazamiento_x.fijar(0.0);
            if state
                .shell
                .as_mut()
                .is_some_and(|s| s.cancelar_conmutador())
            {
                state.needs_redraw = true;
            }
        }
        Accion::DelShell(accion) => hacer(state, accion),
    }
}

/// Quita temporalmente el foco de puntero a las aplicaciones al abrir una
/// capa modal del compositor.
// 0.1.0
// modified 0.1.1 -- visible para otros módulos del compositor
pub(crate) fn liberar_puntero_para_capa(state: &mut BookosComp) {
    use smithay::input::pointer::MotionEvent;

    let pointer = state.pointer.clone();
    let location = state.pointer_location;
    let time = state.start_time.elapsed().as_millis() as u32;
    pointer.motion(
        state,
        None,
        &MotionEvent {
            location,
            serial: SERIAL_COUNTER.next_serial(),
            time,
        },
    );
    pointer.frame(state);
}

/// Ejecuta lo que ha pedido el shell: lanzar un programa, o traer al frente el
/// que ya está abierto.
// 0.1.0
// modified 0.1.1 -- suspender sin sonido doble, emojis, iconos y color del escritorio, grupos, orden del dock y cerrar también minimizadas
pub fn hacer(state: &mut BookosComp, accion: bookos_shell::Accion) {
    if let Some(energia) = bookos_shell::confirmacion::Energia::de_accion(&accion) {
        if energia.pide_confirmacion() {
            if let Some(shell) = state.shell.as_mut() {
                shell.confirmar_energia(energia);
            }
            state.needs_redraw = true;
            return;
        }
        return hacer(state, bookos_shell::Accion::EnergiaConfirmada(energia));
    }
    match accion {
        bookos_shell::Accion::CerrarEmergente => {
            if let Some(shell) = state.shell.as_mut() {
                shell.cerrar_emergente();
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EnergiaConfirmada(energia) => {
            use bookos_shell::confirmacion::Energia;
            match energia {
                Energia::Bloquear => bloquear(state),
                Energia::CerrarSesion => {
                    crate::arranque::solicitar_salida(state, crate::arranque::MotivoSalida::CerrarSesion);
                }
                // Bloqueada **antes** de dormir, no al despertar: al volver lo
                // primero que se pinta tiene que ser el bloqueo. Pero no se
                // enseña: `systemctl` pasa por logind y tarda en dormir, y ese
                // rato se veía el candado. Con la pantalla apagada ya, el
                // bloqueo no llega a pintarse hasta que se enciende al volver
                // (`escuchar_reanudacion`).
                // Sin el sonido del candado: se oía dos veces, al dormir y al
                // despertar. El equipo duerme ~0,4 s después de lanzarlo y lo
                // que queda en el búfer de la salida de audio sale al reanudar.
                Energia::Suspender => {
                    let _ = preparar_para_dormir(state);
                    lanzar(state, "systemctl suspend");
                }
                // Igual que dormir: al volver lo primero tiene que ser el
                // bloqueo, y hasta que el equipo se apaga no hay nada que ver.
                Energia::Hibernar => {
                    let _ = preparar_para_dormir(state);
                    lanzar(state, "systemctl hibernate");
                }
                Energia::Reiniciar => {
                    crate::arranque::solicitar_salida(state, crate::arranque::MotivoSalida::Reiniciar);
                }
                Energia::Apagar => {
                    crate::arranque::solicitar_salida(state, crate::arranque::MotivoSalida::Apagar);
                }
            }
        }
        bookos_shell::Accion::PreguntarZenith(texto) => {
            if let Err(error) = std::thread::Builder::new().spawn(move || {
                if let Err(error) = consultar_zenith(&texto) {
                    tracing::warn!(%error, "Zenith no recibió la consulta");
                }
            }) {
                tracing::warn!(%error, "No se pudo iniciar la consulta a Zenith");
            }
        }
        bookos_shell::Accion::Lanzar(cmd) => lanzar(state, &cmd),
        bookos_shell::Accion::InsertarEmoji(texto) => crate::emojis::insertar(state, &texto),
        bookos_shell::Accion::PortapapelesPegar(id) => crate::portapapeles::pegar(state, id),
        bookos_shell::Accion::PortapapelesFijar(id) => crate::portapapeles::fijar(state, id),
        bookos_shell::Accion::PortapapelesEliminar(id) => crate::portapapeles::eliminar(state, id),
        bookos_shell::Accion::PortapapelesVaciar => crate::portapapeles::vaciar(state),
        bookos_shell::Accion::CopiarTexto(texto) => {
            crate::backend::texto_al_portapapeles(state, &texto);
        }
        bookos_shell::Accion::Launchpad => {
            if let Some(shell) = state.shell.as_mut() {
                shell.alternar_launchpad();
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Escritorio(n) => crate::escritorios::cambiar_aqui(state, n),
        bookos_shell::Accion::VistaEscritorios => alternar_vista_escritorios(state),
        bookos_shell::Accion::CrearEscritorio => {
            if crate::escritorios::crear(state) {
                guardar_y_actualizar_escritorios(state);
            }
        }
        bookos_shell::Accion::EliminarEscritorio(i) => {
            if crate::escritorios::eliminar(state, i) {
                guardar_y_actualizar_escritorios(state);
            }
        }
        bookos_shell::Accion::RenombrarEscritorio { indice, nombre } => {
            if crate::escritorios::renombrar(state, indice, &nombre) {
                guardar_y_actualizar_escritorios(state);
            }
        }
        bookos_shell::Accion::Emergente(widget) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_de_widget(widget);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Proyeccion(modo) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.cerrar_emergente();
            }
            if let Err(err) = crate::pantallas::aplicar_modo_rapido(state, modo) {
                tracing::warn!("no se pudo aplicar el modo de proyección: {err}");
                crate::notificaciones::mostrar_osd(state, "pantalla", None, Some(err));
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Compartir { sesion, fuente } => {
            crate::portal::responder(state, sesion, fuente);
        }
        bookos_shell::Accion::PolkitEnviar { id } => {
            crate::polkit::enviar(state, id);
        }
        bookos_shell::Accion::PolkitCancelar { id } => {
            crate::polkit::cancelar(state, id);
        }
        bookos_shell::Accion::PolkitCambiarIdentidad { id, indice } => {
            crate::polkit::cambiar_identidad(state, id, indice);
        }
        bookos_shell::Accion::PortalAcceso {
            id,
            permitido,
            opciones,
        } => {
            crate::portal::responder_acceso(state, id, permitido, opciones);
        }
        bookos_shell::Accion::PortalElegirApp { id, eleccion } => {
            crate::portal::responder_elegir_app(state, id, eleccion);
        }
        bookos_shell::Accion::Acerca => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_acerca();
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Brillo(nivel) => {
            let osd = crate::multimedia::poner_brillo(state, nivel);
            crate::multimedia::avisar(state, osd);
        }
        // El aviso lo pone `multimedia::recibir_sistema` cuando bookos-system
        // confirma el cambio, como con las teclas.
        bookos_shell::Accion::Volumen(nivel) => {
            bookos_system::request(bookos_system::Operation::Volume {
                target: "output".into(),
                value: nivel.into(),
            });
        }
        bookos_shell::Accion::Atajos => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_atajos();
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Apariencia { modo, acento } => {
            // La tarjeta manda lo **elegido**; qué tema toca con «automático»
            // depende de la hora y lo resuelve el compositor, que es quien
            // lleva el reloj y el temporizador del cambio.
            state.modo_tema = modo;
            bookos_shell::tema::aplicar_modo(modo);
            let tema = state.tema_que_toca();
            // Si el tema cambia de verdad, el fondo se va con él: la pareja
            // clara y la oscura son imágenes distintas, y quedarse con la
            // oscura sobre un escritorio claro es justo lo que no se quiere.
            // Se mira **antes** de aplicar, que es cuando `tema::actual()`
            // todavía dice el de ahora.
            let cambia_el_tema = bookos_shell::tema::actual() != tema;
            let Some(shell) = state.shell.as_mut() else {
                return;
            };
            if shell.aplicar_apariencia(tema, acento) {
                // Solo si la imagen depende del tema: con un `fondo` fijo y sin
                // pareja, recargar decodificaría 20 MB para poner lo mismo.
                if cambia_el_tema && state.fondo_config.depende_del_tema() {
                    state.recargar_fondo = true;
                }
                // Se guarda **después** de aplicarlo: si escribir falla —disco
                // lleno, `$HOME` de solo lectura— el escritorio ya ha cambiado
                // de color y lo que se pierde es que se recuerde, que es el
                // fallo menos malo de los dos.
                if let Err(err) = bookos_shell::guardar_apariencia(modo, acento) {
                    tracing::warn!("no se pudo guardar la apariencia: {err}");
                }
            }
            // Elegir «automático» —o cambiar de hora— reprograma el despertar
            // del próximo cambio; elegir uno fijo lo cancela.
            crate::apariencia::programar_cambio(state);
            // Y las aplicaciones de fuera se enteran por el portal: sin esto,
            // una ventana GTK ya abierta se queda con el tema de antes.
            crate::portal::apariencia_cambiada(state, cambia_el_tema);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Capturar {
            x,
            y,
            ancho,
            alto,
            guardar,
            cursor,
            retardo,
        } => {
            // La capa se cierra **antes** de capturar: si no, el velo y la
            // barra de modos saldrían en la foto.
            if let Some(shell) = state.shell.as_mut() {
                shell.cerrar_captura();
            }
            crate::input::cursor_de_captura(state);
            let pedida = crate::state::CapturaPedida {
                x,
                y,
                ancho,
                alto,
                destino: if guardar {
                    crate::state::DestinoCaptura::Archivo
                } else {
                    crate::state::DestinoCaptura::Portapapeles
                },
            };
            if retardo == 0 {
                hacer_captura(state, pedida, cursor);
            } else {
                use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
                // Con espera la capa ya se ha ido: hay tiempo de abrir un menú
                // o de quitar la mano. Un temporizador del bucle y no un
                // contador por fotograma: el escritorio sigue durmiendo.
                let resultado = state.loop_handle.insert_source(
                    Timer::from_duration(std::time::Duration::from_secs(u64::from(retardo))),
                    move |_, _, state| {
                        hacer_captura(state, pedida, cursor);
                        TimeoutAction::Drop
                    },
                );
                if let Err(err) = resultado {
                    tracing::warn!("no se pudo programar la captura: {err}");
                    hacer_captura(state, pedida, cursor);
                }
            }
        }
        bookos_shell::Accion::CapturaOpciones { cursor, retardo } => {
            if let Err(err) = bookos_shell::guardar_captura(cursor, retardo) {
                tracing::warn!("no se pudieron guardar las opciones de captura: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::CapturaCerrar => {
            if let Some(shell) = state.shell.as_mut() {
                shell.cerrar_captura();
            }
            crate::input::cursor_de_captura(state);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::GrabarIniciar {
            x,
            y,
            ancho,
            alto,
            cursor,
            retardo,
            audio,
        } => {
            if let Some(shell) = state.shell.as_mut() {
                shell.cerrar_captura();
            }
            crate::input::cursor_de_captura(state);
            let iniciar = move |state: &mut BookosComp| {
                iniciar_grabacion(state, x, y, ancho, alto, cursor, audio);
            };
            if retardo == 0 {
                iniciar(state);
            } else {
                use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
                let res = state.loop_handle.insert_source(
                    Timer::from_duration(std::time::Duration::from_secs(u64::from(retardo))),
                    move |_, _, state| {
                        iniciar(state);
                        TimeoutAction::Drop
                    },
                );
                if res.is_err() {
                    iniciar(state);
                }
            }
        }
        bookos_shell::Accion::GrabarDetener => {
            detener_grabacion(state);
        }
        bookos_shell::Accion::DetenerEmision(sesion) => {
            if let Some(ruta) = state.emisiones.quitar_con_ruta(sesion) {
                crate::portal::sesion_cerrada(state.bus_portal.as_ref(), &ruta);
                crate::backend::actualizar_privacidad(state);
                state.needs_redraw = true;
            }
        }
        bookos_shell::Accion::GrabarPausar(pausado) => {
            if let Some(ref mut g) = state.grabacion_activa {
                g.pausado = pausado;
                let sig = if pausado { "-STOP" } else { "-CONT" };
                let _ = std::process::Command::new("kill")
                    .args([sig, &g.proceso.id().to_string()])
                    .status();
            }
        }
        bookos_shell::Accion::GrabarSilenciar(silenciado) => {
            let arg = if silenciado { "1" } else { "0" };
            let _ = std::process::Command::new("pactl")
                .args(["set-source-mute", "@DEFAULT_SOURCE@", arg])
                .spawn();
        }
        bookos_shell::Accion::Fondo { claro, oscuro } => {
            // Las dos rutas de golpe: es lo que hace que el cambio de tema
            // pueda llevarse el fondo con él. `fondo` a secas se borra, o
            // seguiría mandando sobre la pareja al reiniciar la sesión.
            state.fondo_config = crate::fondo::Eleccion {
                ambos: None,
                claro: Some(claro.to_string_lossy().into_owned()),
                oscuro: Some(oscuro.to_string_lossy().into_owned()),
                encaje: state.fondo_config.encaje,
            };
            bookos_shell::fondos::poner_elegida(bookos_shell::fondos::familia_de(&claro));
            let ruta_activa = if bookos_shell::tema::es_claro() {
                &claro
            } else {
                &oscuro
            };
            bookos_shell::fondos::poner_ruta_actual(Some(ruta_activa));
            state.recargar_fondo = true;
            // Se guarda después de aplicarlo, igual que la apariencia: si el
            // disco falla, lo que se pierde es que se recuerde, no el cambio.
            if let Err(err) = bookos_shell::guardar_fondo(&claro, &oscuro) {
                tracing::warn!("no se pudo guardar el fondo: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::BrilloAutomatico(elegido) => {
            crate::brillo_auto::elegir(state, elegido);
            if let Err(err) = bookos_shell::guardar_brillo_automatico(elegido) {
                tracing::warn!("no se pudo guardar el brillo automático: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::PerfilEnergia(perfil) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.poner_perfil_ahorro(perfil == "power-saver");
            }
            let set_perfil = format!(
                "busctl --system set-property net.hadess.PowerProfiles \
                 /net/hadess/PowerProfiles net.hadess.PowerProfiles ActiveProfile s {perfil}",
            );
            let cmd = if perfil == "power-saver"
                && std::fs::read_to_string("/run/bookos-termico/estado")
                    .is_ok_and(|s| s.trim() == "balanced-quiet")
            {
                format!(
                    "busctl --system call org.bookos.Termico /org/bookos/Termico \
                     org.bookos.Termico Liberar >/dev/null 2>&1 || true; {set_perfil}",
                )
            } else {
                set_perfil
            };
            lanzar(state, &cmd);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::MantenerDespierto => {
            state.idle_notifier_state.set_is_inhibited(
                state.idle_inhibido() || bookos_shell::mantener_despierto(),
            );
            crate::backend::programar_bloqueo_inactividad(state);
            crate::backend::programar_suspension_inactividad(state);
        }
        bookos_shell::Accion::AbrirCaptura => ejecutar(state, Accion::Captura),
        bookos_shell::Accion::NoMolestar(activo) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.no_molestar(Some(activo));
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::NoMolestarDurante(cuanto) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.no_molestar_durante(cuanto);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::LuzNocturna(encender) => {
            crate::luz_nocturna::alternar(state, encender);
        }
        bookos_shell::Accion::EscritorioNuevo(tipo) => {
            let pantalla = state.pantalla_logica();
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_nuevo(tipo, pantalla);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioEliminarSeleccion => {
            let pantalla = state.pantalla_logica();
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_eliminar_seleccion(pantalla);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioIconos(visibles) => {
            let pantalla = state.pantalla_logica();
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_mostrar(visibles, pantalla);
            }
            if let Err(err) = bookos_shell::guardar_iconos_escritorio(visibles) {
                tracing::warn!("no se pudo guardar si se ven los iconos: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioColor(color) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_colorear(color.as_deref());
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioElegirColor => {
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_elegir_color();
            }
            state.needs_redraw = true;
        }
        // añadido en la 0.2.3 -- el menú contextual nuevo del escritorio.
        bookos_shell::Accion::EscritorioCopiar => crate::archivos::copiar(state),
        bookos_shell::Accion::EscritorioCopiarRuta => crate::archivos::copiar_ruta(state),
        bookos_shell::Accion::EscritorioPegar => crate::archivos::pegar(state),
        bookos_shell::Accion::EscritorioPegarComo(acceso) => {
            crate::archivos::pegar_como(state, acceso);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioComprimir => crate::archivos::comprimir(state),
        bookos_shell::Accion::EscritorioTerminal => crate::archivos::terminal(state),
        bookos_shell::Accion::EscritorioAgrupar => {
            crate::archivos::agrupar(state);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioRenombrar => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_renombrar();
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioRenombrarA(nombre) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.renombrar_a(&nombre);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioInformacion => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_dialogo_escritorio(|s| s.abrir_informacion());
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioVistaRapida => {
            crate::archivos::vista_rapida(state);
        }
        bookos_shell::Accion::EscritorioEjecutable(si) => crate::archivos::ejecutable(state, si),
        bookos_shell::Accion::EscritorioAbrirCon(exec) => crate::archivos::abrir_con(state, &exec),
        bookos_shell::Accion::EscritorioMostrarOriginal => crate::archivos::mostrar_original(state),
        bookos_shell::Accion::EscritorioOrdenar(orden) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_reordenar(|e, _, _| {
                    e.ordenar(orden);
                    true
                });
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioAlinear => {
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_reordenar(|e, _, _| {
                    e.juntar();
                    true
                });
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::EscritorioTamano(tamano) => {
            if let Some(shell) = state.shell.as_mut() {
                shell.escritorio_reordenar(|e, alto, pantalla| e.cambiar_tamano(tamano, alto, pantalla));
            }
            if let Err(err) = bookos_shell::guardar_tamano_iconos(tamano) {
                tracing::warn!("no se pudo guardar el tamaño de los iconos: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::VentanaDeApp { app_id, n } => {
            if let Some(ventana) = state.ventanas_de_app(&app_id).get(n).cloned() {
                state.enfocar(&ventana);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::AbrirAlIniciar { app_id, abrir } => {
            if let Err(err) = bookos_shell::poner_al_iniciar(&app_id, abrir) {
                tracing::warn!(app_id, abrir, "no se pudo cambiar el inicio de sesión: {err}");
            }
        }
        bookos_shell::Accion::AlternarEfectos => {
            let Some(shell) = state.shell.as_mut() else {
                return;
            };
            let elegido = shell.alternar_efectos();
            // Se guarda después de aplicarlo, igual que la apariencia: si el
            // disco falla, lo que se pierde es que se recuerde, no el cambio.
            if let Err(err) = bookos_shell::guardar_efectos(elegido) {
                tracing::warn!("no se pudieron guardar los efectos: {err}");
            }
            tracing::info!(
                reducidos = bookos_shell::tema::efectos_reducidos(),
                "efectos visuales"
            );
            // Las aplicaciones de fuera lo leen como `reduced-motion`, así que
            // calmar el escritorio también calma sus animaciones.
            crate::portal::apariencia_cambiada(state, false);
            crate::backend::programar_fondo_animado(state);
            // Si `efectos_reducidos()` cambia el material entre cristal y
            // opaco, `alternar_efectos` ya repinta panel y dock; aquí basta con
            // recomponer la escena.
            state.needs_redraw = true;
        }
        bookos_shell::Accion::CerrarNotificacion(id) => {
            let cerrada = state
                .shell
                .as_mut()
                .is_some_and(|s| s.cerrar_notificacion(id));
            if cerrada {
                // La aplicación que la mandó espera saber que ya no está: es lo
                // que le permite no repetirla y limpiar lo suyo.
                crate::notificaciones::cerrada(
                    state.bus_notificaciones.as_ref(),
                    id,
                    crate::notificaciones::CERRADA_POR_EL_USUARIO,
                );
                crate::extras::notificaciones_cambiaron(state);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::CerrarNotificaciones(ids) => {
            let mut alguna = false;
            for id in ids {
                let cerrada = state
                    .shell
                    .as_mut()
                    .is_some_and(|s| s.cerrar_notificacion(id));
                if cerrada {
                    crate::notificaciones::cerrada(
                        state.bus_notificaciones.as_ref(),
                        id,
                        crate::notificaciones::CERRADA_POR_EL_USUARIO,
                    );
                    alguna = true;
                }
            }
            if alguna {
                crate::extras::notificaciones_cambiaron(state);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::SilenciarAppNotificaciones { app, silenciar } => {
            let mut lista = bookos_shell::Config::cargar().notificaciones_silenciadas;
            lista.retain(|s| !s.eq_ignore_ascii_case(&app));
            if silenciar {
                lista.push(app.clone());
            }
            if let Err(err) = bookos_shell::guardar_notificaciones_silenciadas(&lista) {
                tracing::warn!(%app, "no se pudo guardar el silencio de notificaciones: {err}");
            }
            if let Some(config) = state.config.as_mut() {
                config.notificaciones_silenciadas = lista.clone();
            }
            if let Some(shell) = state.shell.as_mut() {
                shell.poner_apps_silenciadas(lista);
            }
            state.needs_redraw = true;
        }
        // «Responder» no es una acción que la app atienda al pulsarla: pide
        // texto primero. La notificación se queda hasta que se envíe.
        bookos_shell::Accion::NotificacionAccion { id, clave } if clave == "inline-reply" => {
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_respuesta(id);
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::NotificacionRespuesta { id, texto } => {
            crate::notificaciones::respondida(state.bus_notificaciones.as_ref(), id, &texto);
            if let Some(shell) = state.shell.as_mut() {
                shell.confirmar_respuesta(id, &texto);
            }
            if state
                .shell
                .as_mut()
                .is_some_and(|s| s.cerrar_notificacion(id))
            {
                crate::notificaciones::cerrada(
                    state.bus_notificaciones.as_ref(),
                    id,
                    crate::notificaciones::CERRADA_POR_EL_USUARIO,
                );
            }
            state.needs_redraw = true;
            // La confirmación cambia cuándo caduca el aviso.
            crate::notificaciones::despertar_para_la_salida(state);
        }
        bookos_shell::Accion::NotificacionAccion { id, clave } => {
            crate::notificaciones::invocar(state, id, &clave);
        }
        bookos_shell::Accion::BorrarNotificaciones => {
            let ids = state
                .shell
                .as_mut()
                .map(|s| s.borrar_notificaciones())
                .unwrap_or_default();
            for id in ids {
                crate::notificaciones::cerrada(
                    state.bus_notificaciones.as_ref(),
                    id,
                    crate::notificaciones::CERRADA_POR_EL_USUARIO,
                );
            }
            crate::extras::notificaciones_cambiaron(state);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::AbrirAppDeActividad { app_id, exec } => {
            let ventana = state
                .space
                .elements()
                .rev()
                .filter_map(crate::handlers::app_id)
                .find(|suyo| bookos_shell::es_de_la_app(&app_id, suyo));
            match ventana {
                Some(suyo) => hacer(state, bookos_shell::Accion::Mostrar { app_id: suyo, exec }),
                None if !exec.is_empty() => lanzar(state, &exec),
                None => tracing::warn!(app_id, "la actividad no tiene ventana ni .desktop que lanzar"),
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Actividad(accion) => {
            crate::ajustes::accion_actividad(state, &accion);
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Bloquear => bloquear(state),
        bookos_shell::Accion::VentanaEncima
        | bookos_shell::Accion::VentanaEscritorio(_)
        | bookos_shell::Accion::VentanaMonitor(_)
        | bookos_shell::Accion::VentanaUnir(_)
        | bookos_shell::Accion::VentanaDisposicion(_)
        | bookos_shell::Accion::VentanaSitios
        | bookos_shell::Accion::VentanaColocar(_)
        | bookos_shell::Accion::VentanaCompanera(_)
        | bookos_shell::Accion::VentanaPareja(_)
        | bookos_shell::Accion::VentanaSeparar => {
            let Some(window) = state.menu_ventana.take().filter(|w| w.alive()) else {
                return;
            };
            match accion {
                bookos_shell::Accion::VentanaUnir(pestanas) => {
                    if let Some(otra) = state.menu_ventana_companera.take().filter(|w| w.alive()) {
                        let eje = (!pestanas).then_some(crate::multitarea::Eje::Columnas);
                        crate::multitarea::unir(state, &window, &otra, eje);
                    }
                }
                bookos_shell::Accion::VentanaDisposicion(pestanas) => {
                    crate::multitarea::cambiar_disposicion(state, &window, pestanas)
                }
                bookos_shell::Accion::VentanaSeparar => {
                    crate::multitarea::soltar_pareja(state, &window)
                }
                bookos_shell::Accion::VentanaSitios => menu_sitios(state, window),
                bookos_shell::Accion::VentanaColocar(sitio) => {
                    let zona = crate::multitarea::zona_de_sitio(sitio);
                    if zona == crate::ventanas::Zona::Maxima {
                        state.encajar(&window, zona);
                        state.enfocar(&window);
                    } else {
                        elegir_companera(state, window, zona);
                    }
                }
                bookos_shell::Accion::VentanaCompanera(i) => {
                    if let Some((zona, candidatas)) = state.menu_companeras.take() {
                        let otra = candidatas.get(i).cloned();
                        crate::multitarea::emparejar_con(state, &window, zona, otra);
                    }
                }
                bookos_shell::Accion::VentanaPareja(orden) => {
                    crate::multitarea::ordenar(state, &window, orden)
                }
                bookos_shell::Accion::VentanaEncima => state.alternar_encima(&window),
                bookos_shell::Accion::VentanaEscritorio(n) => {
                    crate::escritorios::mover_ventana(state, &window, n)
                }
                bookos_shell::Accion::VentanaMonitor(n) => state.mover_a_monitor(&window, &n),
                _ => unreachable!(),
            }
        }
        bookos_shell::Accion::CerrarSesion => {
            tracing::info!("cierre de sesión pedido desde el diálogo de energía");
            state.loop_signal.stop();
        }
        bookos_shell::Accion::Anclar {
            app_id,
            exec,
            icono,
            fijar,
        } => {
            let Some(shell) = state.shell.as_mut() else {
                return;
            };
            if let Some(lista) = shell.anclar(&app_id, &exec, &icono, fijar)
                && let Err(err) = bookos_shell::guardar_dock(&lista)
            {
                tracing::warn!("no se pudo guardar el dock: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::GuardarDock(lista) => {
            if let Err(err) = bookos_shell::guardar_dock(&lista) {
                tracing::warn!("no se pudo guardar el orden del dock: {err}");
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Cerrar { app_id } => {
            // Se pide el cierre a todas sus ventanas, no solo a la primera: el
            // "Cerrar" del dock cierra la aplicación, y una que tenga tres
            // ventanas abiertas dejaría dos si se cerrara solo una.
            //
            // Las minimizadas y las apartadas por «mostrar el escritorio»
            // también: el dock las cuenta como abiertas —por eso sale
            // «Cerrar»—, y con solo las del `Space` una aplicación minimizada
            // ofrecía cerrarse y no hacía nada.
            let mut ventanas = state.ventanas_de_app(&app_id);
            ventanas.extend(
                state
                    .minimizadas
                    .iter()
                    .map(|(w, _)| w)
                    .chain(state.escritorios.escondidas_activas())
                    .filter(|w| {
                        crate::handlers::app_id(w)
                            .is_some_and(|suyo| bookos_shell::mismo_programa(&app_id, &suyo))
                    })
                    .cloned(),
            );
            for window in ventanas {
                cerrar(&window);
            }
        }
        bookos_shell::Accion::DividirApp {
            app_id,
            exec,
            sitio,
        } => {
            let zona = crate::multitarea::zona_de_sitio(sitio);
            let delante = state
                .ventana_con_foco()
                .or_else(|| state.ventana_delante())
                .map(|w| crate::multitarea::raiz(state, &w));
            if crate::ventanas::hay_minimizada(state, &app_id) {
                crate::ventanas::restaurar_minimizada(state, &app_id);
            }
            match state.ventana_de_app(&app_id) {
                Some(w) => {
                    let w = crate::multitarea::raiz(state, &w);
                    let otra = delante
                        .filter(|d| *d != w)
                        .or_else(|| crate::multitarea::candidata(state, &w));
                    crate::multitarea::emparejar_con(state, &w, zona, otra);
                }
                None => {
                    // Con plazo: si no llega a abrir, abrirla más tarde de otra
                    // forma no debe dividir nada.
                    state.por_dividir = Some(crate::state::PorDividir {
                        app_id,
                        zona,
                        junto_a: delante,
                        hasta: std::time::Instant::now() + std::time::Duration::from_secs(20),
                    });
                    lanzar(state, &exec);
                }
            }
            state.needs_redraw = true;
        }
        bookos_shell::Accion::Mostrar { app_id, exec } => {
            let delante = state.ventana_de_app(&app_id).is_some_and(|w| {
                state.ventana_con_foco().as_ref() == Some(&w)
                    && !crate::ventanas::hay_minimizada(state, &app_id)
            });
            if !delante {
                hacer(state, bookos_shell::Accion::Activar { app_id, exec });
            }
        }
        bookos_shell::Accion::Activar { app_id, exec } => {
            // El icono funciona como alternador: minimizada vuelve con la
            // lámpara inversa; abierta se va al dock con la lámpara normal.
            // Primero las minimizadas para no esconder otra ventana de la misma
            // aplicación que se haya quedado abierta detrás.
            if crate::ventanas::hay_minimizada(state, &app_id) {
                crate::ventanas::restaurar_minimizada(state, &app_id);
                return;
            }
            if crate::escritorios::recuperar_app(state, &app_id) {
                return;
            }
            // Mientras sigue viajando aún figura en el `Space`; una segunda
            // orden duplicaría su entrada en la lista de minimización.
            if crate::ventanas::esta_minimizando(state, &app_id) {
                return;
            }
            match state.ventana_de_app(&app_id) {
                // Solo se minimiza la que ya estaba delante con el foco. Si
                // estás en otra aplicación, el clic la trae: minimizarla y
                // tener que pulsar otra vez para recuperarla es un paso tonto.
                Some(window) if state.ventana_con_foco().as_ref() == Some(&window) => {
                    crate::ventanas::minimizar(state, window)
                }
                Some(window) => state.enfocar(&window),
                // El dock creía que estaba abierta y no la encontramos: pasa si
                // el cliente declara un `app_id` distinto del de su `.desktop`.
                // Lanzar es mejor que quedarse quieto — un icono que no responde
                // se lee como que el dock está roto.
                // Vacío es el item que el dock creó desde un `app_id` que no
                // vale como orden; ahí no hay nada que lanzar. Ver el respaldo
                // de `Dock::set_abiertas`.
                None if exec.is_empty() => {
                    tracing::debug!(app_id, "sin ventana que activar y sin orden que lanzar");
                }
                None => {
                    tracing::debug!(app_id, "sin ventana que activar; se lanza");
                    lanzar(state, &exec);
                }
            }
        }
    }
}

// 0.1.0
fn alternar_vista_escritorios(state: &mut BookosComp) {
    let activo = crate::escritorios::activo_aqui(state);
    let nombres = state.escritorios.nombres().to_vec();
    if let Some(shell) = state.shell.as_mut() {
        shell.alternar_vista_escritorios(activo, nombres);
    }
    // Cuelga del panel como las demás: ver `alternar_tarjeta_del_panel`.
    state.revisar_barras();
    state.needs_redraw = true;
}

/// Pide la captura y suena. Aparte porque la espera la dispara desde un
/// temporizador y el camino inmediato desde la acción.
// añadido en la 0.2.0
fn hacer_captura(state: &mut BookosComp, pedida: crate::state::CapturaPedida, cursor: bool) {
    state.captura_pedida = Some(pedida);
    state.captura_con_cursor = Some(cursor);
    crate::multimedia::sonar_interfaz(state, "screen-capture");
    state.needs_redraw = true;
}

fn carpeta_videos() -> std::path::PathBuf {
    if let Some(dir) = std::env::var_os("XDG_VIDEOS_DIR").filter(|d| !d.is_empty()) {
        return std::path::PathBuf::from(dir);
    }
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    for nombre in ["Vídeos", "Videos"] {
        let cand = home.join(nombre);
        if cand.is_dir() {
            return cand;
        }
    }
    home.join("Vídeos")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CapacidadesGrabacion {
    pub vaapi_h264: bool,
    pub vaapi_av1: bool,
    pub libx264: bool,
    pub libopenh264: bool,
    pub libvpx_vp9: bool,
    pub aac: bool,
}

fn capacidades_grabacion() -> CapacidadesGrabacion {
    static CAPS: std::sync::OnceLock<CapacidadesGrabacion> = std::sync::OnceLock::new();
    *CAPS.get_or_init(|| {
        let enc_out = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-encoders"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let tiene_enc = |nombre: &str| {
            enc_out
                .lines()
                .any(|l| l.split_whitespace().nth(1) == Some(nombre))
        };
        let hay_h264_vaapi = tiene_enc("h264_vaapi");
        let hay_av1_vaapi = tiene_enc("av1_vaapi");
        let (mut vaapi_h264, mut vaapi_av1) = (false, false);
        if (hay_h264_vaapi || hay_av1_vaapi)
            && std::path::Path::new("/dev/dri/renderD128").exists()
            && let Ok(out) = std::process::Command::new("vainfo")
                .args(["--display", "drm", "--device", "/dev/dri/renderD128"])
                .output()
            && out.status.success()
        {
            let txt = String::from_utf8_lossy(&out.stdout);
            for linea in txt.lines() {
                if !linea.contains("VAEntrypointEnc") {
                    continue;
                }
                if hay_h264_vaapi && linea.contains("VAProfileH264") {
                    vaapi_h264 = true;
                }
                if hay_av1_vaapi && linea.contains("VAProfileAV1") {
                    vaapi_av1 = true;
                }
            }
        }
        CapacidadesGrabacion {
            vaapi_h264,
            vaapi_av1,
            libx264: tiene_enc("libx264"),
            libopenh264: tiene_enc("libopenh264"),
            libvpx_vp9: tiene_enc("libvpx-vp9"),
            aac: tiene_enc("aac"),
        }
    })
}

fn agregar_encoder_cpu(args: &mut Vec<String>, caps: CapacidadesGrabacion) {
    if caps.libx264 {
        args.extend([
            "-c".into(),
            "libx264".into(),
            "-p".into(),
            "preset=ultrafast".into(),
        ]);
    } else if caps.libopenh264 {
        args.extend(["-c".into(), "libopenh264".into()]);
    } else if caps.libvpx_vp9 {
        args.extend([
            "-c".into(),
            "libvpx-vp9".into(),
            "-p".into(),
            "deadline=realtime".into(),
            "-p".into(),
            "cpu-used=8".into(),
            "-p".into(),
            "row-mt=1".into(),
        ]);
    }
}

pub(crate) fn construir_args_wf_recorder(
    ruta: &std::path::Path,
    salida: Option<&str>,
    pantalla: (i32, i32, i32, i32),
    region: (i32, i32, i32, i32),
    audio: bookos_shell::captura::AudioGrabacion,
    sistema_monitor: Option<&str>,
    caps: CapacidadesGrabacion,
) -> Vec<String> {
    let (px, py, pw, ph) = pantalla;
    let (x, y, ancho, alto) = region;
    let es_region = !(x <= 1 && y <= 1 && ancho >= pw - 2 && alto >= ph - 2);

    let mut args = vec![
        "-y".into(),
        "-f".into(),
        ruta.to_string_lossy().into_owned(),
    ];
    if !es_region {
        if let Some(nombre) = salida {
            args.extend(["-o".into(), nombre.to_string()]);
        }
        if caps.vaapi_h264 {
            args.extend([
                "-c".into(),
                "h264_vaapi".into(),
                "-d".into(),
                "/dev/dri/renderD128".into(),
            ]);
        } else if caps.vaapi_av1 {
            args.extend([
                "-c".into(),
                "av1_vaapi".into(),
                "-d".into(),
                "/dev/dri/renderD128".into(),
            ]);
        } else {
            agregar_encoder_cpu(&mut args, caps);
        }
    } else {
        let rx = x.clamp(0, (pw - 2).max(0));
        let ry = y.clamp(0, (ph - 2).max(0));
        let gw = ancho.clamp(2, (pw - rx).max(2));
        let gh = alto.clamp(2, (ph - ry).max(2));
        args.extend([
            "-g".into(),
            format!("{},{} {}x{}", px + rx, py + ry, gw, gh),
            "--no-dmabuf".into(),
        ]);
        agregar_encoder_cpu(&mut args, caps);
    }

    let con_audio = match audio {
        bookos_shell::captura::AudioGrabacion::Ninguno => false,
        bookos_shell::captura::AudioGrabacion::Mic
        | bookos_shell::captura::AudioGrabacion::Ambos => {
            args.push("-a".into());
            true
        }
        bookos_shell::captura::AudioGrabacion::Sistema => {
            if let Some(sink) = sistema_monitor.map(str::trim).filter(|s| !s.is_empty()) {
                args.push(format!("--audio={sink}.monitor"));
                true
            } else {
                false
            }
        }
    };
    if con_audio && caps.aac {
        args.extend(["-C".into(), "aac".into()]);
    }
    args
}

fn salida_bajo_puntero(
    state: &BookosComp,
) -> (
    Option<String>,
    smithay::utils::Rectangle<i32, smithay::utils::Logical>,
) {
    let punto = state.pointer_location;
    state
        .space
        .outputs()
        .filter_map(|o| state.space.output_geometry(o).map(|g| (Some(o.name()), g)))
        .find(|(_, r)| {
            punto.x >= r.loc.x as f64
                && punto.y >= r.loc.y as f64
                && punto.x < (r.loc.x + r.size.w) as f64
                && punto.y < (r.loc.y + r.size.h) as f64
        })
        .or_else(|| {
            state
                .space
                .outputs()
                .find_map(|o| state.space.output_geometry(o).map(|g| (Some(o.name()), g)))
        })
        .unwrap_or_else(|| (None, smithay::utils::Rectangle::from_size((1920, 1080).into())))
}

fn drenar_stderr(
    stderr: Option<std::process::ChildStderr>,
) -> std::sync::Arc<std::sync::Mutex<String>> {
    let buf = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let Some(mut stderr) = stderr else {
        return buf;
    };
    let destino = buf.clone();
    let _ = std::thread::Builder::new()
        .name("wf-recorder-stderr".into())
        .spawn(move || {
            use std::io::Read as _;
            let mut chunk = [0u8; 1024];
            let mut capturado = Vec::new();
            while let Ok(n) = stderr.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if capturado.len() < 4096 {
                    let queda = 4096 - capturado.len();
                    capturado.extend_from_slice(&chunk[..n.min(queda)]);
                }
            }
            if let Ok(mut guard) = destino.lock() {
                *guard = String::from_utf8_lossy(&capturado).into_owned();
            }
        });
    buf
}

fn resumen_stderr(stderr: &std::sync::Mutex<String>, fallback: &str) -> String {
    stderr
        .lock()
        .ok()
        .and_then(|s| {
            s.lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| fallback.to_string())
}

/// Averigua en un hilo con qué se puede grabar y entonces arranca.
///
/// Preguntar a `ffmpeg`, `vainfo` y `pactl` cuesta 0,55 s la primera vez, y
/// `pactl` no vuelve si PipeWire está atascado: en el hilo principal eso era el
/// escritorio parado.
// modified 0.2.4 -- las consultas salen del hilo principal
fn iniciar_grabacion(
    state: &mut BookosComp,
    x: i32,
    y: i32,
    ancho: i32,
    alto: i32,
    cursor: bool,
    audio: bookos_shell::captura::AudioGrabacion,
) {
    use smithay::reexports::calloop::channel;
    let (envio, fuente) = channel::channel();
    let puesto = state.loop_handle.insert_source(fuente, move |evento, _, state| {
        if let channel::Event::Msg((monitor, caps)) = evento {
            lanzar_grabacion(state, (x, y, ancho, alto), cursor, audio, monitor, caps);
        }
    });
    if let Err(err) = puesto {
        tracing::error!("no se pudo preparar la grabación: {err}");
        return;
    }
    std::thread::spawn(move || {
        let monitor = matches!(audio, bookos_shell::captura::AudioGrabacion::Sistema)
            .then(|| {
                std::process::Command::new("pactl")
                    .args(["get-default-sink"])
                    .output()
                    .ok()
            })
            .flatten()
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string());
        let _ = envio.send((monitor, capacidades_grabacion()));
    });
}

fn lanzar_grabacion(
    state: &mut BookosComp,
    region: (i32, i32, i32, i32),
    cursor: bool,
    audio: bookos_shell::captura::AudioGrabacion,
    sistema_monitor: Option<String>,
    caps: CapacidadesGrabacion,
) {
    use std::process::Stdio;
    detener_grabacion(state);
    let dir = carpeta_videos();
    let _ = std::fs::create_dir_all(&dir);
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let ruta = dir.join(format!("Grabacion-{ts}.mp4"));

    let (salida, pantalla) = salida_bajo_puntero(state);
    let args = construir_args_wf_recorder(
        &ruta,
        salida.as_deref(),
        (
            pantalla.loc.x,
            pantalla.loc.y,
            pantalla.size.w,
            pantalla.size.h,
        ),
        region,
        audio,
        sistema_monitor.as_deref(),
        caps,
    );

    let Some(salida_privada) = state.space.outputs()
        .find(|o| salida.as_ref().is_some_and(|nombre| o.name() == *nombre))
        .cloned()
    else {
        tracing::warn!("falta una salida activa para el grabador");
        return;
    };
    if !state.shell.as_ref().is_some_and(|shell| !shell.esta_bloqueado()) {
        return;
    }
    let Ok((servidor, cliente)) = std::os::unix::net::UnixStream::pair() else {
        tracing::warn!("no se pudo abrir la conexión privada del grabador");
        return;
    };
    let mut dh = state.display_handle.clone();
    if let Err(err) = dh.insert_client(servidor, std::sync::Arc::new(crate::state::ClientState {
        salida_grabador: Some(salida_privada),
        ..Default::default()
    })) {
        tracing::warn!(%err, "no se pudo autorizar la conexión del grabador");
        return;
    }
    // El descriptor solo se hereda en el proceso lanzado por el shell. Usar
    // el binario de sistema evita conceder captura a un nombre sacado de PATH.
    let mut cmd = std::process::Command::new("/usr/bin/wf-recorder");
    cmd.args(&args)
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("LD_PRELOAD")
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("LD_AUDIT")
        .env("WAYLAND_SOCKET", "0")
        .stdin(Stdio::from(std::os::fd::OwnedFd::from(cliente)))
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

    match cmd.spawn() {
        Ok(mut proceso) => {
            let stderr = drenar_stderr(proceso.stderr.take());
            let tiene_mic = matches!(
                audio,
                bookos_shell::captura::AudioGrabacion::Mic
                    | bookos_shell::captura::AudioGrabacion::Ambos
            );
            state.grabacion_activa = Some(crate::state::GrabacionActiva {
                proceso,
                ruta,
                pausado: false,
                con_cursor: cursor,
                stderr,
            });
            if let Some(shell) = state.shell.as_mut() {
                shell.abrir_grabacion_pill(tiene_mic);
            }
            crate::backend::actualizar_privacidad(state);
            use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
            let _ = state.loop_handle.insert_source(
                Timer::from_duration(std::time::Duration::from_millis(500)),
                |_, _, state| {
                    let termino = match state.grabacion_activa.as_mut() {
                        None => return TimeoutAction::Drop,
                        Some(g) => match g.proceso.try_wait() {
                            Ok(None) => None,
                            Ok(Some(status)) => Some(format!(
                                "{} ({status})",
                                bookos_shell::t("wf-recorder terminó", "wf-recorder exited")
                            )),
                            Err(err) => Some(format!(
                                "{}: {err}",
                                bookos_shell::t(
                                    "Error al vigilar wf-recorder",
                                    "Error monitoring wf-recorder"
                                )
                            )),
                        },
                    };
                    if let Some(fallback) = termino {
                        if let Some(g) = state.grabacion_activa.take() {
                            let detalle = resumen_stderr(&g.stderr, &fallback);
                            tracing::error!(?detalle, "wf-recorder se detuvo inesperadamente");
                            if let Some(shell) = state.shell.as_mut() {
                                shell.cerrar_grabacion_pill();
                            }
                            crate::backend::actualizar_privacidad(state);
                            crate::backend::recibir_evento_grabacion(
                                state,
                                crate::state::EventoGrabacion::Fallo(detalle),
                            );
                        }
                        return TimeoutAction::Drop;
                    }
                    if state
                        .shell
                        .as_mut()
                        .is_some_and(|s| s.repintar_grabacion_pill())
                    {
                        state.needs_redraw = true;
                    }
                    TimeoutAction::ToDuration(std::time::Duration::from_millis(500))
                },
            );
            state.needs_redraw = true;
        }
        Err(err) => {
            tracing::error!("no se pudo iniciar wf-recorder: {err}");
            crate::backend::recibir_evento_grabacion(
                state,
                crate::state::EventoGrabacion::Fallo(format!(
                    "{}: {err}",
                    bookos_shell::t(
                        "No se pudo iniciar wf-recorder",
                        "Couldn’t start wf-recorder"
                    )
                )),
            );
        }
    }
}

fn detener_grabacion(state: &mut BookosComp) {
    let Some(mut g) = state.grabacion_activa.take() else {
        return;
    };
    if let Some(shell) = state.shell.as_mut() {
        shell.cerrar_grabacion_pill();
    }
    crate::backend::actualizar_privacidad(state);
    state.needs_redraw = true;
    let envio = state.grabacion_aviso_envio.clone();
    let _ = std::thread::Builder::new()
        .name("detener-grabacion".into())
        .spawn(move || {
            use crate::state::EventoGrabacion;
            let pid = g.proceso.id().to_string();
            if g.pausado {
                let _ = std::process::Command::new("kill")
                    .args(["-CONT", &pid])
                    .status();
            }
            let _ = std::process::Command::new("kill")
                .args(["-INT", &pid])
                .status();
            let limite = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                match g.proceso.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if std::time::Instant::now() < limite => {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    _ => {
                        let _ = g.proceso.kill();
                        let _ = g.proceso.wait();
                        break;
                    }
                }
            }
            let valido = std::fs::metadata(&g.ruta).is_ok_and(|m| m.len() > 0);
            if valido {
                let _ = envio.send(EventoGrabacion::Guardada(g.ruta));
            } else {
                let detalle = resumen_stderr(
                    &g.stderr,
                    bookos_shell::t(
                        "El archivo de grabación quedó vacío",
                        "The recording file is empty",
                    ),
                );
                let _ = envio.send(EventoGrabacion::Fallo(detalle));
            }
        });
}

// 0.1.0
fn guardar_y_actualizar_escritorios(state: &mut BookosComp) {
    let activo = crate::escritorios::activo_aqui(state);
    let nombres = state.escritorios.nombres().to_vec();
    if let Err(err) = bookos_shell::guardar_escritorios(&nombres) {
        tracing::warn!("no se pudieron guardar los escritorios: {err}");
    }
    if let Some(shell) = state.shell.as_mut() {
        shell.actualizar_vista_escritorios(activo, nombres);
    }
    state.needs_redraw = true;
}

// 0.1.0
fn cambiar_vt(state: &mut BookosComp, vt: i32) {
    let Some(cambiar) = state.cambiar_vt.as_ref() else {
        // Backend anidado: el TTY lo manda el compositor de debajo.
        tracing::debug!(vt, "cambio de TTY ignorado: no hay sesión propia");
        return;
    };
    tracing::info!(vt, "cambiando de TTY");
    cambiar(vt);
}

/// Le cuenta al shell cuántos puntos dibujar y en qué estado está.
// 0.1.0
fn refrescar_bloqueo(state: &mut BookosComp) {
    use bookos_shell::bloqueo::Estado;
    let espera = state.bloqueo.reintentar_desde.and_then(|hasta| {
        hasta
            .checked_duration_since(std::time::Instant::now())
            .map(|d| d.as_secs().saturating_add(u64::from(d.subsec_nanos() > 0)) as u32)
    });
    let estado = match (&state.bloqueo.comprobando, espera, state.bloqueo.fallo) {
        (Some(_), _, _) => Estado::Comprobando,
        (None, Some(segundos), _) => Estado::Espera(segundos.max(1)),
        (None, None, true) => Estado::Fallo,
        (None, None, false) => Estado::Escribiendo,
    };
    let escritos = state.bloqueo.escrito.chars().count();
    if let Some(shell) = state.shell.as_mut() {
        shell.bloqueo_estado(escritos, estado);
    }
    state.needs_redraw = true;
}

/// Manda la contraseña al ayudante de PAM y programa la recogida.
///
/// No se espera al hijo: `pam_unix` tarda del orden de segundos cuando la
/// contraseña falla —es su defensa contra la fuerza bruta— y el compositor no
/// puede quedarse parado ahí. Mientras tanto el campo enseña "comprobando".
// 0.1.0
fn comprobar_bloqueo(state: &mut BookosComp) {
    if state.bloqueo.comprobando.is_some() || state.bloqueo.escrito.is_empty() {
        return;
    }
    if state
        .bloqueo
        .reintentar_desde
        .is_some_and(|hasta| hasta > std::time::Instant::now())
    {
        refrescar_bloqueo(state);
        return;
    }
    state.bloqueo.reintentar_desde = None;
    let usuario = crate::autenticar::usuario();
    let Some(comprobacion) =
        crate::autenticar::Comprobacion::lanzar(&usuario, &state.bloqueo.escrito)
    else {
        // Sin PAM en el sistema no hay forma de comprobar nada. Se dice en
        // el log y el campo se pone en rojo: colar a quien sea porque falte un
        // binario es lo contrario de lo que hace un bloqueo.
        tracing::error!("no se pudo iniciar PAM: el bloqueo no puede autenticar");
        state.bloqueo.olvidar_escrito();
        state.bloqueo.fallo = true;
        refrescar_bloqueo(state);
        return;
    };
    state.bloqueo.comprobando = Some(comprobacion);
    refrescar_bloqueo(state);
    recoger_comprobacion(state);
}

// 0.1.0
fn mensaje_huella(state: &mut BookosComp, huella: bookos_shell::bloqueo::Huella) {
    if let Some(shell) = state.shell.as_mut() {
        shell.bloqueo_huella(huella);
    }
    state.needs_redraw = true;
}

// 0.1.0
// modified 0.2.3 -- vigilancia pasiva continua sobre fprintd sin timeout de 15 s
fn comprobar_huella(state: &mut BookosComp) {
    if !state.shell.as_ref().is_some_and(|s| s.esta_bloqueado())
        || !bookos_shell::Config::cargar().bloqueo_huella
        || state.bloqueo.huella_sin_lector
        || state.bloqueo.huella.is_some()
    {
        return;
    }
    let generacion = state.bloqueo_generacion;
    let usuario = crate::autenticar::usuario();
    state.bloqueo.huella = crate::autenticar::VigilanciaHuella::iniciar(
        &usuario,
        generacion,
        state.huella_canal.clone(),
    );
}

/// Procesa en el bucle del compositor los eventos del lector de huellas.
// 0.2.3
pub fn procesar_evento_huella(
    state: &mut BookosComp,
    generacion: u64,
    evento: crate::autenticar::EventoHuella,
) {
    use bookos_shell::bloqueo::Huella;
    use crate::autenticar::EventoHuella;
    if generacion != state.bloqueo_generacion
        || !state.shell.as_ref().is_some_and(|s| s.esta_bloqueado())
    {
        return;
    }
    match evento {
        EventoHuella::Listo => {
            // modificado en la 0.2.4 -- lo dice la huella dentro del campo.
            mensaje_huella(state, Huella::Lista);
        }
        EventoHuella::NoCoincide => {
            crate::salvapantallas::retirar(state);
            crate::backend::despertar_dpms(state);
            mensaje_huella(state, Huella::NoCoincide);
        }
        EventoHuella::ReintentarLectura => {
            crate::salvapantallas::retirar(state);
            crate::backend::despertar_dpms(state);
            mensaje_huella(
                state,
                Huella::Aviso(bookos_shell::t(
                    "Vuelve a colocar el dedo en el lector.",
                    "Place your finger on the reader again.",
                )),
            );
        }
        EventoHuella::Enfriamiento => {
            crate::salvapantallas::retirar(state);
            crate::backend::despertar_dpms(state);
            mensaje_huella(
                state,
                Huella::Aviso(bookos_shell::t(
                    "Huella no reconocida. Espera unos segundos o usa tu contraseña.",
                    "Fingerprint not recognized. Wait a few seconds or use your password.",
                )),
            );
        }
        EventoHuella::Coincide => {
            crate::salvapantallas::retirar(state);
            crate::backend::despertar_dpms(state);
            state.bloqueo.huella = None;
            mensaje_huella(state, Huella::Reconocida);
            if bookos_shell::tema::efectos_reducidos() {
                ejecutar(state, Accion::Desbloquear);
            } else {
                // Breve pausa (~210 ms) para que la animación verde de «Huella
                // reconocida» se vea completar antes de abrir el escritorio.
                use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
                let _ = state.loop_handle.insert_source(
                    Timer::from_duration(std::time::Duration::from_millis(210)),
                    move |_, _, state| {
                        if state.bloqueo_generacion == generacion
                            && state.shell.as_ref().is_some_and(|s| s.esta_bloqueado())
                        {
                            ejecutar(state, Accion::Desbloquear);
                        }
                        TimeoutAction::Drop
                    },
                );
            }
        }
        EventoHuella::SinLector => {
            state.bloqueo.huella = None;
            state.bloqueo.huella_sin_lector = true;
            tracing::info!("sin lector de huellas o sin huellas registradas: solo contraseña");
            // Vacío y no un mensaje: el campo ya dice «Introduce tu
            // contraseña para desbloquear» un poco más arriba.
            mensaje_huella(state, Huella::Callada);
        }
    }
}

/// Vuelve a pedir la huella al despertar con el bloqueo echado.
// 0.1.1
// modified 0.2.3 -- cancela la vigilancia previa al sueño y arranca una nueva
pub fn reanudar_huella(state: &mut BookosComp) {
    state.bloqueo.huella = None;
    state.bloqueo.huella_sin_lector = false;
    comprobar_huella(state);
}

/// Demora local frente a intentos repetidos. PAM conserva su propia política;
/// esta capa evita crear trabajadores sin límite desde la interfaz.
// 0.1.0
fn demora_reintento(fallos: u32) -> u64 {
    if fallos < 3 {
        0
    } else {
        (1_u64 << (fallos - 3).min(5)).min(30)
    }
}

/// Mira cada poco si el ayudante ya contestó.
///
/// Cada 10 ms. Eran 100, pero PAM contesta en unos 50 ms (medido, ver
/// `autenticar.rs`): con 100 la espera media del sondeo era tan larga como la
/// propia comprobación. Son unos cinco despertares por intento, no en reposo.
// 0.1.0
fn recoger_comprobacion(state: &mut BookosComp) {
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    const CADA: std::time::Duration = std::time::Duration::from_millis(10);
    let generacion = state.bloqueo_generacion;
    let result = state.loop_handle.insert_source(
        Timer::from_duration(CADA),
        move |_, _, state: &mut BookosComp| {
            if state.bloqueo_generacion != generacion {
                return TimeoutAction::Drop;
            }
            let Some(comprobacion) = state.bloqueo.comprobando.as_mut() else {
                return TimeoutAction::Drop;
            };
            match comprobacion.resultado().map(|v| v.correcto()) {
                None => TimeoutAction::ToDuration(CADA),
                Some(true) => {
                    ejecutar(state, Accion::Desbloquear);
                    TimeoutAction::Drop
                }
                Some(false) => {
                    // Lo escrito se borra al fallar, como en cualquier pantalla
                    // de acceso: reintentar con la mitad de una contraseña mal
                    // escrita solo alarga el fallo.
                    state.bloqueo.comprobando = None;
                    state.bloqueo.olvidar_escrito();
                    state.bloqueo.fallo = true;
                    state.bloqueo.fallos = state.bloqueo.fallos.saturating_add(1);
                    let demora = demora_reintento(state.bloqueo.fallos);
                    if demora > 0 {
                        state.bloqueo.reintentar_desde = Some(
                            std::time::Instant::now() + std::time::Duration::from_secs(demora),
                        );
                        let generacion = state.bloqueo_generacion;
                        let resultado = state.loop_handle.insert_source(
                            Timer::from_duration(std::time::Duration::from_secs(1)),
                            move |_, _, state| {
                                if state.bloqueo_generacion != generacion {
                                    return TimeoutAction::Drop;
                                }
                                let ahora = std::time::Instant::now();
                                if state
                                    .bloqueo
                                    .reintentar_desde
                                    .is_some_and(|hasta| hasta > ahora)
                                {
                                    refrescar_bloqueo(state);
                                    TimeoutAction::ToDuration(std::time::Duration::from_secs(1))
                                } else {
                                    state.bloqueo.reintentar_desde = None;
                                    state.bloqueo.fallo = false;
                                    refrescar_bloqueo(state);
                                    TimeoutAction::Drop
                                }
                            },
                        );
                        if let Err(err) = resultado {
                            tracing::warn!("no se pudo programar la espera del bloqueo: {err}");
                        }
                    }
                    refrescar_bloqueo(state);
                    TimeoutAction::Drop
                }
            }
        },
    );
    if let Err(err) = result {
        tracing::error!("no se pudo programar la recogida del bloqueo: {err}");
    }
}

/// Pone o quita el panel de diagnóstico, y con él su despertar por segundo.
///
/// El temporizador es la única fuente de sondeo que hay en el compositor y
/// existe **solo mientras el panel está a la vista**: sin él los números se
/// congelarían en cuanto el escritorio se quedara quieto, que es justo cuando
/// hace falta ver que están a cero. Al quitarlo se suelta.
// 0.1.0
fn diagnostico(state: &mut BookosComp) {
    let puesto = state
        .shell
        .as_mut()
        .map(|shell| shell.alternar_diagnostico())
        .unwrap_or(false);
    state.needs_redraw = true;
    if let Some(token) = state.tick_diagnostico.take() {
        state.loop_handle.remove(token);
    }
    if !puesto {
        tracing::info!("panel de diagnóstico quitado");
        return;
    }
    tracing::info!("panel de diagnóstico puesto (Meta+Alt+F)");
    let timer =
        smithay::reexports::calloop::timer::Timer::from_duration(std::time::Duration::from_secs(1));
    // El callback no hace nada por sí mismo: basta con que el bucle dé una
    // vuelta para que `post_dispatch` cierre la ventana de medida y le pase los
    // números al panel, que solo repinta si cambiaron.
    let r = state.loop_handle.insert_source(timer, |_, _, state| {
        if state
            .shell
            .as_ref()
            .is_some_and(|s| s.diagnostico_visible())
        {
            smithay::reexports::calloop::timer::TimeoutAction::ToDuration(
                std::time::Duration::from_secs(1),
            )
        } else {
            smithay::reexports::calloop::timer::TimeoutAction::Drop
        }
    });
    match r {
        Ok(token) => state.tick_diagnostico = Some(token),
        Err(err) => tracing::error!("no se pudo programar el tick del diagnóstico: {err}"),
    }
}

// 0.1.0
fn cerrar_ventana(state: &mut BookosComp) {
    let foco = state
        .seat
        .get_keyboard()
        .and_then(|kbd| kbd.current_focus())
        .and_then(|surface| state.window_for_surface(&surface));
    let Some(window) = foco else {
        return;
    };
    cerrar(&window);
}

/// Pide a una ventana que se cierre, sea nativa o de XWayland.
///
/// Es una petición, no una orden: el cliente puede enseñar un "¿guardar los
/// cambios?" y quedarse. Matar el proceso sería lo contrario de lo que espera
/// quien pulsa "Cerrar".
// 0.1.0
pub(crate) fn cerrar(window: &smithay::desktop::Window) {
    if let Some(toplevel) = window.toplevel() {
        toplevel.send_close();
        return;
    }
    if let Some(x11) = window.x11_surface()
        && let Err(err) = x11.close()
    {
        tracing::warn!("no se pudo cerrar la ventana X11: {err}");
    }
}

/// Arranca un programa como cliente de esta sesión.
///
/// Centralizado aquí porque los dos backends lo necesitan para el cliente
/// inicial y el atajo del terminal quiere exactamente el mismo entorno: si se
/// escribiera dos veces, tarde o temprano una de las copias se olvidaría de
/// quitar `DISPLAY` y el programa acabaría en el X11 del anfitrión.
/// Cuánto vale un vale de activación.
///
/// Sin plazo, una aplicación puede guardarse el suyo y saltar al frente media
/// hora después, que es el robo de foco que el protocolo venía a impedir.
/// Treinta segundos es lo que tarda en arrancar la peor de esta máquina.
pub const VALE_VALIDO: std::time::Duration = std::time::Duration::from_secs(30);

/// Enciende Orca si no corre y lo apaga si corre. Se mira el proceso y no
/// una bandera propia: Orca se puede arrancar o cerrar desde fuera (su
/// propio atajo, la terminal) y una bandera se desfasaría. También se guarda
/// en `screen-reader-enabled`, que es lo que lee el arranque de la sesión
/// para encenderlo solo la próxima vez.
// añadido en la 0.2.2
fn proceso_activo(nombre_objetivo: &str) -> bool {
    let Ok(proc_dir) = std::fs::read_dir("/proc") else {
        return false;
    };
    for entry in proc_dir.flatten() {
        let nombre = entry.file_name();
        if !nombre
            .to_str()
            .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm"))
            && comm.trim() == nombre_objetivo
        {
            return true;
        }
    }
    false
}

fn alternar_lector(state: &mut BookosComp) {
    let corriendo = proceso_activo("orca");
    let encender = !corriendo;
    // Sin `lanzar`: apuntaría `pkill` y `gsettings` como usos del launchpad.
    // Se recogen con los demás hijos para que no queden zombis.
    let ordenes = [
        if corriendo { "pkill -x orca" } else { "orca --replace" }.to_string(),
        format!("gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled {encender}"),
    ];
    for cmd in ordenes {
        match orden(state, &cmd).spawn() {
            Ok(hijo) => state.hijos.push(hijo),
            Err(err) => tracing::error!(cmd, "no se pudo lanzar: {err}"),
        }
    }
    tracing::info!(encender, "lector de pantalla");
    let texto = if encender {
        bookos_shell::t("Lector de pantalla activado", "Screen reader enabled")
    } else {
        bookos_shell::t("Lector de pantalla desactivado", "Screen reader disabled")
    };
    crate::notificaciones::mostrar_osd(state, "ojo", None, Some(texto.into()));
}

// 0.1.0
// modified 0.1.1 -- el entorno del hijo sale de orden(); avisa al dock y apunta el uso para el launchpad
pub fn lanzar(state: &mut BookosComp, cmd: &str) {
    lanzar_con(state, cmd, |_| {});
}

fn consultar_zenith(texto: &str) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind, Write};
    use std::os::unix::net::UnixStream;

    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "Falta XDG_RUNTIME_DIR"))?;
    let uid = unsafe { libc::getuid() };
    let ruta = std::path::PathBuf::from(dir).join(format!("bookos-assistant-{uid}.sock"));
    let mut datos = serde_json::to_vec(&serde_json::json!({"preguntar": texto}))?;
    datos.push(b'\n');
    if datos.len() > 4096 {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Consulta demasiado larga",
        ));
    }
    let mut canal = UnixStream::connect(ruta)?;
    canal.set_write_timeout(Some(std::time::Duration::from_millis(250)))?;
    canal.write_all(&datos)
}

/// Recoge procesos hijos ya terminados, guarda el nuevo hijo y, opcionalmente,
/// avisa al dock y apunta el uso para el launchpad.
pub fn registrar_hijo(
    state: &mut BookosComp,
    hijo: std::process::Child,
    cmd_dock: Option<&str>,
) {
    state
        .hijos
        .retain_mut(|h| !matches!(h.try_wait(), Ok(Some(_))));
    crate::vigia::aislar(hijo.id(), cmd_dock);
    state.hijos.push(hijo);
    if let Some(cmd) = cmd_dock {
        if state.shell.as_mut().is_some_and(|s| s.dock_lanzando(cmd)) {
            state.needs_redraw = true;
        }
        if let Err(err) = bookos_shell::sumar_uso(cmd) {
            tracing::warn!("no se pudo apuntar el uso de {cmd}: {err}");
        }
    }
}

/// Igual que [`lanzar`], permitiendo ajustar el `Command` (directorio inicial,
/// entorno extra, etc.) antes de arrancar el proceso hijo.
pub fn lanzar_con(
    state: &mut BookosComp,
    cmd: &str,
    ajustar: impl FnOnce(&mut std::process::Command),
) {
    // Los hijos ya terminados se recogen aquí, no con un manejador de SIGCHLD:
    // el bucle es de un solo hilo y esto no necesita señales ni dependencias.
    state
        .hijos
        .retain_mut(|hijo| !matches!(hijo.try_wait(), Ok(Some(_))));

    let mut comando = orden(state, cmd);
    ajustar(&mut comando);

    match comando.spawn() {
        Ok(hijo) => {
            tracing::info!(cmd, pid = hijo.id(), "cliente lanzado");
            registrar_hijo(state, hijo, Some(cmd));
        }
        Err(err) => tracing::error!(cmd, "no se pudo lanzar: {err}"),
    }
}

/// Lanza el programa del kiosko y avisa al bucle cuando termine.
///
/// Un hilo esperándolo, y no `try_wait` en `post_dispatch` como el resto de
/// hijos: el bucle duerme en epoll y no hay SIGCHLD que lo despierte. Si el
/// programa terminara después del último fotograma, nadie volvería a mirar y
/// el arranque se quedaría parado delante de una pantalla vacía.
// 0.1.1
pub fn lanzar_kiosko(state: &mut BookosComp, cmd: &str) -> anyhow::Result<()> {
    use smithay::reexports::calloop::channel;

    let mut comando = orden(state, cmd);
    if state.modo.es_greeter() {
        comando.env("BOOKOS_COMPOSITOR_ESCALA", "1");
        if bookos_relevo::disponible() {
            let base = std::env::var_os("XDG_RUNTIME_DIR")
                .or_else(|| std::env::var_os("HOME"))
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let ruta = base.join(format!("bookos-greeter-listo-{}", std::process::id()));
            let _ = std::fs::remove_file(&ruta);
            comando
                .env("BOOKOS_GREETER_RELEVO", "1")
                .env("BOOKOS_GREETER_LISTO", &ruta);
            state.greeter_listo_ruta = Some(ruta);
        }
    }
    let mut hijo = comando
        .spawn()
        .map_err(|err| anyhow::anyhow!("no se pudo lanzar {cmd}: {err}"))?;
    tracing::info!(cmd, pid = hijo.id(), "programa del kiosko lanzado");
    let (aviso, fuente) = channel::channel::<i32>();
    state
        .loop_handle
        .insert_source(fuente, |evento, _, state| {
            if let channel::Event::Msg(codigo) = evento
                && let crate::state::Modo::Kiosko { salida, .. } = &mut state.modo
            {
                *salida = Some(codigo);
            }
        })
        .map_err(|err| anyhow::anyhow!("insert_source(kiosko): {err}"))?;
    std::thread::Builder::new()
        .name("bookos-kiosko".into())
        .spawn(move || {
            // Matado por una señal no hay código: cuenta como fallo, que es lo
            // que tiene que decir el journal de la unidad.
            let codigo = match hijo.wait() {
                Ok(estado) => estado.code().unwrap_or(1),
                Err(err) => {
                    tracing::error!("no se pudo esperar al programa del kiosko: {err}");
                    1
                }
            };
            let _ = aviso.send(codigo);
        })?;
    Ok(())
}

/// Aplica al `Command` el entorno de sesión Wayland/XWayland, cursor y un vale
/// de activación nuevo (`XDG_ACTIVATION_TOKEN`).
pub fn configurar_entorno(state: &mut BookosComp, orden: &mut std::process::Command) {
    // El tema de cursor va en el entorno porque en Wayland **lo dibuja cada
    // cliente**: Qt y GTK cargan el tema ellos mismos y mandan su propia
    // superficie de cursor. Sin esto, el puntero cambia de aspecto según sobre
    // qué ventana esté — el nuestro sobre el escritorio y el de Adwaita sobre
    // una ventana GTK.
    let (tema, tamano) = state
        .cursor_theme
        .as_ref()
        .map(|t| (t.nombre().to_string(), t.tamano_logico().to_string()))
        .unwrap_or_default();

    // El vale de `xdg-activation` para lo que se lanza desde aquí. Es lo que
    // separa «una ventana ha aparecido» de «el usuario ha pedido esta ventana»:
    // sin él, o se enfoca todo lo que se mapea —y una notificación que abre una
    // ventana te quita el teclado— o no se enfoca nada, y pulsar en el dock
    // deja una ventana muerta delante.
    //
    // Va sin `serial` ni `surface`: no lo pide un cliente por un clic suyo, lo
    // emite el compositor porque el clic lo ha recibido él. `create_external_token`
    // existe justo para este caso y no dispara `token_created`.
    let vale = {
        use smithay::wayland::xdg_activation::XdgActivationTokenData;
        // Los que nadie usó se tiran aquí y no con un temporizador: un vale
        // caduca solo por el paso del tiempo, así que basta con barrer cuando
        // se crea el siguiente. Una aplicación que no arranca, o que arranca y
        // no lo gasta, dejaría el suyo en el mapa para siempre.
        state
            .activacion_state
            .retain_tokens(|_, datos| datos.timestamp.elapsed() < VALE_VALIDO);
        let (token, _) = state
            .activacion_state
            .create_external_token(XdgActivationTokenData::default());
        token.as_str().to_string()
    };

    orden
        .env("WAYLAND_DISPLAY", &state.socket_name)
        .env("XCURSOR_THEME", tema)
        .env("XCURSOR_SIZE", tamano)
        // El nombre de la variable lo fija el protocolo; los toolkits la leen y
        // la borran del entorno para que no la hereden sus propios hijos.
        .env("XDG_ACTIVATION_TOKEN", &vale)
        // La de X11, que es la misma idea con otro nombre. XWayland la traduce,
        // así que una aplicación X11 lanzada del dock también llega enfocada.
        .env("DESKTOP_STARTUP_ID", &vale);
    // Qt 6 saca el tamaño de las fuentes de aquí. Al 100 % no se pone: así las
    // aplicaciones Qt siguen con el DPI de la pantalla, como hasta ahora.
    // añadido en la 0.2.3
    if state.texto_tamano != 100 {
        orden.env("QT_FONT_DPI", (96 * state.texto_tamano / 100).to_string());
    }
    // DISPLAY solo si XWayland ya contestó. Ponerlo antes es peor que no
    // ponerlo: una aplicación que sabe hablar los dos protocolos prefiere X11
    // en cuanto ve un DISPLAY, y acabaría yendo por el camino largo hacia un
    // servidor que todavía no escucha.
    match state.display_x11 {
        Some(n) => orden.env("DISPLAY", format!(":{n}")),
        None => orden.env_remove("DISPLAY"),
    };
}

/// Construye un `Command` directo al ejecutable (sin pasar por `/bin/sh`)
/// con todo el entorno Wayland/XWayland de esta sesión.
pub fn comando_directo(
    state: &mut BookosComp,
    programa: &str,
    argumentos: &[String],
) -> std::process::Command {
    let mut orden = std::process::Command::new(programa);
    orden.args(argumentos);
    configurar_entorno(state, &mut orden);
    orden
}

/// La orden para lanzar `cmd` dentro de la sesión, con el entorno que necesita
/// para encontrar este compositor.
// 0.1.1
pub fn orden(state: &mut BookosComp, cmd: &str) -> std::process::Command {
    // `sh -c` para que valga cualquier cosa que se escriba en BOOKOS_TERMINAL,
    // con sus argumentos; `exec` evita dejar un shell de más colgando.
    //
    // Pero **solo con un comando suelto**: `exec A || B` no ejecuta B si A no
    // existe, porque `exec` con un programa inexistente termina el shell antes
    // de llegar al `||`. Así se quedaron sin funcionar las entradas del menú que
    // llevan respaldo — el log decía "exec: bookos-about: no encontrado" y ahí
    // se acababa. Cuando hay encadenado, el shell se queda de padre.
    let linea = if cmd.contains("||") || cmd.contains("&&") || cmd.contains(';') {
        cmd.to_string()
    } else {
        format!("exec {cmd}")
    };
    let mut orden = std::process::Command::new("/bin/sh");
    orden.arg("-c").arg(linea);
    configurar_entorno(state, &mut orden);
    orden
}

/// El keysym de la tecla de encendido. Como los demás `XF86`, a mano: su valor
/// está fijado desde hace treinta años y no depende de cómo lo llame la versión
/// de turno de la biblioteca de teclado.
const XF86_ENCENDIDO: u32 = 0x1008FF2A;

/// Pide a logind que **no** atienda el botón de encendido mientras corra el
/// compositor. Sin esto logind lo ve antes que nadie y apaga la máquina en el
/// acto (`HandlePowerKey=poweroff` es su valor por defecto), y el diálogo de
/// energía no llega a salir. Con el inhibidor `block` la tecla llega aquí como
/// `XF86PowerOff`, y al terminar la sesión el descriptor se cierra y logind
/// recupera el botón, sin tocar `/etc` ni las demás sesiones.
///
/// El descriptor lo guarda un hilo que no acaba nunca: el inhibidor vive lo que
/// viva el descriptor, y el hilo evita tener que colgarlo del estado.
// 0.1.0
pub fn inhibir_boton_de_encendido() {
    let fd = zbus::blocking::Connection::system().and_then(|conexion| {
        conexion
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &(
                    "handle-power-key",
                    "BookOS",
                    bookos_shell::t(
                "El botón de encendido abre el diálogo de energía",
                "Power key opens the power dialog",
            ),
                    "block",
                ),
            )
            .and_then(|respuesta| respuesta.body().deserialize::<zbus::zvariant::OwnedFd>())
    });
    match fd {
        Ok(fd) => {
            let _ = std::thread::Builder::new()
                .name("bookos-inhibidor".into())
                .spawn(move || {
                    let _fd = fd;
                    loop {
                        std::thread::park();
                    }
                });
        }
        Err(err) => tracing::warn!("logind no suelta el botón de encendido: {err}"),
    }
}

/// Abre el diálogo de energía, o lo cierra si ya estaba: pulsar dos veces el
/// botón de encendido tiene que dejar el escritorio como estaba, no apilar
/// diálogos.
// 0.1.0
fn alternar_dialogo_energia(state: &mut BookosComp) {
    let Some(shell) = state.shell.as_mut() else {
        return;
    };
    if shell.emergente_nombre() == Some("apagar") {
        shell.cerrar_emergente();
    } else {
        shell.abrir_de_widget("apagar");
    }
    state.needs_redraw = true;
}

/// Abre la tarjeta que cuelga de un widget del panel, o la cierra si ya estaba,
/// igual que un clic en el widget. `nombre` es el de la emergente y `widget` el
/// del panel que la abre.
///
/// Con el panel apartado por una ventana, el clic ya trae el cursor al borde y
/// eso lo vuelve a sacar; un atajo no, y la tarjeta salía colgando de una barra
/// que no se veía. Por eso se revisan las barras al abrir: una tarjeta abierta
/// retiene la suya (`retenida_por_emergente`).
// 0.1.0
fn alternar_tarjeta_del_panel(state: &mut BookosComp, nombre: &str, widget: &'static str) {
    crate::extras::toque_fuera(state);
    let Some(shell) = state.shell.as_mut() else {
        return;
    };
    match shell.emergente_nombre() {
        Some(abierta) if abierta == nombre => {
            shell.cerrar_emergente();
        }
        Some(_) => shell.cambiar_a_widget(widget),
        None => shell.abrir_de_widget(widget),
    }
    state.revisar_barras();
    state.needs_redraw = true;
}

// 0.1.0
fn marcar_bloqueo_sesion(bloqueada: bool) {
    if let Some(path) = std::env::var_os("BOOKOS_SESSION_LOCK_FILE") {
        if bloqueada {
            // Eliminar el permiso de recuperación antes de bloquear. La
            // ausencia del fichero se interpreta como bloqueado (fail closed).
            if let Err(err) = std::fs::remove_file(path)
                && err.kind() != std::io::ErrorKind::NotFound
            {
                tracing::error!("no se pudo proteger la recuperación: {err}");
                // EX_NOPERM: el supervisor obliga a volver al login,
                // incluso si quedó un marcador «unlocked» antiguo.
                std::process::exit(77);
            }
        } else if let Err(err) = std::fs::write(path, "unlocked") {
            tracing::warn!("la recuperación requerirá iniciar sesión: {err}");
        }
    }
}

// modified 0.1.1 -- el bloqueo sin sonido pasa a echar_bloqueo
fn bloquear(state: &mut BookosComp) {
    if echar_bloqueo(state) {
        crate::multimedia::sonar_interfaz(state, "screen-lock");
    }
}

/// `true` si lo ha echado ahora; `false` si ya estaba puesto.
// 0.1.1
fn echar_bloqueo(state: &mut BookosComp) -> bool {
    echar_bloqueo_con(state, true)
}

/// Igual que [`echar_bloqueo`], pero permite omitir la activación inmediata de
/// `fprintd` cuando se bloquea justo antes de suspender (el sensor USB se
/// armará al reanudar en `reanudar_huella`).
// añadido en la 0.2.3
fn echar_bloqueo_con(state: &mut BookosComp, con_huella: bool) -> bool {
    state.captura_tecla = None;
    crate::salvapantallas::retirar(state);
    if state.shell.as_ref().is_some_and(|s| s.esta_bloqueado()) {
        return false;
    }
    // modificado en la 0.2.0 -- levantar los dedos bajo el bloqueo se filtra; no puede quedar un gesto sujeto.
    state.gestos = crate::gestos::Gestos::default();
    #[cfg(feature = "udev")]
    {
        state.cinco_dedos = crate::cinco_dedos::Cinco::default();
    }
    crate::escritorios::terminar_todos(state);
    if state.cuentagotas {
        crate::cuentagotas::cancelar(state);
    }
    state.cuentagotas_clic = false;
    state.decoracion.pulsado = None;
    state.decoracion.señalado = None;
    // añadido en la 0.2.0 -- una liberación posterior al bloqueo no puede confirmar el botón anterior.
    crate::input::toque_cancelar(state, state.start_time.elapsed().as_millis() as u32);
    crate::multitarea_tactil::cancelar(state);
    crate::extras::toque_fuera(state);
    marcar_bloqueo_sesion(true);
    // Lo que estuviera abierto se cierra antes de echar el bloqueo. El
    // conmutador y la vista de escritorios componen ventanas vivas, y la
    // captura se queda el teclado: por inactividad, o al cerrar la tapa con
    // uno de ellos abierto, salían encima del candado y lo que se tecleaba
    // como contraseña iba a la captura. Un arrastre a medias seguía moviendo
    // la ventana bajo el candado, y al desbloquear la llevaba pegada al cursor.
    // Sin el viaje de vuelta: con el candado ya puesto no se vería.
    state.conmutador_pegado = false;
    state.conmutador_salida = None;
    state.conmutador_entrada = None;
    state.exposicion_gesto = None;
    state.exposicion_salida_escritorio = None;
    state.exposicion_escritorio_sujeto = false;
    state.arrastre_exposicion = None;
    state.exposicion_desplazamiento_x.fijar(0.0);
    ejecutar(state, Accion::ConmutarCancelar);
    if let Some(shell) = state.shell.as_mut() {
        shell.cerrar_emergente();
        shell.cerrar_captura();
        shell.cancelar_gestos();
    }
    crate::teclado::retirar(state);
    if let Some(kb) = state.seat.get_keyboard() {
        kb.set_focus(state, None, SERIAL_COUNTER.next_serial());
    }
    if let Some(mini) = state.miniatura_captura.as_mut() {
        mini.cancelar_apertura(std::time::Instant::now());
    }
    crate::input::cursor_de_captura(state);
    state.soltar_arrastre();
    crate::input::soltar_escritorio(state);
    state.arrastre_vista = None;
    state.revisar_barras();
    if let Some(token) = state.tick_bloqueo.take() {
        state.loop_handle.remove(token);
    }
    let pantalla = state.pantalla_logica();
    let hora = bookos_shell::Shell::hora_bloqueo();
    let fecha = bookos_shell::Shell::fecha_bloqueo();
    let caps_lock = state
        .seat
        .get_keyboard()
        .is_some_and(|k| k.modifier_state().caps_lock);
    if let Some(shell) = state.shell.as_mut() {
        shell.bloquear(hora, fecha, pantalla);
        shell.bloqueo_caps_lock(caps_lock);
    }
    tintar_bloqueo(state);
    // Sin mover el ratón no hay `motion` que haga el `leave`, y la ventana
    // que estaba señalada conservaría su cursor sobre el bloqueo.
    liberar_puntero_para_capa(state);
    // El bloqueo ya está puesto antes de preguntar por MPRIS: un reproductor
    // lento nunca puede retrasar la barrera de seguridad ni el primer frame.
    state.bloqueo_generacion = state.bloqueo_generacion.wrapping_add(1);
    if con_huella {
        comprobar_huella(state);
        if state.dpms_encendido {
            leer_medios_bloqueo(state);
            programar_medios_bloqueo(state);
        } else {
            cancelar_medios_bloqueo(state);
        }
        crate::backend::programar_dpms_bloqueo(state);
        crate::backend::programar_suspension_inactividad(state);
    } else {
        cancelar_medios_bloqueo(state);
    }
    tracing::info!("bloqueo echado");
    state.needs_redraw = true;
    true
}

/// Reloj y fila de estado en blanco o en oscuro, según la foto de detrás.
// añadido en la 0.2.4
pub(crate) fn tintar_bloqueo(state: &mut BookosComp) {
    if let (Some(fondo), Some(shell)) = (state.fondo.as_ref(), state.shell.as_mut())
        && shell.bloqueo_tintar(fondo)
    {
        state.needs_redraw = true;
    }
}

/// Cancela el segundero de lectura MPRIS del bloqueo si sigue activo.
// añadido en la 0.2.3
pub(crate) fn cancelar_medios_bloqueo(state: &mut BookosComp) {
    if let Some(token) = state.tick_medios_bloqueo.take() {
        state.loop_handle.remove(token);
    }
}

/// Programa la relectura periódica de MPRIS mientras la pantalla de bloqueo
/// esté bloqueada y con el panel encendido.
// añadido en la 0.2.3
pub(crate) fn programar_medios_bloqueo(state: &mut BookosComp) {
    cancelar_medios_bloqueo(state);
    if !state.dpms_encendido || !state.shell.as_ref().is_some_and(|s| s.esta_bloqueado()) {
        return;
    }
    use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
    const CADA_MEDIOS_ACTIVO: std::time::Duration = std::time::Duration::from_secs(1);
    const CADA_MEDIOS_REPOSO: std::time::Duration = std::time::Duration::from_secs(5);
    let generacion = state.bloqueo_generacion;
    match state.loop_handle.insert_source(
        Timer::from_duration(CADA_MEDIOS_ACTIVO),
        move |_, _, state: &mut BookosComp| {
            if state.bloqueo_generacion != generacion
                || !state.dpms_encendido
                || !state.shell.as_ref().is_some_and(|s| s.esta_bloqueado())
            {
                state.tick_medios_bloqueo = None;
                return TimeoutAction::Drop;
            }
            leer_medios_bloqueo(state);
            let intervalo = if state
                .shell
                .as_ref()
                .is_some_and(|s| s.bloqueo_medios_activos())
            {
                CADA_MEDIOS_ACTIVO
            } else {
                CADA_MEDIOS_REPOSO
            };
            TimeoutAction::ToDuration(intervalo)
        },
    ) {
        Ok(token) => state.tick_medios_bloqueo = Some(token),
        Err(err) => tracing::warn!("sin relectura de la música del bloqueo: {err}"),
    }
}

/// Prepara el compositor antes de suspender o hibernar: echa el bloqueo sin
/// arrancar `fprintd`, apaga DPMS, cancela el segundero de medios y extrae
/// cualquier vigilancia de huella viva para cerrarla antes del freeze.
// añadido en la 0.2.3
pub(crate) fn preparar_para_dormir(
    state: &mut BookosComp,
) -> Option<crate::autenticar::VigilanciaHuella> {
    echar_bloqueo_con(state, false);
    state.bloqueo_generacion = state.bloqueo_generacion.wrapping_add(1);
    state.bloqueo.comprobando = None;
    state.bloqueo.olvidar_escrito();
    crate::backend::cancelar_suspension_inactividad(state);
    cancelar_medios_bloqueo(state);
    crate::backend::apagar_dpms(state);
    let huella = state.bloqueo.huella.take();
    if let Some(ref h) = huella {
        h.cancelar();
    }
    huella
}

/// Lee MPRIS en un hilo y entrega el resultado al bloqueo por el canal. Una
/// lectura son varios `busctl`; si la anterior aún no ha vuelto (un
/// reproductor que tarda en contestar) no se lanza otra encima.
// añadido en la 0.2.3
fn leer_medios_bloqueo(state: &BookosComp) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static LEYENDO: AtomicBool = AtomicBool::new(false);
    if LEYENDO.swap(true, Ordering::AcqRel) {
        return;
    }
    let generacion = state.bloqueo_generacion;
    let canal = state.medios_bloqueo.clone();
    let lanzado = std::thread::Builder::new()
        .name("bookos-lock-media".into())
        .spawn(move || {
            // Un móvil pausado se queda en el bus indefinidamente y la tarjeta
            // salía en cada bloqueo con la canción de hace horas.
            let sonando = bookos_shell::medios::Sonando::leer()
                .filter(|s| s.reproduciendo || !s.es_de_movil());
            // Solo BookOS Player: con otro reproductor la tarjeta lleva los
            // tres mandos, y serían dos `busctl` más por segundo para nada.
            let modos = sonando
                .as_ref()
                .filter(|s| s.bus == "org.mpris.MediaPlayer2.bookosplayer")
                .map_or((None, None), |s| bookos_shell::medios::modos(&s.bus));
            LEYENDO.store(false, Ordering::Release);
            let _ = canal.send((generacion, (sonando, modos)));
        });
    if let Err(err) = lanzado {
        LEYENDO.store(false, Ordering::Release);
        tracing::warn!("no se pudo consultar MPRIS para el bloqueo: {err}");
    }
}

/// Da el foco de teclado a la ventana que quede más arriba.
///
/// Se llama al destruirse un toplevel: sin esto el foco se queda apuntando a la
/// superficie muerta y las ventanas que siguen abiertas no reciben teclas.
// 0.1.0
// modified 0.1.1 -- no da el foco a una pestaña oculta de un grupo
// modified 0.2.0 -- solo actúa si quien tenía el teclado es la que se ha ido
pub fn refocalizar(state: &mut BookosComp) {
    // Se llama por **cualquier** ventana que muere o se desmapea, también un
    // tooltip de X11 o una ventana de fondo. Si el teclado sigue en una
    // ventana viva del `Space`, no hay nada que heredar: repartirlo de nuevo
    // se lo daba a la de más arriba, que con una «siempre encima» o con un
    // menú X11 abierto no es la que se estaba usando.
    let foco_vivo = state
        .seat
        .get_keyboard()
        .and_then(|kbd| kbd.current_focus())
        .and_then(|s| state.window_for_surface(&s))
        .is_some_and(|w| w.alive());
    if foco_vivo {
        return;
    }
    // `alive()` porque la ventana destruida sigue mapeada en el espacio hasta
    // el siguiente `refresh()`: sin filtrarla se le devolvería el foco al
    // muerto. Las override-redirect (menús y tooltips de X11) están en el
    // `Space` para dibujarse, pero no son ventanas a las que dar el foco.
    let heredera = state
        .space
        .elements()
        .rfind(|w| {
            w.alive()
                && crate::multitarea::visible(state, w)
                && !w.x11_surface().is_some_and(|x| x.is_override_redirect())
        })
        .cloned();
    match heredera {
        // Por `enfocar` y no por `set_focus` a secas: la ventana que hereda el
        // foco también tiene que enterarse de que ahora está activa, o se queda
        // dibujándose con la barra de título apagada.
        Some(window) => state.enfocar(&window),
        None => {
            if let Some(kbd) = state.seat.get_keyboard() {
                kbd.set_focus(state, None, SERIAL_COUNTER.next_serial());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mods(alt: bool, logo: bool, shift: bool, ctrl: bool) -> ModifiersState {
        ModifiersState {
            alt,
            logo,
            shift,
            ctrl,
            ..Default::default()
        }
    }

    /// Alt+Tab y Meta+Tab abren el conmutador, y con Mayús va al revés.
    ///
    /// Si esto pasa y el atajo no responde en la máquina, la tecla no está
    /// llegando: anidado, el compositor de debajo se queda con Alt+Tab.
    #[test]
    fn el_tabulador_con_modificador_conmuta() {
        use bookos_shell::conmutador::Modo;
        let tab = keysyms::KEY_Tab;
        assert_eq!(
            conmutador_de(tab, &mods(true, false, false, false)),
            Some(Accion::Conmutar(Modo::Aplicaciones, 1)),
            "Alt+Tab"
        );
        assert_eq!(
            conmutador_de(tab, &mods(false, true, false, false)),
            Some(Accion::Conmutar(Modo::Ventanas, 1)),
            "Meta+Tab"
        );
        assert_eq!(
            conmutador_de(tab, &mods(true, false, true, false)),
            Some(Accion::Conmutar(Modo::Aplicaciones, -1)),
            "Alt+Mayús+Tab va hacia atrás"
        );
        // Y con Mayús, xkb entrega otro keysym: tiene que valer igual.
        assert_eq!(
            conmutador_de(keysyms::KEY_ISO_Left_Tab, &mods(true, false, true, false)),
            Some(Accion::Conmutar(Modo::Aplicaciones, -1)),
            "ISO_Left_Tab es el mismo gesto"
        );
    }

    /// Un tabulador sin modificador es del cliente —se escribe—, y con Ctrl es
    /// de otra cosa.
    #[test]
    fn el_tabulador_solo_no_es_del_compositor() {
        let tab = keysyms::KEY_Tab;
        assert_eq!(conmutador_de(tab, &mods(false, false, false, false)), None);
        assert_eq!(
            conmutador_de(tab, &mods(true, false, false, true)),
            None,
            "Ctrl+Alt+Tab"
        );
        assert_eq!(
            conmutador_de(tab, &mods(true, true, false, false)),
            None,
            "Alt+Meta+Tab"
        );
        assert_eq!(
            conmutador_de(keysyms::KEY_a, &mods(true, false, false, false)),
            None
        );
    }

    #[test]
    fn reconoce_las_variantes_de_la_tecla_de_pantalla() {
        assert!(es_tecla_de_pantalla(keysyms::KEY_XF86Display, 0));
        assert!(es_tecla_de_pantalla(0x1008_11AF, 0));
        assert!(es_tecla_de_pantalla(0, 227 + 8));
        assert!(es_tecla_de_pantalla(0, 431 + 8));
        assert!(!es_tecla_de_pantalla(keysyms::KEY_F4, 62));
    }

    #[test]
    fn reconoce_las_teclas_de_ajustes() {
        assert!(es_tecla_de_ajustes(0x1008_FF41, 0));
        assert!(es_tecla_de_ajustes(0x1008_FF81, 0));
        assert!(es_tecla_de_ajustes(0, 148 + 8));
        assert!(es_tecla_de_ajustes(0, 171 + 8));
        assert!(!es_tecla_de_ajustes(keysyms::KEY_F1, 67));
    }

    #[test]
    fn los_reintentos_de_bloqueo_tienen_espera_acotada() {
        assert_eq!(demora_reintento(0), 0);
        assert_eq!(demora_reintento(2), 0);
        assert_eq!(demora_reintento(3), 1);
        assert_eq!(demora_reintento(4), 2);
        assert_eq!(demora_reintento(5), 4);
        assert_eq!(demora_reintento(8), 30);
        assert_eq!(demora_reintento(u32::MAX), 30);
    }

    #[test]
    fn detectar_proceso_inexistente_devuelve_false() {
        assert!(!proceso_activo("__bookos_inexistente__"));
    }

    #[test]
    fn wf_recorder_pantalla_completa_y_region_construyen_args_validos() {
        use bookos_shell::captura::AudioGrabacion;
        let ruta = std::path::Path::new("/tmp/grabacion.mp4");
        let caps_av1 = CapacidadesGrabacion {
            vaapi_h264: false,
            vaapi_av1: true,
            libx264: false,
            libopenh264: true,
            libvpx_vp9: true,
            aac: true,
        };

        // Pantalla completa con redondeo fraccional 1.75x (1645x1028 vs 1646x1029)
        let args_full = construir_args_wf_recorder(
            ruta,
            Some("eDP-1"),
            (0, 0, 1646, 1029),
            (0, 0, 1645, 1028),
            AudioGrabacion::Mic,
            None,
            caps_av1,
        );
        assert!(!args_full.contains(&"-g".to_string()));
        assert!(args_full.windows(2).any(|w| w == ["-o", "eDP-1"]));
        assert!(args_full.windows(2).any(|w| w == ["-c", "av1_vaapi"]));
        assert!(args_full.windows(2).any(|w| w == ["-d", "/dev/dri/renderD128"]));
        assert!(args_full.contains(&"-a".to_string()));
        assert!(args_full.windows(2).any(|w| w == ["-C", "aac"]));

        // Si h264_vaapi está disponible, tiene prioridad sobre av1_vaapi
        let caps_h264_vaapi = CapacidadesGrabacion {
            vaapi_h264: true,
            ..caps_av1
        };
        let args_vaapi_h264 = construir_args_wf_recorder(
            ruta,
            Some("eDP-1"),
            (0, 0, 1920, 1080),
            (0, 0, 1920, 1080),
            AudioGrabacion::Ninguno,
            None,
            caps_h264_vaapi,
        );
        assert!(args_vaapi_h264.windows(2).any(|w| w == ["-c", "h264_vaapi"]));
        assert!(!args_vaapi_h264.contains(&"-a".to_string()));

        // Región parcial: fuerza -g con offset de salida, --no-dmabuf y encoder CPU rápido
        let args_reg = construir_args_wf_recorder(
            ruta,
            Some("DP-1"),
            (1920, 0, 1920, 1080),
            (100, 120, 400, 300),
            AudioGrabacion::Sistema,
            Some("alsa_output.pci.stereo"),
            caps_av1,
        );
        assert!(args_reg.windows(2).any(|w| w == ["-g", "2020,120 400x300"]));
        assert!(args_reg.contains(&"--no-dmabuf".to_string()));
        assert!(args_reg.windows(2).any(|w| w == ["-c", "libopenh264"]));
        assert!(args_reg.contains(&"--audio=alsa_output.pci.stereo.monitor".to_string()));
        assert!(args_reg.windows(2).any(|w| w == ["-C", "aac"]));

        // Sin x264 ni openh264, usa libvpx-vp9 en modo realtime
        let caps_vp9 = CapacidadesGrabacion {
            vaapi_h264: false,
            vaapi_av1: false,
            libx264: false,
            libopenh264: false,
            libvpx_vp9: true,
            aac: false,
        };
        let args_vp9 = construir_args_wf_recorder(
            ruta,
            None,
            (0, 0, 1920, 1080),
            (10, 10, 200, 200),
            AudioGrabacion::Ambos,
            None,
            caps_vp9,
        );
        assert!(args_vp9.windows(2).any(|w| w == ["-c", "libvpx-vp9"]));
        assert!(args_vp9.windows(2).any(|w| w == ["-p", "deadline=realtime"]));
        assert!(args_vp9.windows(2).any(|w| w == ["-p", "cpu-used=8"]));
        assert!(args_vp9.contains(&"-a".to_string()));
        assert!(!args_vp9.contains(&"-C".to_string()));
    }
}

//! Grupos de trabajo y familias de diálogos. Las pestañas permanecen mapeadas
//! para conservar sus escritorios y su ciclo de vida, pero solo la activa se
//! dibuja y recibe entrada.

use smithay::desktop::Window;
use smithay::utils::{IsAlive, Logical, Point, Rectangle};
use smithay::wayland::seat::WaylandFocus;

use crate::state::BookosComp;
use crate::ventanas::{self, Duena};

const SEPARADOR: i32 = 8;

/// Hasta dónde tiran del divisor los tercios y la mitad, en fracción del área.
/// Con 0,06 quedan huecos entre uno y otro: quien quiera un 60/40 lo tiene.
// añadido en la 0.2.4
const IMAN: f64 = 0.06;

/// Soltar el divisor más allá de aquí cierra la pareja y deja la otra sola.
// añadido en la 0.2.4
const FUERA: f64 = 0.12;

// añadido en la 0.2.4
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eje {
    /// Una al lado de la otra.
    Columnas,
    /// Una encima de la otra.
    Filas,
}

impl Eje {
    fn largo(self, area: Rectangle<i32, Logical>) -> i32 {
        match self {
            Eje::Columnas => area.size.w,
            Eje::Filas => area.size.h,
        }
    }

    fn inicio(self, area: Rectangle<i32, Logical>) -> i32 {
        match self {
            Eje::Columnas => area.loc.x,
            Eje::Filas => area.loc.y,
        }
    }

    pub fn de(self, punto: Point<f64, Logical>) -> f64 {
        match self {
            Eje::Columnas => punto.x,
            Eje::Filas => punto.y,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub enum Disposicion {
    Lados(Eje, f64),
    Pestanas(usize),
}

#[derive(Debug)]
pub struct Grupo {
    ventanas: Vec<(Window, Rectangle<i32, Logical>)>,
    disposicion: Disposicion,
    area: Rectangle<i32, Logical>,
    area_salida: Rectangle<i32, Logical>,
    separador_id: smithay::backend::renderer::element::Id,
}

impl Grupo {
    // añadido en la 0.2.4
    fn paneles(&self, eje: Eje, proporcion: f64) -> [Rectangle<i32, Logical>; 2] {
        reparto(
            self.area,
            eje,
            proporcion,
            [
                minimo(&self.ventanas[0].0, eje),
                minimo(&self.ventanas[1].0, eje),
            ],
        )
    }
}

// añadido en la 0.2.4
#[derive(Debug, Clone)]
struct Separador {
    ventana: Window,
    desfase: f64,
    del_cliente: bool,
    movido: bool,
}

#[derive(Debug, Default)]
pub struct Multitarea {
    grupos: Vec<Grupo>,
    separador: Option<Separador>,
    /// Los grupos lado a lado que se deshicieron al maximizar una de sus
    /// ventanas, con esa ventana. Al restaurarla se rehacen: sin esto había que
    /// volver a arrastrar la otra al borde.
    aparcados: Vec<(Window, Grupo)>,
    pub clic_consumido: bool,
}

// 0.1.1
pub fn raiz(state: &BookosComp, window: &Window) -> Window {
    match ventanas::duena(state, window) {
        Some(Duena::Padre(padre)) => padre,
        Some(Duena::Proceso(_)) | None => window.clone(),
    }
}

// 0.1.1
fn indice(state: &BookosComp, window: &Window) -> Option<usize> {
    if state.multitarea.grupos.is_empty() {
        return None;
    }
    let raiz = raiz(state, window);
    state
        .multitarea
        .grupos
        .iter()
        .position(|g| g.ventanas.iter().any(|(w, _)| *w == raiz))
}

// 0.1.1
pub fn agrupada(state: &BookosComp, window: &Window) -> bool {
    indice(state, window).is_some()
}

/// ¿Reparte la pantalla con otra, en vez de compartir pestañas?
// añadido en la 0.2.4
pub fn dividida(state: &BookosComp, window: &Window) -> bool {
    indice(state, window).is_some_and(|i| {
        matches!(
            state.multitarea.grupos[i].disposicion,
            Disposicion::Lados(..)
        )
    })
}

// 0.1.1
pub fn misma_unidad(state: &BookosComp, a: &Window, b: &Window) -> bool {
    raiz(state, a) == raiz(state, b)
        || indice(state, a).is_some_and(|i| Some(i) == indice(state, b))
}

// 0.1.1
pub fn visible(state: &BookosComp, window: &Window) -> bool {
    let Some(i) = indice(state, window) else {
        return true;
    };
    let grupo = &state.multitarea.grupos[i];
    match grupo.disposicion {
        Disposicion::Lados(..) => true,
        Disposicion::Pestanas(activa) => grupo
            .ventanas
            .get(activa)
            .is_some_and(|(w, _)| *w == raiz(state, window)),
    }
}

// 0.1.1
pub fn familia(state: &BookosComp, window: &Window) -> Vec<Window> {
    state
        .space
        .elements()
        .filter(|w| w.alive() && misma_unidad(state, window, w))
        .cloned()
        .collect()
}

// 0.1.1
pub fn candidata(state: &BookosComp, window: &Window) -> Option<Window> {
    candidatas(state, window).into_iter().next()
}

/// Con quién puede compartir pantalla `window`, de la más reciente a la más
/// antigua.
// añadido en la 0.2.4
pub fn candidatas(state: &BookosComp, window: &Window) -> Vec<Window> {
    let mut ventanas: Vec<_> = state
        .space
        .elements()
        .filter(|w| w.alive() && ventanas::colocada(w) && !ventanas::completa(w))
        .filter(|w| raiz(state, w) == **w && !misma_unidad(state, window, w))
        .filter(|w| {
            crate::escritorios::salida_de(state, w) == crate::escritorios::salida_de(state, window)
        })
        .cloned()
        .collect();
    ventanas.sort_by_key(|w| std::cmp::Reverse(ventanas::enfocada_en(w)));
    ventanas
}

/// `otra` va primero —a la izquierda o arriba— y `window` después. Sin eje, en
/// pestañas.
// modified 0.1.1 -- la barra del grupo ya no se pone aquí, la decide recolocar
// modificado en la 0.2.4 -- recibe el eje en vez de un booleano
pub fn unir(state: &mut BookosComp, window: &Window, otra: &Window, eje: Option<Eje>) {
    if misma_unidad(state, window, otra) {
        return;
    }
    let window = raiz(state, window);
    let otra = raiz(state, otra);
    if window == otra || ventanas::completa(&window) || ventanas::completa(&otra) {
        return;
    }
    // Un grupo lateral tiene dos paneles; al añadir más aplicaciones se usan
    // pestañas para que ningún panel acabe reducido a una columna ilegible.
    let mut miembros = Vec::new();
    for w in [&otra, &window] {
        if let Some(i) = indice(state, w) {
            let grupo = state.multitarea.grupos.remove(i);
            miembros.extend(grupo.ventanas);
        } else if let Some(loc) = state.space.element_location(w) {
            miembros.push((w.clone(), Rectangle::new(loc, w.geometry().size)));
        }
    }
    if miembros.len() < 2 {
        return;
    }
    for (w, _) in &miembros {
        ventanas::soltar_encaje(w);
    }
    let disposicion = match eje {
        Some(eje) if miembros.len() == 2 => Disposicion::Lados(eje, 0.5),
        _ => Disposicion::Pestanas(miembros.len() - 1),
    };
    let area = state.work_area();
    state.multitarea.grupos.push(Grupo {
        ventanas: miembros,
        disposicion,
        area,
        area_salida: area,
        separador_id: smithay::backend::renderer::element::Id::new(),
    });
    recolocar(state, state.multitarea.grupos.len() - 1);
    state.enfocar(&window);
}

/// Deshace el grupo lado a lado de `window` guardándolo para
/// [`desaparcar`]. La otra se queda en su mitad. `false` si no estaba en uno.
// 0.1.1
pub fn aparcar(state: &mut BookosComp, window: &Window) -> bool {
    let window = raiz(state, window);
    let Some(i) = indice(state, &window) else {
        return false;
    };
    if !matches!(
        state.multitarea.grupos[i].disposicion,
        Disposicion::Lados(..)
    ) {
        return false;
    }
    let grupo = state.multitarea.grupos.remove(i);
    state.multitarea.aparcados.retain(|(w, _)| *w != window);
    state.multitarea.aparcados.push((window, grupo));
    true
}

/// Rehace el grupo que se aparcó al maximizar `window`, si la otra sigue en
/// pantalla y libre. `false` si no había nada que rehacer.
// 0.1.1
pub fn desaparcar(state: &mut BookosComp, window: &Window) -> bool {
    let window = raiz(state, window);
    let Some(i) = state
        .multitarea
        .aparcados
        .iter()
        .position(|(w, _)| *w == window)
    else {
        return false;
    };
    let (_, mut grupo) = state.multitarea.aparcados.remove(i);
    // Si entretanto la otra se cerró, se minimizó o se fue a otro grupo, no
    // hay a quién volver: se restaura como una ventana suelta.
    let libres = grupo.ventanas.iter().all(|(w, _)| {
        w.alive() && state.space.element_location(w).is_some() && indice(state, w).is_none()
    });
    if !libres {
        return false;
    }
    for (w, _) in &grupo.ventanas {
        ventanas::soltar_encaje(w);
    }
    grupo.area = state.work_area();
    grupo.area_salida = grupo.area;
    state.multitarea.grupos.push(grupo);
    let animar = state.efecto_escala();
    recolocar_interno(state, state.multitarea.grupos.len() - 1, animar);
    state.enfocar(&window);
    true
}

// 0.1.1
pub fn cambiar_disposicion(state: &mut BookosComp, window: &Window, pestanas: bool) {
    let Some(i) = indice(state, window) else {
        return;
    };
    let grupo = &mut state.multitarea.grupos[i];
    if !pestanas && grupo.ventanas.len() != 2 {
        return;
    }
    grupo.disposicion = if pestanas {
        Disposicion::Pestanas(0)
    } else {
        Disposicion::Lados(Eje::Columnas, 0.5)
    };
    recolocar(state, i);
    state.enfocar(window);
}

/// Lo que ofrece el divisor: repartir a partes iguales, cambiarlas de lado o
/// girarlas. Las ventanas viajan a su sitio, porque lo que cambia es el orden.
// añadido en la 0.2.4
pub fn ordenar(state: &mut BookosComp, window: &Window, orden: bookos_shell::OrdenPareja) {
    use bookos_shell::OrdenPareja;
    let Some(i) = indice(state, window) else {
        return;
    };
    let grupo = &mut state.multitarea.grupos[i];
    let Disposicion::Lados(eje, p) = grupo.disposicion else {
        return;
    };
    match orden {
        OrdenPareja::Iguales => grupo.disposicion = Disposicion::Lados(eje, 0.5),
        OrdenPareja::Intercambiar => grupo.ventanas.swap(0, 1),
        OrdenPareja::Girar => {
            let otro = match eje {
                Eje::Columnas => Eje::Filas,
                Eje::Filas => Eje::Columnas,
            };
            grupo.disposicion = Disposicion::Lados(otro, p);
        }
    }
    let animar = state.efecto_escala();
    recolocar_interno(state, i, animar);
}

// añadido en la 0.2.4
pub fn zona_de_sitio(sitio: bookos_shell::SitioVentana) -> ventanas::Zona {
    use bookos_shell::SitioVentana as S;
    match sitio {
        S::Completa => ventanas::Zona::Maxima,
        S::Izquierda => ventanas::Zona::Izquierda,
        S::Derecha => ventanas::Zona::Derecha,
        S::Arriba => ventanas::Zona::Arriba,
        S::Abajo => ventanas::Zona::Abajo,
    }
}

/// La otra mitad de la pareja que tiene el foco.
// añadido en la 0.2.4
pub fn companera(state: &BookosComp) -> Option<Window> {
    if state.multitarea.grupos.is_empty() {
        return None;
    }
    let foco = raiz(state, &state.ventana_con_foco()?);
    let grupo = &state.multitarea.grupos[indice(state, &foco)?];
    match grupo.disposicion {
        Disposicion::Lados(..) => grupo
            .ventanas
            .iter()
            .map(|(w, _)| w)
            .find(|w| **w != foco)
            .cloned(),
        Disposicion::Pestanas(_) => None,
    }
}

/// El eje de la pareja de `window`, si está lado a lado o apilada.
// añadido en la 0.2.4
pub fn eje_de(state: &BookosComp, window: &Window) -> Option<Eje> {
    match state.multitarea.grupos[indice(state, window)?].disposicion {
        Disposicion::Lados(eje, _) => Some(eje),
        Disposicion::Pestanas(_) => None,
    }
}

// 0.1.1
pub fn separar(state: &mut BookosComp, window: &Window) {
    let Some(i) = indice(state, window) else {
        return;
    };
    let grupo = state.multitarea.grupos.remove(i);
    for (w, previa) in grupo.ventanas {
        crate::decoracion::agrupar(&w, false);
        aplicar(state, &w, previa);
    }
    state.needs_redraw = true;
}

/// Saca del grupo la ventana que se empieza a arrastrar si está lado a lado.
/// Es lo que hace soltar una ventana encajada: sin esto, arrastrar una de las
/// dos movía el grupo entero y la única salida era un menú escondido.
/// Las pestañas sí se mueven juntas: ahí el grupo es una sola ventana.
// 0.1.1
pub fn sacar(state: &mut BookosComp, window: &Window) -> bool {
    let Some(i) = indice(state, window) else {
        return false;
    };
    if raiz(state, window) != *window
        || !matches!(
            state.multitarea.grupos[i].disposicion,
            Disposicion::Lados(..)
        )
    {
        return false;
    }
    separar(state, window);
    true
}

// 0.1.1
pub fn preparar_foco(state: &mut BookosComp, window: &Window) -> Window {
    if let Some(i) = indice(state, window) {
        let raiz = raiz(state, window);
        let grupo = &mut state.multitarea.grupos[i];
        if let Disposicion::Pestanas(ref mut activa) = grupo.disposicion
            && let Some(n) = grupo.ventanas.iter().position(|(w, _)| *w == raiz)
        {
            *activa = n;
        }
    }
    let familia = familia(state, window);
    // Primero las principales, después sus diálogos. Volver desde Alt+Tab o
    // el dock no debe enterrar un diálogo debajo de la ventana que lo abrió.
    let orden: Vec<_> = familia
        .iter()
        .filter(|w| raiz(state, w) == **w)
        .chain(familia.iter().filter(|w| raiz(state, w) != **w))
        .cloned()
        .collect();
    for w in &orden {
        state.space.raise_element(w, false);
        if let (Some(x11), Some(xwm)) = (w.x11_surface(), state.xwm.as_mut()) {
            let _ = xwm.raise_window(x11);
        }
    }
    let raiz = raiz(state, window);
    if raiz != *window {
        return window.clone();
    }
    familia
        .into_iter()
        .filter(|w| *w != raiz && self::raiz(state, w) == raiz && visible(state, w))
        .max_by_key(ventanas::enfocada_en)
        .unwrap_or_else(|| window.clone())
}

// 0.1.1
pub fn pestanas(state: &BookosComp, window: &Window) -> (Vec<String>, usize) {
    if raiz(state, window) != *window {
        return (Vec::new(), 0);
    }
    let Some(i) = indice(state, window) else {
        return (Vec::new(), 0);
    };
    let grupo = &state.multitarea.grupos[i];
    let Disposicion::Pestanas(activa) = grupo.disposicion else {
        return (Vec::new(), 0);
    };
    (
        grupo
            .ventanas
            .iter()
            .map(|(w, _)| {
                crate::handlers::titulo(w)
                    .unwrap_or_else(|| bookos_shell::t("Aplicación", "Application").into())
            })
            .collect(),
        activa,
    )
}

// 0.1.1
pub fn pulsar_pestana(state: &mut BookosComp, window: &Window, x: f64) -> bool {
    if raiz(state, window) != *window {
        return false;
    }
    let Some(i) = indice(state, window) else {
        return false;
    };
    let grupo = &state.multitarea.grupos[i];
    if !matches!(grupo.disposicion, Disposicion::Pestanas(_)) {
        return false;
    }
    let Some(n) = bookos_shell::decoracion::pestana_en(
        window.geometry().size.w as f32,
        grupo.ventanas.len(),
        x as f32,
    ) else {
        return false;
    };
    let window = grupo.ventanas[n].0.clone();
    state.enfocar(&window);
    state.multitarea.clic_consumido = true;
    true
}

/// Lo mínimo que admite la ventana a lo largo del eje, con su barra de título
/// si van apiladas: ahí la barra sale del alto de su mitad.
// 0.1.1
// modificado en la 0.2.4 -- también de alto
fn minimo(window: &Window, eje: Eje) -> i32 {
    let min = if let Some(x11) = window.x11_surface() {
        x11.min_size().map(|s| (s.w, s.h))
    } else {
        use smithay::wayland::compositor::with_states;
        use smithay::wayland::shell::xdg::SurfaceCachedState;
        window.wl_surface().map(|s| {
            with_states(&s, |states| {
                let min = states
                    .cached_state
                    .get::<SurfaceCachedState>()
                    .current()
                    .min_size;
                (min.w, min.h)
            })
        })
    };
    let (w, h) = min.unwrap_or_default();
    match eje {
        Eje::Columnas => w.max(120),
        Eje::Filas if crate::decoracion::decorada(window) => h.max(120) + crate::decoracion::ALTO,
        Eje::Filas => h.max(120),
    }
}

// 0.1.1
// modificado en la 0.2.4 -- reparte en columnas o en filas
fn reparto(
    area: Rectangle<i32, Logical>,
    eje: Eje,
    proporcion: f64,
    minimos: [i32; 2],
) -> [Rectangle<i32, Logical>; 2] {
    let largo = (eje.largo(area) - SEPARADOR).max(2);
    let (minimo, maximo) = if minimos[0] + minimos[1] <= largo {
        (minimos[0].max(1), (largo - minimos[1]).min(largo - 1))
    } else {
        (largo / 2, largo / 2)
    };
    let primera = ((largo as f64 * proporcion).round() as i32).clamp(minimo, maximo);
    let resto = largo - primera;
    match eje {
        Eje::Columnas => [
            Rectangle::new(area.loc, (primera, area.size.h).into()),
            Rectangle::new(
                (area.loc.x + primera + SEPARADOR, area.loc.y).into(),
                (resto, area.size.h).into(),
            ),
        ],
        Eje::Filas => [
            Rectangle::new(area.loc, (area.size.w, primera).into()),
            Rectangle::new(
                (area.loc.x, area.loc.y + primera + SEPARADOR).into(),
                (area.size.w, resto).into(),
            ),
        ],
    }
}

/// Dónde se asienta el divisor al soltarlo: tercios y mitad tiran de él cuando
/// se queda cerca, y fuera de ahí respeta el sitio exacto.
// añadido en la 0.2.4
fn asentar(proporcion: f64) -> f64 {
    [1.0 / 3.0, 0.5, 2.0 / 3.0]
        .into_iter()
        .find(|p| (proporcion - p).abs() <= IMAN)
        .unwrap_or(proporcion)
}

// modified 0.1.1 -- barra del grupo solo con pestañas; lado a lado cada ventana lleva la suya
fn recolocar(state: &mut BookosComp, i: usize) {
    recolocar_interno(state, i, false);
}

fn recolocar_interno(state: &mut BookosComp, i: usize, animar: bool) {
    let pila: Vec<_> = state.space.elements().cloned().collect();
    let grupo = &state.multitarea.grupos[i];
    let destinos: Vec<_> = match grupo.disposicion {
        Disposicion::Pestanas(_) => vec![grupo.area; grupo.ventanas.len()],
        Disposicion::Lados(eje, p) => grupo.paneles(eje, p).to_vec(),
    };
    // La barra del grupo solo hace falta con pestañas, que es donde viven.
    // Lado a lado cada ventana ya trae la suya —la de Firefox, la de GTK o la
    // del servidor si la pidió—, y forzar otra encima salía como dos barras
    // con el mismo título y dos juegos de botones.
    let pestanas = matches!(grupo.disposicion, Disposicion::Pestanas(_));
    let ventanas: Vec<_> = grupo.ventanas.iter().map(|(w, _)| w.clone()).collect();
    for (w, mut rect) in ventanas.into_iter().zip(destinos) {
        crate::decoracion::agrupar(&w, pestanas);
        if crate::decoracion::decorada(&w) {
            rect.loc.y += crate::decoracion::ALTO;
            rect.size.h = (rect.size.h - crate::decoracion::ALTO).max(1);
        }
        if animar
            && let Some(actual) = state.space.element_location(&w)
        {
            let origen = Rectangle::new(actual, w.geometry().size);
            ventanas::mover_desde_con(&w, origen, rect, bookos_shell::tema::M_RAPIDO);
        }
        aplicar(state, &w, rect);
        colocar_dialogos(state, &w, rect);
    }
    // map_element cambia la pila aunque no active la ventana. Conservarla
    // evita que el segundo panel se coloque por encima del diálogo del primero.
    for w in pila {
        state.space.raise_element(&w, false);
    }
    state.revisar_barras();
    state.needs_redraw = true;
}

// 0.1.1
fn aplicar(state: &mut BookosComp, window: &Window, rect: Rectangle<i32, Logical>) {
    let delta = state.space.element_location(window).map(|p| rect.loc - p);
    if let Some(toplevel) = window.toplevel() {
        toplevel.with_pending_state(|s| {
            s.size = Some(rect.size);
            use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel::State;
            s.states.unset(State::Maximized);
        });
        toplevel.send_pending_configure();
    }
    if let Some(x11) = window.x11_surface() {
        let _ = x11.set_maximized(false);
        let _ = x11.configure(rect);
    }
    state.space.map_element(window.clone(), rect.loc, false);
    if let Some(delta) = delta {
        acompanar(state, window, delta);
    }
}

// 0.1.1
pub fn acompanar(state: &mut BookosComp, window: &Window, delta: Point<i32, Logical>) {
    let hijos: Vec<_> = state
        .space
        .elements()
        .filter(|w| *w != window && raiz(state, w) == *window)
        .filter_map(|w| Some((w.clone(), state.space.element_location(w)? + delta)))
        .collect();
    for (hijo, loc) in hijos {
        if let Some(x11) = hijo.x11_surface() {
            let _ = x11.configure(Rectangle::new(loc, hijo.geometry().size));
        }
        state.space.map_element(hijo, loc, false);
    }
}

// 0.1.1
pub fn separador_en(state: &BookosComp, punto: Point<f64, Logical>) -> Option<Window> {
    separador_en_con_holgura(state, punto, 0.0)
}

/// El hueco que deja la primera ventana antes de la segunda.
// añadido en la 0.2.4
fn ranura(eje: Eje, primera: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
    match eje {
        Eje::Columnas => Rectangle::new(
            (primera.loc.x + primera.size.w, primera.loc.y).into(),
            (SEPARADOR, primera.size.h).into(),
        ),
        Eje::Filas => Rectangle::new(
            (primera.loc.x, primera.loc.y + primera.size.h).into(),
            (primera.size.w, SEPARADOR).into(),
        ),
    }
}

/// Igual que [`separador_en`], ampliando la zona de agarre en `holgura`
/// píxeles por cada lado (útil para dedos en pantalla táctil).
pub fn separador_en_con_holgura(
    state: &BookosComp,
    punto: Point<f64, Logical>,
    holgura: f64,
) -> Option<Window> {
    if state.multitarea.grupos.is_empty() {
        return None;
    }
    let h = holgura.max(0.0).round() as i32;
    // Una ventana flotante o un diálogo por encima del grupo tapa también su
    // separador: no se puede redimensionar lo que no se está viendo.
    for w in state.space.elements().rev().filter(|w| visible(state, w)) {
        if let Some(i) = indice(state, w) {
            let g = &state.multitarea.grupos[i];
            if let Disposicion::Lados(eje, p) = g.disposicion {
                let mut rect = ranura(eje, g.paneles(eje, p)[0]);
                match eje {
                    Eje::Columnas => {
                        rect.loc.x -= h;
                        rect.size.w += h * 2;
                    }
                    Eje::Filas => {
                        rect.loc.y -= h;
                        rect.size.h += h * 2;
                    }
                }
                if rect.to_f64().contains(punto) {
                    return Some(g.ventanas[0].0.clone());
                }
            }
        }
        if state
            .space
            .element_geometry(w)
            .into_iter()
            .chain(crate::decoracion::barra_rect(state, w))
            .any(|r| r.to_f64().contains(punto))
        {
            return None;
        }
    }
    None
}

// 0.1.1
pub fn empezar_separador(state: &mut BookosComp) -> bool {
    let Some(w) = separador_en(state, state.pointer_location) else {
        return false;
    };
    empezar_redimension(state, &w, false)
}

/// Inicia el redimensionado del separador de split-screen con holgura táctil.
pub fn empezar_separador_tactil(state: &mut BookosComp, punto: Point<f64, Logical>) -> bool {
    let Some(w) = separador_en_con_holgura(state, punto, 24.0) else {
        return false;
    };
    empezar_redimension_en(state, &w, punto, false)
}

// 0.1.1
pub fn seguir_separador(state: &mut BookosComp) -> bool {
    let Some(Separador {
        ventana, desfase, ..
    }) = state.multitarea.separador.clone()
    else {
        return false;
    };
    let Some(i) = indice(state, &ventana) else {
        state.multitarea.separador = None;
        return false;
    };
    let grupo = &mut state.multitarea.grupos[i];
    let Disposicion::Lados(eje, _) = grupo.disposicion else {
        return false;
    };
    let proporcion = (eje.de(state.pointer_location) - desfase - eje.inicio(grupo.area) as f64)
        / (eje.largo(grupo.area) - SEPARADOR).max(1) as f64;
    grupo.disposicion = Disposicion::Lados(eje, proporcion);
    if let Some(s) = state.multitarea.separador.as_mut() {
        s.movido = true;
    }
    recolocar(state, i);
    true
}

/// Suelta el divisor donde esté, sin asentarlo: un gesto cancelado no decide
/// nada. Ver [`soltar_divisor`].
// 0.1.1
pub fn soltar(state: &mut BookosComp) -> bool {
    state
        .multitarea
        .separador
        .take()
        .is_some_and(|s| !s.del_cliente)
        | std::mem::take(&mut state.multitarea.clic_consumido)
}

/// Cómo acabó el gesto sobre el divisor.
// añadido en la 0.2.4
pub enum Suelta {
    /// No había divisor ni clic que consumir.
    Nada,
    Consumida,
    /// Se pulsó sin moverlo: toca enseñar sus opciones.
    Pulsado(Window),
}

/// Termina el arrastre del divisor: lo asienta en un tercio o la mitad si está
/// cerca y, si se llevó hasta el borde, deshace la pareja y deja la otra sola.
// añadido en la 0.2.4
pub fn soltar_divisor(state: &mut BookosComp) -> Suelta {
    let separador = state.multitarea.separador.clone();
    let consumida = soltar(state);
    let Some(s) = separador else {
        return if consumida {
            Suelta::Consumida
        } else {
            Suelta::Nada
        };
    };
    if !s.movido {
        return if s.del_cliente {
            Suelta::Nada
        } else {
            Suelta::Pulsado(s.ventana)
        };
    }
    if let Some(i) = indice(state, &s.ventana) {
        let grupo = &mut state.multitarea.grupos[i];
        if let Disposicion::Lados(eje, p) = grupo.disposicion {
            if !(FUERA..=1.0 - FUERA).contains(&p) {
                let queda = grupo.ventanas[usize::from(p < FUERA)].0.clone();
                state.encajar(&queda, ventanas::Zona::Maxima);
                state.enfocar(&queda);
            } else {
                grupo.disposicion = Disposicion::Lados(eje, asentar(p));
                let animar = state.efecto_escala();
                recolocar_interno(state, i, animar);
            }
        }
    }
    if consumida {
        Suelta::Consumida
    } else {
        Suelta::Nada
    }
}

// 0.1.1
pub fn arrastrar(state: &mut BookosComp, window: &Window, delta: Point<i32, Logical>) -> bool {
    if raiz(state, window) != *window {
        return false;
    }
    let Some(i) = indice(state, window) else {
        return false;
    };
    state.multitarea.grupos[i].area.loc += delta;
    recolocar(state, i);
    true
}

// modified 0.1.1 -- suelta los grupos aparcados con ventanas muertas
pub fn purgar(state: &mut BookosComp) {
    let mut cambio = false;
    for g in &mut state.multitarea.grupos {
        let activa = match g.disposicion {
            Disposicion::Pestanas(n) => g.ventanas.get(n).map(|(w, _)| w.clone()),
            _ => None,
        };
        let antes = g.ventanas.len();
        g.ventanas.retain(|(w, _)| w.alive());
        if antes != g.ventanas.len() {
            cambio = true;
            if let Disposicion::Pestanas(ref mut n) = g.disposicion {
                *n = activa
                    .and_then(|w| g.ventanas.iter().position(|(v, _)| *v == w))
                    .unwrap_or(0);
            }
        }
    }
    state
        .multitarea
        .aparcados
        .retain(|(w, g)| w.alive() && g.ventanas.iter().all(|(v, _)| v.alive()));
    state.multitarea.grupos.retain(|g| {
        if g.ventanas.len() >= 2 {
            return true;
        }
        for (w, _) in &g.ventanas {
            crate::decoracion::agrupar(w, false);
        }
        false
    });
    if let Some(Separador { ventana: ref w, .. }) = state.multitarea.separador
        && (!w.alive()
            || indice(state, w).is_none_or(|i| {
                !matches!(
                    state.multitarea.grupos[i].disposicion,
                    Disposicion::Lados(..)
                )
            }))
    {
        state.multitarea.separador = None;
    }
    state.needs_redraw |= cambio;
}

// 0.1.1
pub fn ajustar_monitor(state: &mut BookosComp, window: &Window, nombre: &str) {
    let Some(i) = indice(state, window) else {
        return;
    };
    let Some(rect) = state
        .space
        .outputs()
        .find(|o| o.name() == nombre)
        .and_then(|o| state.space.output_geometry(o))
    else {
        return;
    };
    let puntero = state.pointer_location;
    state.pointer_location = rect.loc.to_f64() + Point::from((1.0, 1.0));
    let area = state.work_area();
    state.multitarea.grupos[i].area = area;
    state.multitarea.grupos[i].area_salida = area;
    state.pointer_location = puntero;
    recolocar(state, i);
}

// 0.1.1
pub fn empezar_redimension(state: &mut BookosComp, window: &Window, del_cliente: bool) -> bool {
    empezar_redimension_en(state, window, state.pointer_location, del_cliente)
}

fn empezar_redimension_en(
    state: &mut BookosComp,
    window: &Window,
    punto: Point<f64, Logical>,
    del_cliente: bool,
) -> bool {
    if raiz(state, window) != *window {
        return false;
    }
    let Some(i) = indice(state, window) else {
        return false;
    };
    let g = &state.multitarea.grupos[i];
    let Disposicion::Lados(eje, p) = g.disposicion else {
        return false;
    };
    let hueco = ranura(eje, g.paneles(eje, p)[0]);
    state.multitarea.separador = Some(Separador {
        ventana: window.clone(),
        desfase: eje.de(punto) - eje.inicio(hueco) as f64,
        del_cliente,
        movido: false,
    });
    true
}

// 0.1.1
pub fn encajada(state: &mut BookosComp, window: &Window, zona: ventanas::Zona) {
    use ventanas::Zona;
    let opuesta = match zona {
        Zona::Izquierda => Zona::Derecha,
        Zona::Derecha => Zona::Izquierda,
        Zona::Arriba => Zona::Abajo,
        Zona::Abajo => Zona::Arriba,
        _ => return,
    };
    let eje = match zona {
        Zona::Arriba | Zona::Abajo => Eje::Filas,
        _ => Eje::Columnas,
    };
    // El cliente Wayland puede conservar el búfer de cuando estaba maximizado.
    // A la derecha, su centro antiguo quedaría fuera justo hasta el configure.
    let salida_encajada = |w: &Window| {
        let sitio = state.space.element_location(w)?;
        state.space.outputs().find(|o| {
            state
                .space
                .output_geometry(o)
                .is_some_and(|area| area.contains(sitio))
        })
    };
    let salida = salida_encajada(window);
    let otra = state
        .space
        .elements()
        .rev()
        .find(|w| {
            **w != *window && ventanas::zona_de(w) == Some(opuesta) && salida_encajada(w) == salida
        })
        .cloned();
    if let Some(otra) = otra {
        if matches!(zona, Zona::Derecha | Zona::Abajo) {
            unir(state, window, &otra, Some(eje));
        } else {
            unir(state, &otra, window, Some(eje));
        }
        state.enfocar(window);
    }
}

/// Encaja `window` en una mitad y, si aún no quedó
/// emparejada con otra ventana opuesta, toma la candidata más reciente para
/// formar inmediatamente un Split-Screen estilo Android con separador central.
pub fn emparejar_en_lado(state: &mut BookosComp, window: &Window, zona: ventanas::Zona) {
    let otra = candidata(state, window);
    emparejar_con(state, window, zona, otra);
}

/// Igual, con la compañera ya elegida. Una ventana que venga de otra pareja
/// sale de ella al encajarse.
// añadido en la 0.2.4
pub fn emparejar_con(
    state: &mut BookosComp,
    window: &Window,
    zona: ventanas::Zona,
    otra: Option<Window>,
) {
    use ventanas::Zona;
    let (eje, primera) = match zona {
        Zona::Izquierda => (Eje::Columnas, true),
        Zona::Derecha => (Eje::Columnas, false),
        Zona::Arriba => (Eje::Filas, true),
        Zona::Abajo => (Eje::Filas, false),
        _ => {
            state.encajar(window, zona);
            return;
        }
    };
    let Some(otra) = otra
        .map(|o| raiz(state, &o))
        .filter(|o| o.alive() && *o != *window && state.space.element_location(o).is_some())
    else {
        state.encajar(window, zona);
        state.enfocar(window);
        return;
    };
    // Se unen sin pasar por `encajar`: ese empareja con lo que ya hubiera en la
    // mitad de enfrente, que puede no ser la elegida.
    let mut origenes = Vec::new();
    for w in [window, &otra] {
        separar(state, w);
        if ventanas::completa(w) {
            state.pantalla_completa(w, false);
        }
        if let Some(loc) = state.space.element_location(w) {
            let rect = Rectangle::new(loc, w.geometry().size);
            ventanas::recordar_flotante(w, rect);
            origenes.push((w.clone(), rect));
        }
    }
    if primera {
        unir(state, &otra, window, Some(eje));
    } else {
        unir(state, window, &otra, Some(eje));
    }
    if state.efecto_escala()
        && let Some(i) = indice(state, window)
        && let Disposicion::Lados(eje, p) = state.multitarea.grupos[i].disposicion
    {
        let grupo = &state.multitarea.grupos[i];
        for ((w, _), mut destino) in grupo.ventanas.iter().zip(grupo.paneles(eje, p)) {
            if crate::decoracion::decorada(w) {
                destino.loc.y += crate::decoracion::ALTO;
                destino.size.h = (destino.size.h - crate::decoracion::ALTO).max(1);
            }
            if let Some((_, origen)) = origenes.iter().find(|(o, _)| o == w) {
                ventanas::mover_desde_con(w, *origen, destino, bookos_shell::tema::M_RAPIDO);
            }
        }
    }
    state.enfocar(window);
}

/// Deshace la pareja y devuelve cada ventana a su tamaño flotante.
// añadido en la 0.2.4
pub fn soltar_pareja(state: &mut BookosComp, window: &Window) {
    let Some(i) = indice(state, window) else {
        return;
    };
    let ventanas: Vec<_> = state.multitarea.grupos[i]
        .ventanas
        .iter()
        .map(|(w, _)| w.clone())
        .collect();
    separar(state, window);
    // Las que abrieron maximizadas recuerdan el mismo tamaño flotante: sin
    // correr una, la otra desaparecía justo detrás.
    if let [a, b] = ventanas.as_slice() {
        ventanas::escalonar(a, b, crate::decoracion::ALTO);
    }
    for w in &ventanas {
        state.desencajar(w);
    }
    state.enfocar(window);
}

// 0.1.1
pub fn redimensionar(
    state: &mut BookosComp,
    window: &Window,
    mut rect: Rectangle<i32, Logical>,
) -> bool {
    if raiz(state, window) != *window {
        return false;
    }
    let Some(i) = indice(state, window) else {
        return false;
    };
    rect.loc.y -= crate::decoracion::ALTO;
    rect.size.h += crate::decoracion::ALTO;
    state.multitarea.grupos[i].area = rect;
    recolocar(state, i);
    true
}

// 0.1.1
pub fn retirar(state: &mut BookosComp, window: &Window) {
    for g in &mut state.multitarea.grupos {
        if let Disposicion::Pestanas(ref mut activa) = g.disposicion
            && let Some(n) = g.ventanas.iter().position(|(w, _)| w == window)
        {
            if n < *activa {
                *activa -= 1;
            } else if n == *activa {
                *activa = 0;
            }
        }
        g.ventanas.retain(|(w, _)| w != window);
    }
    state
        .multitarea
        .aparcados
        .retain(|(w, g)| w != window && !g.ventanas.iter().any(|(v, _)| v == window));
    crate::decoracion::agrupar(window, false);
    purgar(state);
}

// 0.1.1
fn colocar_dialogos(state: &mut BookosComp, window: &Window, rect: Rectangle<i32, Logical>) {
    let hijos: Vec<_> = state
        .space
        .elements()
        .filter(|w| *w != window && raiz(state, w) == *window)
        .cloned()
        .collect();
    for hijo in hijos {
        let mut area = rect;
        if crate::decoracion::decorada(&hijo) {
            area.loc.y += crate::decoracion::ALTO;
            area.size.h = (area.size.h - crate::decoracion::ALTO).max(1);
        }
        let loc = ventanas::encima_de(hijo.geometry().size, rect, area);
        if let Some(x11) = hijo.x11_surface() {
            let _ = x11.configure(Rectangle::new(loc, hijo.geometry().size));
        }
        state.space.map_element(hijo, loc, false);
    }
}

// 0.1.1
pub fn ajustar_areas(state: &mut BookosComp) {
    for i in 0..state.multitarea.grupos.len() {
        let w = &state.multitarea.grupos[i].ventanas[0].0;
        let Some(nombre) = crate::escritorios::salida_de(state, w) else {
            continue;
        };
        let Some(rect) = state
            .space
            .outputs()
            .find(|o| o.name() == nombre)
            .and_then(|o| state.space.output_geometry(o))
        else {
            continue;
        };
        let puntero = state.pointer_location;
        state.pointer_location = rect.loc.to_f64() + Point::from((1.0, 1.0));
        let area = state.work_area();
        state.pointer_location = puntero;
        let g = &mut state.multitarea.grupos[i];
        if g.area_salida == area {
            continue;
        }
        if g.area.size.w == g.area_salida.size.w {
            g.area.size.w = area.size.w;
        }
        if g.area.size.h == g.area_salida.size.h {
            g.area.size.h = area.size.h;
        }
        g.area.size.w = g.area.size.w.min(area.size.w);
        g.area.size.h = g.area.size.h.min(area.size.h);
        g.area.loc.x = g
            .area
            .loc
            .x
            .clamp(area.loc.x, area.loc.x + area.size.w - g.area.size.w);
        g.area.loc.y = g
            .area
            .loc
            .y
            .clamp(area.loc.y, area.loc.y + area.size.h - g.area.size.h);
        g.area_salida = area;
        recolocar(state, i);
    }
}

// 0.1.1
pub fn separador_de(
    state: &BookosComp,
    window: &Window,
) -> Option<(
    smithay::backend::renderer::element::Id,
    Eje,
    Rectangle<i32, Logical>,
)> {
    let i = indice(state, window)?;
    let g = &state.multitarea.grupos[i];
    if g.ventanas[0].0 != *window {
        return None;
    }
    let Disposicion::Lados(eje, p) = g.disposicion else {
        return None;
    };
    Some((
        g.separador_id.clone(),
        eje,
        ranura(eje, g.paneles(eje, p)[0]),
    ))
}

// 0.1.1
pub fn admite_dos_paneles(state: &BookosComp, window: &Window) -> bool {
    indice(state, window).is_some_and(|i| state.multitarea.grupos[i].ventanas.len() == 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ambos_paneles_comparten_el_separador_sin_perder_pixeles() {
        let area = Rectangle::new((-1600, 32).into(), (1599, 900).into());
        for p in [0.0, 0.25, 0.5, 0.8, 1.0] {
            let [izq, der] = reparto(area, Eje::Columnas, p, [300, 400]);
            assert_eq!(izq.size.w + SEPARADOR + der.size.w, area.size.w);
            assert_eq!(izq.loc.x + izq.size.w + SEPARADOR, der.loc.x);
            assert_eq!(der.loc.x + der.size.w, area.loc.x + area.size.w);
            assert!(izq.size.w >= 300 && der.size.w >= 400);
        }
    }

    #[test]
    fn una_pantalla_estrecha_conserva_dos_paneles_alcanzables() {
        let area = Rectangle::from_size((200, 600).into());
        let [izq, der] = reparto(area, Eje::Columnas, -10.0, [400, 400]);
        assert!(izq.size.w > 0 && der.size.w > 0);
        assert_eq!(izq.size.w + SEPARADOR + der.size.w, area.size.w);
    }

    // añadido en la 0.2.4
    #[test]
    fn apiladas_reparten_el_alto_y_conservan_el_ancho() {
        let area = Rectangle::new((0, 32).into(), (1280, 685).into());
        let [arriba, abajo] = reparto(area, Eje::Filas, 0.5, [120, 152]);
        assert_eq!(arriba.size.w, 1280);
        assert_eq!(abajo.size.w, 1280);
        assert_eq!(arriba.size.h + SEPARADOR + abajo.size.h, 685);
        assert_eq!(
            ranura(Eje::Filas, arriba).loc.y,
            arriba.loc.y + arriba.size.h
        );
        assert_eq!(abajo.loc.y + abajo.size.h, area.loc.y + area.size.h);
    }

    // añadido en la 0.2.4
    #[test]
    fn el_divisor_se_asienta_cerca_de_tercios_y_mitad_y_respeta_el_resto() {
        assert_eq!(asentar(0.47), 0.5);
        assert_eq!(asentar(0.30), 1.0 / 3.0);
        assert_eq!(asentar(0.70), 2.0 / 3.0);
        assert_eq!(asentar(0.42), 0.42);
        assert_eq!(asentar(0.2), 0.2);
    }
}

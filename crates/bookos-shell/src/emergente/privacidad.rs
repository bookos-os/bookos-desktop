//! Tarjeta emergente de privacidad, anclada al widget `privacidad`.
//!
//! Muestra qué aplicaciones están usando activamente micrófono, cámara o
//! compartiendo/grabando la pantalla, siguiendo el patrón de `usuarios.rs` y
//! `lista.rs` (sin `Shadow` de iced y con colores compuestos para `tiny-skia`).

use iced_core::alignment::Vertical;
use iced_core::font::Weight;
use iced_core::{Border, Color, Length};
use iced_widget::{Space, column, container, row, text};

use crate::Accion;
use crate::icono::{self, Icono};
use crate::tema;
use crate::view::PanelElement;

use super::control;
use super::lista;
use super::{Ancla, FilaAccesible, Tecla, t};

const BOTON_PIE: f32 = 44.0;
const PIE_TOTAL: f32 = lista::PIE_AIRE + BOTON_PIE;
const MAX_FILAS: usize = 5;
const MAX_VENTANA: f32 =
    MAX_FILAS as f32 * lista::FILA + (MAX_FILAS - 1) as f32 * lista::HUECO_FILA;
const DISCO: f32 = lista::DISCO;
const ICONO_APP: f32 = 28.0;
const ICONO_RESPALDO: f32 = 18.0;
const PUNTO_RECURSO: f32 = 6.0;
const BOTON_DETENER_ALTO: f32 = 26.0;
const BOTON_DETENER_PAD_H: f32 = 10.0;
const ANCHO_NOMBRE_CHEVRON: f32 = lista::BALDOSA - 12.0 - DISCO - 12.0 - 28.0;

/// Una aplicación (o proceso) que usa activamente micrófono, cámara o pantalla.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsoPrivacidad {
    pub nombre: String,
    pub app_id: String,
    pub icono: String,
    pub microfono: bool,
    pub camara: bool,
    pub pantalla: bool,
    /// Detalle opcional de la compartición (p. ej. "Compartiendo ventana" / "Grabando pantalla").
    pub detalle_pantalla: Option<String>,
    /// ID de sesión `ScreenCast` del portal si puede detenerse desde esta tarjeta.
    pub sesion_pantalla: Option<u32>,
    /// `true` si corresponde a la grabación integrada (`wf-recorder`), detenible con `Accion::GrabarDetener`.
    pub grabacion_local: bool,
}

impl UsoPrivacidad {
    fn puede_detener(&self) -> bool {
        self.sesion_pantalla.is_some() || self.grabacion_local
    }

    fn es_clickable(&self) -> bool {
        !self.app_id.is_empty()
    }
}

#[derive(Clone)]
struct EntradaPrivacidad {
    uso: UsoPrivacidad,
    icono_app: Option<Icono>,
}

/// Tarjeta emergente del indicador de privacidad en el panel.
pub struct Privacidad {
    entradas: Vec<EntradaPrivacidad>,
    señalada: tema::Realce,
    detener: tema::Realce,
    pie: tema::Realce,
    desplazamiento: f32,
    foco: Option<Foco>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Foco {
    Fila(usize),
    Detener(usize),
    Pie,
}

const COLOR_MICRO: Color = Color::from_rgb(1.0, 0.6235, 0.0392); // #FF9F0A
const COLOR_CAMARA: Color = Color::from_rgb(0.1882, 0.8196, 0.3451); // #30D158
const COLOR_PANTALLA: Color = Color::from_rgb(0.7490, 0.3529, 0.9490); // #BF5AF2

fn color_punto(base: Color, fondo: Color) -> Color {
    if tema::contraste(base, fondo) >= 3.0 {
        return base;
    }
    (0..=20)
        .map(|n| tema::mezclar(base, tema::texto(), n as f32 * 0.05))
        .find(|c| tema::contraste(*c, fondo) >= 3.0)
        .unwrap_or_else(tema::texto)
}

fn token_ejecutable(exec: &str) -> Option<&str> {
    let primero = exec.split_whitespace().next()?;
    let limpio = primero.trim_matches(|c| c == '"' || c == '\'');
    let base = limpio.rsplit('/').next().unwrap_or(limpio);
    (!base.is_empty()).then_some(base)
}

fn resolver_icono(uso: &UsoPrivacidad) -> Option<Icono> {
    if !uso.app_id.is_empty()
        && let Some(app) = crate::apps::por_app_id(&uso.app_id)
        && let Some(ic) = icono::cargar(&app.icono)
    {
        return Some(ic);
    }
    if !uso.icono.is_empty()
        && let Some(ic) = icono::cargar(&uso.icono)
    {
        return Some(ic);
    }
    if !uso.app_id.is_empty()
        && let Some(ic) = icono::cargar(&uso.app_id)
    {
        return Some(ic);
    }
    let apps = crate::apps::leer();
    if !uso.app_id.is_empty() {
        let buscado = uso.app_id.to_lowercase();
        if let Some(app) = apps.iter().find(|a| {
            token_ejecutable(&a.exec).is_some_and(|e| e.eq_ignore_ascii_case(&buscado))
                || a.nombre.eq_ignore_ascii_case(&buscado)
        }) && let Some(ic) = icono::cargar(&app.icono)
        {
            return Some(ic);
        }
    }
    if !uso.nombre.is_empty() {
        let buscado = uso.nombre.to_lowercase();
        if let Some(app) = apps.iter().find(|a| {
            a.nombre.eq_ignore_ascii_case(&buscado)
                || token_ejecutable(&a.exec).is_some_and(|e| e.eq_ignore_ascii_case(&buscado))
        }) && let Some(ic) = icono::cargar(&app.icono)
        {
            return Some(ic);
        }
    }
    None
}

fn ancho_detener() -> f32 {
    crate::widget::ancho_de(t("Detener", "Stop"), 12.0) + BOTON_DETENER_PAD_H * 2.0
}

fn color_primario_uso(uso: &UsoPrivacidad) -> (Color, &'static str) {
    if uso.pantalla {
        (COLOR_PANTALLA, "pantalla")
    } else if uso.camara {
        (COLOR_CAMARA, "camara")
    } else {
        (COLOR_MICRO, "micro")
    }
}

fn resumen_accesible(uso: &UsoPrivacidad) -> String {
    let mut partes = Vec::new();
    if uso.pantalla {
        partes.push(
            uso.detalle_pantalla
                .as_deref()
                .unwrap_or_else(|| t("Compartiendo pantalla", "Sharing screen")),
        );
    }
    if uso.camara {
        partes.push(t("Cámara", "Camera"));
    }
    if uso.microfono {
        partes.push(t("Micrófono", "Microphone"));
    }
    partes.join(", ")
}

impl Privacidad {
    pub fn new() -> Self {
        Self::con_usos(Vec::new())
    }

    pub fn con_usos(usos: Vec<UsoPrivacidad>) -> Self {
        let entradas = usos
            .into_iter()
            .map(|uso| {
                let icono_app = resolver_icono(&uso);
                EntradaPrivacidad { uso, icono_app }
            })
            .collect();
        Self {
            entradas,
            señalada: tema::Realce::nuevo(),
            detener: tema::Realce::nuevo(),
            pie: tema::Realce::nuevo(),
            desplazamiento: 0.0,
            foco: None,
        }
    }

    pub fn actualizar(&mut self, usos: Vec<UsoPrivacidad>) -> bool {
        if self.entradas.len() == usos.len()
            && self.entradas.iter().zip(&usos).all(|(e, u)| e.uso == *u)
        {
            return false;
        }
        self.entradas = usos
            .into_iter()
            .map(|uso| {
                let icono_app = self
                    .entradas
                    .iter()
                    .find(|prev| {
                        prev.uso.app_id == uso.app_id
                            && prev.uso.icono == uso.icono
                            && prev.uso.nombre == uso.nombre
                    })
                    .and_then(|prev| prev.icono_app.clone())
                    .or_else(|| resolver_icono(&uso));
                EntradaPrivacidad { uso, icono_app }
            })
            .collect();
        self.desplazamiento = self.desplazamiento.clamp(0.0, self.maximo());
        if let Some(f) = self.foco {
            let valido = match f {
                Foco::Fila(i) => self.entradas.get(i).is_some_and(|e| e.uso.es_clickable()),
                Foco::Detener(i) => self.entradas.get(i).is_some_and(|e| e.uso.puede_detener()),
                Foco::Pie => true,
            };
            if !valido {
                self.foco = None;
                self.señalada.señalar(None);
                self.detener.señalar(None);
                self.pie.señalar(None);
            }
        }
        true
    }

    pub fn recargar_iconos(&mut self) {
        for entrada in &mut self.entradas {
            entrada.icono_app = resolver_icono(&entrada.uso);
        }
    }

    fn y_lista(&self) -> f32 {
        lista::MARGEN + lista::CABECERA + lista::BAJO_CABECERA + control::GRUPO
    }

    fn total(&self) -> f32 {
        let n = self.entradas.len();
        if n == 0 {
            0.0
        } else {
            n as f32 * lista::FILA + (n - 1) as f32 * lista::HUECO_FILA
        }
    }

    fn alto_lista(&self) -> f32 {
        lista::ventana_de(self.total(), MAX_VENTANA)
    }

    fn maximo(&self) -> f32 {
        (self.total() - self.alto_lista()).max(0.0)
    }

    fn y_pie(&self) -> f32 {
        self.y_lista() + self.alto_lista() + lista::PIE_AIRE
    }

    pub fn size(&self) -> (f32, f32) {
        (
            lista::ANCHO,
            self.y_lista() + self.alto_lista() + PIE_TOTAL + control::GRUPO + lista::MARGEN,
        )
    }

    pub fn ancla(&self) -> Ancla {
        Ancla::BajoWidget("privacidad")
    }

    pub fn animando(&self) -> bool {
        self.señalada.animando() || self.detener.animando() || self.pie.animando()
    }

    fn indice_en_lista(&self, x: f32, y: f32) -> Option<(usize, f32)> {
        let x0 = lista::MARGEN + control::GRUPO;
        let y0 = self.y_lista();
        if x < x0 || x > x0 + lista::BALDOSA || y < y0 || y >= y0 + self.alto_lista() {
            return None;
        }
        let y_rel = y - y0 + self.desplazamiento;
        let paso = lista::FILA + lista::HUECO_FILA;
        let idx = (y_rel / paso) as usize;
        let y_en_fila = y_rel - idx as f32 * paso;
        if y_en_fila > lista::FILA || idx >= self.entradas.len() {
            return None;
        }
        Some((idx, y_en_fila))
    }

    fn detener_en(&self, x: f32, y: f32) -> Option<usize> {
        let (idx, y_en_fila) = self.indice_en_lista(x, y)?;
        let entrada = self.entradas.get(idx)?;
        if !entrada.uso.puede_detener() {
            return None;
        }
        let x0 = lista::MARGEN + control::GRUPO;
        let chip_der = x0 + lista::BALDOSA - 12.0;
        let chip_izq = chip_der - ancho_detener();
        let chip_top = (lista::FILA - BOTON_DETENER_ALTO) / 2.0;
        let chip_bot = chip_top + BOTON_DETENER_ALTO;
        ((chip_izq..=chip_der).contains(&x) && (chip_top..=chip_bot).contains(&y_en_fila))
            .then_some(idx)
    }

    fn fila_en(&self, x: f32, y: f32) -> Option<usize> {
        if self.detener_en(x, y).is_some() {
            return None;
        }
        let (idx, _) = self.indice_en_lista(x, y)?;
        let entrada = self.entradas.get(idx)?;
        entrada.uso.es_clickable().then_some(idx)
    }

    fn pie_en(&self, x: f32, y: f32) -> bool {
        let x0 = lista::MARGEN + control::GRUPO;
        let yp = self.y_pie();
        (x0..=x0 + lista::BALDOSA).contains(&x) && (yp..=yp + BOTON_PIE).contains(&y)
    }

    pub fn puntero(&mut self, punto: Option<(f32, f32)>) -> bool {
        let detener = punto.and_then(|(x, y)| self.detener_en(x, y));
        let fila = punto.and_then(|(x, y)| self.fila_en(x, y));
        let pie = punto.is_some_and(|(x, y)| self.pie_en(x, y)).then_some(0);
        self.foco = detener
            .map(Foco::Detener)
            .or_else(|| fila.map(Foco::Fila))
            .or_else(|| pie.map(|_| Foco::Pie));
        let a = self.señalada.señalar(fila);
        let b = self.detener.señalar(detener);
        let c = self.pie.señalar(pie);
        a || b || c
    }

    pub fn desplazar(&mut self, dy: f32) -> bool {
        let nuevo = (self.desplazamiento + dy).clamp(0.0, self.maximo());
        let cambio = (nuevo - self.desplazamiento).abs() > f32::EPSILON;
        self.desplazamiento = nuevo;
        cambio
    }

    fn mostrar(&mut self, idx: usize) {
        let y = idx as f32 * (lista::FILA + lista::HUECO_FILA);
        let ventana = self.alto_lista();
        if y < self.desplazamiento {
            self.desplazamiento = y;
        } else if y + lista::FILA > self.desplazamiento + ventana {
            self.desplazamiento = y + lista::FILA - ventana;
        }
        self.desplazamiento = self.desplazamiento.clamp(0.0, self.maximo());
    }

    fn activar_fila(&self, idx: usize) -> Option<Accion> {
        let u = &self.entradas.get(idx)?.uso;
        if !u.es_clickable() {
            return None;
        }
        Some(Accion::Mostrar {
            app_id: u.app_id.clone(),
            exec: String::new(),
        })
    }

    fn activar_detener(&self, idx: usize) -> Option<Accion> {
        let u = &self.entradas.get(idx)?.uso;
        if let Some(sesion) = u.sesion_pantalla {
            Some(Accion::DetenerEmision(sesion))
        } else if u.grabacion_local {
            Some(Accion::GrabarDetener)
        } else {
            None
        }
    }

    fn activar_pie(&self) -> Accion {
        Accion::Lanzar("bookos-settings --page seguridad".into())
    }

    pub fn pulsar(&mut self, x: f32, y: f32) -> Option<Accion> {
        if self.pie_en(x, y) {
            return Some(self.activar_pie());
        }
        if let Some(i) = self.detener_en(x, y) {
            return self.activar_detener(i);
        }
        let i = self.fila_en(x, y)?;
        self.activar_fila(i)
    }

    fn focos(&self) -> Vec<Foco> {
        let mut v = Vec::new();
        for (i, e) in self.entradas.iter().enumerate() {
            if e.uso.es_clickable() {
                v.push(Foco::Fila(i));
            }
            if e.uso.puede_detener() {
                v.push(Foco::Detener(i));
            }
        }
        v.push(Foco::Pie);
        v
    }

    fn aplicar_foco(&mut self, foco: Option<Foco>) {
        self.foco = foco;
        match foco {
            Some(Foco::Fila(i)) => {
                self.señalada.señalar(Some(i));
                self.detener.señalar(None);
                self.pie.señalar(None);
                self.mostrar(i);
            }
            Some(Foco::Detener(i)) => {
                self.señalada.señalar(None);
                self.detener.señalar(Some(i));
                self.pie.señalar(None);
                self.mostrar(i);
            }
            Some(Foco::Pie) => {
                self.señalada.señalar(None);
                self.detener.señalar(None);
                self.pie.señalar(Some(0));
            }
            None => {
                self.señalada.señalar(None);
                self.detener.señalar(None);
                self.pie.señalar(None);
            }
        }
    }

    fn mover(&mut self, paso: isize) {
        let focos = self.focos();
        if focos.is_empty() {
            return;
        }
        let pos = self.foco.and_then(|f| focos.iter().position(|x| *x == f));
        let next = match pos {
            None if paso > 0 => 0,
            None => focos.len() - 1,
            Some(i) => (i as isize + paso).clamp(0, focos.len() as isize - 1) as usize,
        };
        self.aplicar_foco(Some(focos[next]));
    }

    pub fn tecla(&mut self, tecla: crate::TeclaPulsada) -> Tecla {
        use crate::TeclaPulsada as T;
        match tecla {
            T::Escape => Tecla::Cerrar,
            T::Arriba => {
                self.mover(-1);
                Tecla::Consumida
            }
            T::Abajo | T::Tabulador => {
                self.mover(1);
                Tecla::Consumida
            }
            T::Inicio => {
                let primero = self.focos().first().copied();
                self.aplicar_foco(primero);
                Tecla::Consumida
            }
            T::Fin => {
                let ultimo = self.focos().last().copied();
                self.aplicar_foco(ultimo);
                Tecla::Consumida
            }
            T::Intro | T::Caracter(' ') => match self.foco {
                Some(Foco::Fila(i)) => self
                    .activar_fila(i)
                    .map_or(Tecla::Consumida, Tecla::Hacer),
                Some(Foco::Detener(i)) => self
                    .activar_detener(i)
                    .map_or(Tecla::Consumida, Tecla::Hacer),
                Some(Foco::Pie) => Tecla::Hacer(self.activar_pie()),
                None => Tecla::Ignorada,
            },
            _ => Tecla::Ignorada,
        }
    }

    pub fn accesible(&self) -> Vec<FilaAccesible> {
        use accesskit::Role;
        let mut items = Vec::new();
        let x0 = lista::MARGEN + control::GRUPO;
        let y0 = self.y_lista();
        let alto = self.alto_lista();
        let paso = lista::FILA + lista::HUECO_FILA;

        for (i, e) in self.entradas.iter().enumerate() {
            let y = y0 + i as f32 * paso - self.desplazamiento;
            if y < y0 - 0.5 || y + lista::FILA > y0 + alto + 0.5 {
                continue;
            }
            let valor = resumen_accesible(&e.uso);
            items.push(FilaAccesible {
                id: format!("privacidad:app:{i}:{}", e.uso.nombre),
                rol: Role::ListBoxOption,
                nombre: e.uso.nombre.clone(),
                valor,
                rect: (x0, y, lista::BALDOSA, lista::FILA),
                marcada: None,
                seleccionada: self.foco == Some(Foco::Fila(i)),
            });
            if e.uso.puede_detener() {
                let w = ancho_detener();
                let cx = x0 + lista::BALDOSA - 12.0 - w;
                let cy = y + (lista::FILA - BOTON_DETENER_ALTO) / 2.0;
                items.push(FilaAccesible {
                    id: format!("privacidad:detener:{i}"),
                    rol: Role::Button,
                    nombre: format!("{} ({})", t("Detener", "Stop"), e.uso.nombre),
                    valor: String::new(),
                    rect: (cx, cy, w, BOTON_DETENER_ALTO),
                    marcada: None,
                    seleccionada: self.foco == Some(Foco::Detener(i)),
                });
            }
        }

        let y_pie = self.y_pie();
        items.push(FilaAccesible {
            id: "privacidad:ajustes".into(),
            rol: Role::Button,
            nombre: t("Ajustes de privacidad…", "Privacy Settings…").into(),
            valor: String::new(),
            rect: (x0, y_pie, lista::BALDOSA, BOTON_PIE),
            marcada: None,
            seleccionada: self.foco == Some(Foco::Pie),
        });
        items
    }

    pub fn view(&self) -> PanelElement<'_> {
        let cabecera = lista::cabecera(t("Privacidad", "Privacy"), None, false);

        let cuerpo: PanelElement<'_> = if self.entradas.is_empty() {
            lista::vacia(t(
                "Ninguna aplicación usa cámara ni micrófono",
                "No apps using camera or microphone",
            ))
        } else {
            let mut filas = column![];
            for (i, entrada) in self.entradas.iter().enumerate() {
                if i > 0 {
                    filas = filas.push(Space::new().height(Length::Fixed(lista::HUECO_FILA)));
                }
                filas = filas.push(self.fila_uso(
                    entrada,
                    self.señalada.intensidad(i),
                    self.detener.intensidad(i),
                ));
            }
            lista::ventana_alto(
                filas.into(),
                self.alto_lista(),
                self.maximo(),
                self.desplazamiento,
            )
        };

        let pie = column![
            Space::new().height(Length::Fixed(lista::HUECO_FILA + 2.0)),
            control::divisor(lista::BALDOSA),
            Space::new().height(Length::Fixed(2.0 + lista::HUECO_FILA)),
            self.boton_pie(self.pie.intensidad(0)),
        ];

        let contenido = column![
            cabecera,
            Space::new().height(Length::Fixed(lista::BAJO_CABECERA)),
            lista::grupo(column![cuerpo, pie].into()),
        ];

        control::tarjeta(contenido.into(), lista::ANCHO, lista::MARGEN)
    }

    fn fila_uso<'a>(
        &'a self,
        entrada: &'a EntradaPrivacidad,
        señalada: f32,
        detener_hover: f32,
    ) -> PanelElement<'a> {
        let uso = &entrada.uso;
        let base_grupo = tema::superficie_en_tarjeta();
        let fondo = if uso.es_clickable() {
            control::fondo_bloque(tema::mezclar(base_grupo, tema::elevado(), señalada))
        } else {
            control::fondo_bloque(base_grupo)
        };

        let avatar: PanelElement<'a> = if let Some(ic) = &entrada.icono_app {
            container(icono::ver(ic, ICONO_APP, ICONO_APP))
                .width(Length::Fixed(DISCO))
                .height(Length::Fixed(DISCO))
                .center_x(Length::Fixed(DISCO))
                .center_y(Length::Fixed(DISCO))
                .into()
        } else {
            let (color_recurso, nombre_icono) = color_primario_uso(uso);
            let circ_fondo = tema::mezclar(fondo, color_recurso, 0.22);
            let circ_tinta = color_punto(color_recurso, circ_fondo);
            let dentro: PanelElement<'a> = match icono::propio(nombre_icono) {
                Some(ic) => icono::ver_teñido_propio(&ic, ICONO_RESPALDO, circ_tinta),
                None => Space::new().into(),
            };
            container(dentro)
                .width(Length::Fixed(DISCO))
                .height(Length::Fixed(DISCO))
                .center_x(Length::Fixed(DISCO))
                .center_y(Length::Fixed(DISCO))
                .style(move |_| container::Style {
                    background: Some(circ_fondo.into()),
                    border: Border {
                        radius: (DISCO / 2.0).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into()
        };

        let subtitulo = subtitulo_recursos(uso, fondo);

        let ancho_nombre = if uso.puede_detener() {
            (lista::BALDOSA - 12.0 - DISCO - 12.0 - ancho_detener() - 16.0).max(80.0)
        } else {
            ANCHO_NOMBRE_CHEVRON
        };

        let textos = column![
            text(lista::recortar(&uso.nombre, ancho_nombre, 14.0))
                .size(14.0)
                .font(control::peso(Weight::Medium))
                .color(tema::texto()),
            subtitulo,
        ];

        let derecha: PanelElement<'a> = if uso.puede_detener() {
            let rojo_chip = tema::mezclar(tema::rojo_suave(), tema::rojo(), 0.25 * detener_hover);
            let tinta_chip = tema::rojo_en(rojo_chip);
            container(
                text(t("Detener", "Stop"))
                    .size(12.0)
                    .font(control::peso(Weight::Semibold))
                    .color(tinta_chip),
            )
            .height(Length::Fixed(BOTON_DETENER_ALTO))
            .center_y(Length::Fixed(BOTON_DETENER_ALTO))
            .padding([0, 10])
            .style(move |_| container::Style {
                background: Some(rojo_chip.into()),
                border: Border {
                    radius: tema::R_BOTON_PEQUENO.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
        } else if uso.es_clickable() {
            match icono::propio("chevron-derecha") {
                Some(ic) => icono::ver_teñido_propio(&ic, 14.0, tema::texto2()),
                None => Space::new().width(Length::Fixed(14.0)).into(),
            }
        } else {
            Space::new().width(Length::Fixed(0.0)).into()
        };

        let contenido = row![
            avatar,
            Space::new().width(Length::Fixed(12.0)),
            textos,
            Space::new().width(Length::Fill),
            derecha,
        ]
        .align_y(Vertical::Center);

        container(contenido)
            .width(Length::Fixed(lista::BALDOSA))
            .height(Length::Fixed(lista::FILA))
            .center_y(Length::Fixed(lista::FILA))
            .padding(iced_core::Padding {
                left: 6.0,
                right: 12.0,
                ..Default::default()
            })
            .style(move |_| container::Style {
                background: Some(fondo.into()),
                border: Border {
                    radius: tema::R_CONTROL.into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    fn boton_pie<'a>(&self, realzado: f32) -> PanelElement<'a> {
        container(
            text(t("Ajustes de privacidad…", "Privacy Settings…"))
                .size(tema::T_CUERPO)
                .font(control::peso(Weight::Semibold))
                .color(tema::texto()),
        )
        .width(Length::Fixed(lista::BALDOSA))
        .height(Length::Fixed(BOTON_PIE))
        .center_x(Length::Fixed(lista::BALDOSA))
        .center_y(Length::Fixed(BOTON_PIE))
        .style(move |_| container::Style {
            background: Some(control::baldosa(realzado).into()),
            border: Border {
                radius: tema::R_CONTROL.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }
}

fn chip_recurso<'a>(color: Color, etiqueta: String, fondo: Color) -> PanelElement<'a> {
    let color_ok = color_punto(color, fondo);
    let punto = container(Space::new())
        .width(Length::Fixed(PUNTO_RECURSO))
        .height(Length::Fixed(PUNTO_RECURSO))
        .style(move |_| container::Style {
            background: Some(color_ok.into()),
            border: Border {
                radius: (PUNTO_RECURSO / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        });
    row![
        punto,
        Space::new().width(Length::Fixed(5.0)),
        text(etiqueta).size(11.0).color(tema::texto2()),
    ]
    .align_y(Vertical::Center)
    .into()
}

fn subtitulo_recursos<'a>(uso: &'a UsoPrivacidad, fondo: Color) -> PanelElement<'a> {
    let cuantos =
        usize::from(uso.microfono) + usize::from(uso.camara) + usize::from(uso.pantalla);
    let mut r = row![].spacing(8).align_y(Vertical::Center);
    if uso.pantalla {
        let etiqueta = if cuantos == 1 {
            uso.detalle_pantalla
                .as_deref()
                .unwrap_or_else(|| t("Compartiendo pantalla", "Sharing screen"))
                .to_string()
        } else {
            t("Pantalla", "Screen").to_string()
        };
        r = r.push(chip_recurso(COLOR_PANTALLA, etiqueta, fondo));
    }
    if uso.camara {
        r = r.push(chip_recurso(
            COLOR_CAMARA,
            t("Cámara", "Camera").to_string(),
            fondo,
        ));
    }
    if uso.microfono {
        let etiqueta = if cuantos >= 3 {
            t("Micro", "Mic").to_string()
        } else {
            t("Micrófono", "Microphone").to_string()
        };
        r = r.push(chip_recurso(COLOR_MICRO, etiqueta, fondo));
    }
    r.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uso_ejemplo(nombre: &str, app_id: &str) -> UsoPrivacidad {
        UsoPrivacidad {
            nombre: nombre.into(),
            app_id: app_id.into(),
            microfono: true,
            ..Default::default()
        }
    }

    #[test]
    fn vacia_tiene_altura_de_una_fila_y_pie_abre_ajustes() {
        let mut p = Privacidad::new();
        let (w, h) = p.size();
        assert_eq!(w, lista::ANCHO);
        assert!(h > lista::FILA + BOTON_PIE);

        let cx = lista::MARGEN + control::GRUPO + lista::BALDOSA / 2.0;
        let yp = p.y_pie() + BOTON_PIE / 2.0;
        assert_eq!(
            p.pulsar(cx, yp),
            Some(Accion::Lanzar("bookos-settings --page seguridad".into()))
        );
    }

    #[test]
    fn pulsar_fila_y_boton_detener_devuelven_acciones_distintas() {
        let mut usos = vec![
            UsoPrivacidad {
                nombre: "Discord".into(),
                app_id: "com.discordapp.Discord".into(),
                microfono: true,
                pantalla: true,
                detalle_pantalla: Some("Compartiendo ventana".into()),
                sesion_pantalla: Some(42),
                ..Default::default()
            },
            UsoPrivacidad {
                nombre: "Grabación de pantalla".into(),
                grabacion_local: true,
                pantalla: true,
                ..Default::default()
            },
        ];
        let mut p = Privacidad::con_usos(usos.clone());
        let y0 = p.y_lista();
        let x_izq = lista::MARGEN + control::GRUPO + 60.0;
        let x_detener = lista::MARGEN + control::GRUPO + lista::BALDOSA - 20.0;

        // Lado izquierdo de la fila 0 -> enfocar/mostrar app.
        assert_eq!(
            p.pulsar(x_izq, y0 + lista::FILA / 2.0),
            Some(Accion::Mostrar {
                app_id: "com.discordapp.Discord".into(),
                exec: String::new(),
            })
        );
        // Chip "Detener" de la fila 0 -> detener emisión 42.
        assert_eq!(
            p.pulsar(x_detener, y0 + lista::FILA / 2.0),
            Some(Accion::DetenerEmision(42))
        );

        // Fila 1 (grabación sin app_id): el lado izquierdo no abre app, Detener sí para.
        let y1 = y0 + lista::FILA + lista::HUECO_FILA + lista::FILA / 2.0;
        assert_eq!(p.pulsar(x_izq, y1), None);
        assert_eq!(p.pulsar(x_detener, y1), Some(Accion::GrabarDetener));

        assert!(!p.actualizar(usos.clone()));
        usos.pop();
        assert!(p.actualizar(usos));
    }

    #[test]
    fn navegacion_teclado_y_scroll_con_muchas_apps() {
        use crate::TeclaPulsada as T;
        let usos: Vec<_> = (0..7)
            .map(|i| uso_ejemplo(&format!("App {i}"), &format!("app.{i}")))
            .collect();
        let mut p = Privacidad::con_usos(usos);
        assert!(p.maximo() > 0.0);

        assert!(matches!(p.tecla(T::Abajo), Tecla::Consumida));
        assert_eq!(p.foco, Some(Foco::Fila(0)));

        for _ in 0..6 {
            assert!(matches!(p.tecla(T::Abajo), Tecla::Consumida));
        }
        assert_eq!(p.foco, Some(Foco::Fila(6)));
        assert!(p.desplazamiento > 0.0);

        assert!(matches!(p.tecla(T::Fin), Tecla::Consumida));
        assert_eq!(p.foco, Some(Foco::Pie));
        assert!(matches!(
            p.tecla(T::Intro),
            Tecla::Hacer(Accion::Lanzar(cmd)) if cmd == "bookos-settings --page seguridad"
        ));

        assert!(matches!(p.tecla(T::Inicio), Tecla::Consumida));
        assert_eq!(p.foco, Some(Foco::Fila(0)));
        assert_eq!(p.desplazamiento, 0.0);
        assert!(matches!(
            p.tecla(T::Intro),
            Tecla::Hacer(Accion::Mostrar { app_id, .. }) if app_id == "app.0"
        ));
    }
}

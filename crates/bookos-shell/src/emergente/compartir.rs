//! El permiso de «compartir pantalla»: qué aplicación lo pide y qué verá.
//!
//! Lo abre el portal de escritorio (`org.freedesktop.impl.portal.ScreenCast`)
//! antes de crear ningún nodo de vídeo. Es un **diálogo**: hay que contestarlo,
//! y por eso `Esc` no lo cierra sin más sino que manda la negativa —el portal
//! está esperando una respuesta al otro lado y dejarlo colgado hasta que venza
//! el plazo se ve como una aplicación congelada.
//!
//! Permite elegir tanto **pantallas completas** como **aplicaciones/ventanas
//! concretas**, con la opción de compartir también el **audio** de la aplicación
//! seleccionada a través de PipeWire.
//!
//! El puntero **siempre** sale en lo que se comparte (en monitores y cuando pasa
//! por encima de la ventana compartida), así que no hay interruptor para eso.

use std::time::{Duration, Instant};

use iced_core::alignment::{Horizontal, Vertical};
use iced_core::font::Weight;
use iced_core::{Border, Color, Font, Length};
use iced_widget::{Space, column, container, row, stack, text};

use super::{Ancla, FilaAccesible, Tecla};
use crate::apps;
use crate::icono::{self, Icono};
use crate::tema;
use crate::view::PanelElement;
use crate::{Accion, TeclaPulsada};

const MARGEN: f32 = 24.0;
/// Aire transparente para que quepa la sombra de la tarjeta, como en el resto
/// de emergentes centradas.
pub(super) const MARGEN_SOMBRA: f32 = 22.0;
const ICONO_CABECERA: f32 = 44.0;
const ICONO_AIRE: f32 = 12.0;
const ANCHO_VENTANAS: f32 = 480.0;
const CELDA_W: f32 = 176.0;
const CELDA_H: f32 = 104.0;
const MAX_COLS_PANTALLA: usize = 3;
const HUECO: f32 = 12.0;
const LH_TITULO: f32 = 22.0;
const LH_SUB: f32 = 18.0;
/// Lo que ocupa la cabecera: icono, aire, título, espacio y subtítulo.
const CABECERA_H: f32 = ICONO_CABECERA + ICONO_AIRE + LH_TITULO + 4.0 + LH_SUB;
/// Aire entre la cabecera y las pestañas o el cuerpo.
const CABECERA_HUECO: f32 = 16.0;
const PESTANA_H: f32 = 36.0;
const PESTANA_HUECO: f32 = 14.0;
const FILA_VENTANA_H: f32 = 54.0;
const VISIBLES_VENTANA: usize = 5;
const LISTA_VACIA_H: f32 = 84.0;
const AUDIO_HUECO: f32 = 12.0;
const FILA_AUDIO_H: f32 = 44.0;
const BOTON_W: f32 = 132.0;
const BOTON_H: f32 = 38.0;
/// Aire entre el bloque de selección y la fila de botones.
const BOTONES_HUECO: f32 = 18.0;
const DOBLE_CLIC: Duration = Duration::from_millis(400);

/// Una pantalla que se puede compartir, tal y como se le enseña al usuario.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pantalla {
    pub nombre: String,
    pub ancho: u32,
    pub alto: u32,
}

/// Una ventana / aplicación abierta que se puede compartir de forma individual.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ventana {
    pub titulo: String,
    pub app: String,
    pub app_id: String,
    pub ancho: u32,
    pub alto: u32,
    pub detalle: Option<String>,
}

/// Qué eligió compartir el usuario en el diálogo del portal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuenteCompartir {
    Pantalla(usize),
    Ventana { indice: usize, audio: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pestana {
    Ventanas,
    Pantallas,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Zona {
    Pestana(Pestana),
    Ventana(usize),
    Audio,
    Pantalla(usize),
    Boton(usize),
    Nada,
}

struct EntradaVentana {
    datos: Ventana,
    app_legible: String,
    icono: Option<Icono>,
}

pub struct Compartir {
    /// El identificador de la sesión del portal. Viaja en la respuesta porque
    /// puede haber más de una petición en vuelo.
    sesion: u32,
    /// Quién lo pide, ya en forma legible.
    app: String,
    pantallas: Vec<Pantalla>,
    ventanas: Vec<EntradaVentana>,
    permitir_pantallas: bool,
    permitir_ventanas: bool,
    pestana: Pestana,
    elegida_pantalla: usize,
    elegida_ventana: usize,
    compartir_audio: bool,
    primera_ventana: usize,
    scroll_px: f32,
    sobre: Zona,
    ultimo_clic: Option<(usize, Instant)>,
    icono_cabecera: Option<Icono>,
    icono_monitor: Option<Icono>,
    icono_ventana_defecto: Option<Icono>,
    icono_audio: Option<Icono>,
}

fn cargar_icono_ventana(app_id: &str) -> (Option<String>, Option<Icono>) {
    if !app_id.is_empty()
        && let Some(app) = apps::por_app_id(app_id)
    {
        let ic = icono::cargar(&app.icono).or_else(|| icono::cargar(app_id));
        return (Some(app.nombre), ic);
    }
    let ic = (!app_id.is_empty()).then(|| icono::cargar(app_id)).flatten();
    (None, ic)
}

impl Compartir {
    // 0.1.0
    // modified 0.2.4 -- añade selección de ventanas/aplicaciones concretas y opción de audio por app
    pub fn new(
        sesion: u32,
        app: String,
        pantallas: Vec<Pantalla>,
        ventanas: Vec<Ventana>,
        permitir_pantallas: bool,
        permitir_ventanas: bool,
    ) -> Self {
        let permitir_pantallas = permitir_pantallas || !permitir_ventanas;
        let icono_cabecera =
            icono::insignia_con("compartir", "#2F75FF").or_else(|| icono::insignia("monitor"));
        let icono_monitor = icono::cargar("monitor").or_else(|| icono::cargar("pantalla"));
        let icono_ventana_defecto =
            icono::cargar("ventana").or_else(|| icono::cargar("applications-other"));
        let icono_audio = icono::cargar("volumen-alto")
            .or_else(|| icono::cargar("audio-volume-high"))
            .or_else(|| icono::cargar("sonido"));

        let entradas: Vec<EntradaVentana> = ventanas
            .into_iter()
            .map(|datos| {
                let (nombre_app, icono) = cargar_icono_ventana(&datos.app_id);
                let app_legible = if !datos.app.trim().is_empty() {
                    datos.app.clone()
                } else {
                    nombre_app.unwrap_or_else(|| {
                        if datos.app_id.trim().is_empty() {
                            super::t("Aplicación", "Application").to_string()
                        } else {
                            datos.app_id.clone()
                        }
                    })
                };
                EntradaVentana {
                    datos,
                    app_legible,
                    icono,
                }
            })
            .collect();

        // Con ventanas abiertas y permiso de ventana, abrimos en «Aplicaciones»
        // para que compartir una app concreta (con su audio) esté a un clic.
        let pestana = if permitir_ventanas && (!entradas.is_empty() || !permitir_pantallas) {
            Pestana::Ventanas
        } else {
            Pestana::Pantallas
        };

        Self {
            sesion,
            app,
            pantallas,
            ventanas: entradas,
            permitir_pantallas,
            permitir_ventanas,
            pestana,
            elegida_pantalla: 0,
            elegida_ventana: 0,
            compartir_audio: true,
            primera_ventana: 0,
            scroll_px: 0.0,
            sobre: Zona::Nada,
            ultimo_clic: None,
            icono_cabecera,
            icono_monitor,
            icono_ventana_defecto,
            icono_audio,
        }
    }

    pub fn recargar_iconos(&mut self) {
        self.icono_cabecera =
            icono::insignia_con("compartir", "#2F75FF").or_else(|| icono::insignia("monitor"));
        self.icono_monitor = icono::cargar("monitor").or_else(|| icono::cargar("pantalla"));
        self.icono_ventana_defecto =
            icono::cargar("ventana").or_else(|| icono::cargar("applications-other"));
        self.icono_audio = icono::cargar("volumen-alto")
            .or_else(|| icono::cargar("audio-volume-high"))
            .or_else(|| icono::cargar("sonido"));
        for v in &mut self.ventanas {
            v.icono = cargar_icono_ventana(&v.datos.app_id).1;
        }
    }

    /// La negativa que hay que mandar si esto se cierra por cualquier otro
    /// camino: un clic fuera, o el compositor recogiendo la tarjeta.
    // 0.1.0
    pub fn denegar(&self) -> Accion {
        Accion::Compartir {
            sesion: self.sesion,
            fuente: None,
        }
    }

    fn mostrar_pestanas(&self) -> bool {
        self.permitir_pantallas && self.permitir_ventanas
    }

    fn y_pestanas(&self) -> f32 {
        MARGEN + CABECERA_H + CABECERA_HUECO
    }

    fn y_cuerpo(&self) -> f32 {
        if self.mostrar_pestanas() {
            self.y_pestanas() + PESTANA_H + PESTANA_HUECO
        } else {
            self.y_pestanas()
        }
    }

    fn alto_lista_ventanas(&self) -> f32 {
        if self.ventanas.is_empty() {
            LISTA_VACIA_H
        } else {
            self.ventanas.len().min(VISIBLES_VENTANA) as f32 * FILA_VENTANA_H
        }
    }

    fn y_audio(&self) -> f32 {
        self.y_cuerpo() + self.alto_lista_ventanas() + AUDIO_HUECO
    }

    fn cols_pantallas(&self) -> usize {
        let n = self.pantallas.len().max(1);
        n.min(MAX_COLS_PANTALLA)
    }

    fn filas_pantallas(&self) -> usize {
        let n = self.pantallas.len().max(1);
        n.div_ceil(self.cols_pantallas())
    }

    fn ancho_celda_pantalla(&self) -> f32 {
        if !self.permitir_ventanas {
            return CELDA_W;
        }
        let interior = ANCHO_VENTANAS - MARGEN * 2.0;
        let cols = self.cols_pantallas();
        if cols <= 1 {
            210.0
        } else {
            ((interior - HUECO * (cols - 1) as f32) / cols as f32).floor()
        }
    }

    fn alto_cuerpo(&self) -> f32 {
        match self.pestana {
            Pestana::Ventanas => self.alto_lista_ventanas() + AUDIO_HUECO + FILA_AUDIO_H,
            Pestana::Pantallas => {
                if self.pantallas.is_empty() {
                    CELDA_H
                } else {
                    let filas = self.filas_pantallas();
                    filas as f32 * CELDA_H + (filas.saturating_sub(1)) as f32 * HUECO
                }
            }
        }
    }

    // 0.1.0
    pub fn size(&self) -> (f32, f32) {
        let (w, h) = self.contenido_size();
        (w + MARGEN_SOMBRA * 2.0, h + MARGEN_SOMBRA * 2.0)
    }

    // 0.1.0
    fn contenido_size(&self) -> (f32, f32) {
        let ancho = if self.permitir_ventanas {
            ANCHO_VENTANAS
        } else {
            let n = self.cols_pantallas() as f32;
            let fila = MARGEN * 2.0 + CELDA_W * n + HUECO * (n - 1.0);
            let minimo = MARGEN * 2.0 + BOTON_W * 2.0 + HUECO;
            fila.max(minimo)
        };
        let alto = self.botones_y() + BOTON_H + MARGEN;
        (ancho, alto)
    }

    fn interior_w(&self) -> f32 {
        self.contenido_size().0 - MARGEN * 2.0
    }

    /// La `x` del primer botón, dentro del contenido. Los dos van a la derecha.
    // 0.1.0
    fn botones_x(&self) -> f32 {
        let (w, _) = self.contenido_size();
        w - MARGEN - BOTON_W * 2.0 - HUECO
    }

    // 0.1.0
    fn botones_y(&self) -> f32 {
        self.y_cuerpo() + self.alto_cuerpo() + BOTONES_HUECO
    }

    fn pantallas_en_fila(&self, fila: usize) -> usize {
        let cols = self.cols_pantallas();
        let inicio = fila * cols;
        self.pantallas.len().saturating_sub(inicio).min(cols)
    }

    /// La `x` de la primera celda de pantallas en `fila`. Van centradas.
    fn pantallas_x(&self, fila: usize) -> f32 {
        let en_fila = self.pantallas_en_fila(fila).max(1) as f32;
        let celda_w = self.ancho_celda_pantalla();
        let ancho_fila = celda_w * en_fila + HUECO * (en_fila - 1.0);
        let (w, _) = self.contenido_size();
        (w - ancho_fila) / 2.0
    }

    /// Qué hay bajo ese punto, ya en coordenadas del **contenido**.
    // 0.1.0
    fn zona(&self, x: f32, y: f32) -> Zona {
        let (w, _) = self.contenido_size();
        if self.mostrar_pestanas() {
            let yp = self.y_pestanas();
            if (yp..yp + PESTANA_H).contains(&y) && (MARGEN..w - MARGEN).contains(&x) {
                let medio = MARGEN + (w - MARGEN * 2.0) / 2.0;
                return Zona::Pestana(if x < medio {
                    Pestana::Ventanas
                } else {
                    Pestana::Pantallas
                });
            }
        }

        match self.pestana {
            Pestana::Ventanas => {
                let yl = self.y_cuerpo();
                let hl = self.alto_lista_ventanas();
                if (yl..yl + hl).contains(&y) && (MARGEN..w - MARGEN).contains(&x) {
                    if !self.ventanas.is_empty() {
                        let vis = ((y - yl) / FILA_VENTANA_H).floor() as usize;
                        let visibles = self.ventanas.len().min(VISIBLES_VENTANA);
                        if vis < visibles {
                            let idx = self.primera_ventana + vis;
                            if idx < self.ventanas.len() {
                                return Zona::Ventana(idx);
                            }
                        }
                    }
                    return Zona::Nada;
                }
                let ya = self.y_audio();
                if (ya..ya + FILA_AUDIO_H).contains(&y) && (MARGEN..w - MARGEN).contains(&x) {
                    return Zona::Audio;
                }
            }
            Pestana::Pantallas => {
                let yc = self.y_cuerpo();
                let celda_w = self.ancho_celda_pantalla();
                let paso_x = celda_w + HUECO;
                let paso_y = CELDA_H + HUECO;
                if y >= yc {
                    let rel_y = y - yc;
                    let fila = (rel_y / paso_y).floor() as usize;
                    if fila < self.filas_pantallas() && rel_y % paso_y <= CELDA_H {
                        let rel_x = x - self.pantallas_x(fila);
                        if rel_x >= 0.0 && rel_x % paso_x <= celda_w {
                            let col = (rel_x / paso_x).floor() as usize;
                            let cols = self.cols_pantallas();
                            let i = fila * cols + col;
                            if col < self.pantallas_en_fila(fila) && i < self.pantallas.len() {
                                return Zona::Pantalla(i);
                            }
                        }
                    }
                }
            }
        }

        let by = self.botones_y();
        if y >= by && y < by + BOTON_H {
            let bx = self.botones_x();
            for i in 0..2 {
                let izq = bx + (BOTON_W + HUECO) * i as f32;
                if x >= izq && x < izq + BOTON_W {
                    return Zona::Boton(i);
                }
            }
        }
        Zona::Nada
    }

    // 0.1.0
    pub fn ancla(&self) -> Ancla {
        Ancla::Centrada
    }

    // 0.1.0
    pub fn animando(&self) -> bool {
        false
    }

    // 0.1.0
    pub fn velo(&self) -> Color {
        // El mismo velo que el diálogo de apagar, y por lo mismo: hay que
        // contestarle antes de seguir.
        Color {
            a: 0.45,
            ..Color::BLACK
        }
    }

    pub fn accesible(&self) -> Vec<FilaAccesible> {
        let mut out = Vec::new();
        if self.mostrar_pestanas() {
            let medio = self.interior_w() / 2.0;
            let yp = MARGEN_SOMBRA + self.y_pestanas();
            out.push(FilaAccesible {
                id: "compartir-tab-ventanas".into(),
                rol: accesskit::Role::Tab,
                nombre: super::t("Aplicaciones", "Apps").into(),
                valor: String::new(),
                rect: (MARGEN_SOMBRA + MARGEN, yp, medio, PESTANA_H),
                marcada: None,
                seleccionada: self.pestana == Pestana::Ventanas,
            });
            out.push(FilaAccesible {
                id: "compartir-tab-pantallas".into(),
                rol: accesskit::Role::Tab,
                nombre: super::t("Pantallas", "Screens").into(),
                valor: String::new(),
                rect: (MARGEN_SOMBRA + MARGEN + medio, yp, medio, PESTANA_H),
                marcada: None,
                seleccionada: self.pestana == Pestana::Pantallas,
            });
        }
        match self.pestana {
            Pestana::Ventanas => {
                let visibles = self.ventanas.len().min(VISIBLES_VENTANA);
                for vis in 0..visibles {
                    let idx = self.primera_ventana + vis;
                    let Some(v) = self.ventanas.get(idx) else {
                        continue;
                    };
                    let nombre = if v.datos.titulo.trim().is_empty() {
                        v.app_legible.clone()
                    } else {
                        format!("{} — {}", v.app_legible, v.datos.titulo)
                    };
                    out.push(FilaAccesible {
                        id: format!("compartir-ventana-{idx}"),
                        rol: accesskit::Role::ListBoxOption,
                        nombre,
                        valor: format!("{}×{}", v.datos.ancho, v.datos.alto),
                        rect: (
                            MARGEN_SOMBRA + MARGEN,
                            MARGEN_SOMBRA + self.y_cuerpo() + vis as f32 * FILA_VENTANA_H,
                            self.interior_w(),
                            FILA_VENTANA_H,
                        ),
                        marcada: None,
                        seleccionada: idx == self.elegida_ventana,
                    });
                }
                out.push(FilaAccesible {
                    id: "compartir-audio".into(),
                    rol: accesskit::Role::Switch,
                    nombre: super::t(
                        "Compartir audio de esta aplicación",
                        "Share this app's audio",
                    )
                    .into(),
                    valor: String::new(),
                    rect: (
                        MARGEN_SOMBRA + MARGEN,
                        MARGEN_SOMBRA + self.y_audio(),
                        self.interior_w(),
                        FILA_AUDIO_H,
                    ),
                    marcada: Some(self.compartir_audio),
                    seleccionada: self.sobre == Zona::Audio,
                });
            }
            Pestana::Pantallas => {
                let cols = self.cols_pantallas();
                let celda_w = self.ancho_celda_pantalla();
                for (i, p) in self.pantallas.iter().enumerate() {
                    let fila = i / cols;
                    let col = i % cols;
                    let x = MARGEN_SOMBRA + self.pantallas_x(fila) + col as f32 * (celda_w + HUECO);
                    let y = MARGEN_SOMBRA + self.y_cuerpo() + fila as f32 * (CELDA_H + HUECO);
                    out.push(FilaAccesible {
                        id: format!("compartir-pantalla-{i}"),
                        rol: accesskit::Role::ListBoxOption,
                        nombre: p.nombre.clone(),
                        valor: format!("{}×{}", p.ancho, p.alto),
                        rect: (x, y, celda_w, CELDA_H),
                        marcada: None,
                        seleccionada: i == self.elegida_pantalla,
                    });
                }
            }
        }
        let bx = MARGEN_SOMBRA + self.botones_x();
        let by = MARGEN_SOMBRA + self.botones_y();
        out.push(FilaAccesible {
            id: "compartir-cancelar".into(),
            rol: accesskit::Role::Button,
            nombre: super::t("Cancelar", "Cancel").into(),
            valor: String::new(),
            rect: (bx, by, BOTON_W, BOTON_H),
            marcada: None,
            seleccionada: self.sobre == Zona::Boton(0),
        });
        out.push(FilaAccesible {
            id: "compartir-aceptar".into(),
            rol: accesskit::Role::Button,
            nombre: super::t("Compartir", "Share").into(),
            valor: String::new(),
            rect: (bx + BOTON_W + HUECO, by, BOTON_W, BOTON_H),
            marcada: None,
            seleccionada: self.sobre == Zona::Boton(1),
        });
        out
    }

    // 0.1.0
    pub fn puntero(&mut self, punto: Option<(f32, f32)>) -> bool {
        let nueva = punto
            .map(|(x, y)| (x - MARGEN_SOMBRA, y - MARGEN_SOMBRA))
            .map_or(Zona::Nada, |(x, y)| self.zona(x, y));
        let cambio = self.sobre != nueva;
        self.sobre = nueva;
        cambio
    }

    pub fn desplazar(&mut self, dy: f32) -> bool {
        if !dy.is_finite() || self.pestana != Pestana::Ventanas {
            return false;
        }
        let max_primera = self.ventanas.len().saturating_sub(VISIBLES_VENTANA);
        if max_primera == 0 {
            return false;
        }
        let max_px = max_primera as f32 * FILA_VENTANA_H;
        self.scroll_px = (self.scroll_px + dy).clamp(0.0, max_px);
        let nueva = (self.scroll_px / FILA_VENTANA_H).round() as usize;
        let nueva = nueva.min(max_primera);
        if nueva == self.primera_ventana {
            return false;
        }
        self.primera_ventana = nueva;
        true
    }

    fn ajustar_scroll_ventana(&mut self) {
        let max_primera = self.ventanas.len().saturating_sub(VISIBLES_VENTANA);
        if self.elegida_ventana < self.primera_ventana {
            self.primera_ventana = self.elegida_ventana;
        } else if self.elegida_ventana >= self.primera_ventana + VISIBLES_VENTANA {
            self.primera_ventana = (self.elegida_ventana + 1 - VISIBLES_VENTANA).min(max_primera);
        }
        self.primera_ventana = self.primera_ventana.min(max_primera);
        self.scroll_px = self.primera_ventana as f32 * FILA_VENTANA_H;
    }

    fn tiene_seleccion_valida(&self) -> bool {
        match self.pestana {
            Pestana::Ventanas => self.elegida_ventana < self.ventanas.len(),
            Pestana::Pantallas => self.elegida_pantalla < self.pantallas.len(),
        }
    }

    // 0.1.0
    pub fn pulsar(&mut self, x: f32, y: f32) -> Option<Accion> {
        let (x, y) = (x - MARGEN_SOMBRA, y - MARGEN_SOMBRA);
        match self.zona(x, y) {
            Zona::Pestana(p) => {
                self.pestana = p;
                self.ultimo_clic = None;
                None
            }
            Zona::Ventana(i) => {
                let ahora = Instant::now();
                let doble = self.ultimo_clic.is_some_and(|(prev, t)| {
                    prev == i && ahora.saturating_duration_since(t) <= DOBLE_CLIC
                });
                self.elegida_ventana = i;
                self.ultimo_clic = Some((i, ahora));
                if doble { Some(self.aceptar()) } else { None }
            }
            Zona::Audio => {
                self.compartir_audio = !self.compartir_audio;
                None
            }
            Zona::Pantalla(i) => {
                self.elegida_pantalla = i;
                None
            }
            Zona::Boton(0) => Some(self.denegar()),
            Zona::Boton(_) => self.tiene_seleccion_valida().then(|| self.aceptar()),
            Zona::Nada => None,
        }
    }

    // 0.1.0
    fn aceptar(&self) -> Accion {
        let fuente = match self.pestana {
            Pestana::Pantallas => Some(FuenteCompartir::Pantalla(self.elegida_pantalla)),
            Pestana::Ventanas => Some(FuenteCompartir::Ventana {
                indice: self.elegida_ventana,
                audio: self.compartir_audio,
            }),
        };
        Accion::Compartir {
            sesion: self.sesion,
            fuente,
        }
    }

    // 0.1.0
    pub fn tecla(&mut self, tecla: TeclaPulsada) -> Tecla {
        match tecla {
            // `Hacer` y no `Cerrar`: el portal espera respuesta.
            TeclaPulsada::Escape => Tecla::Hacer(self.denegar()),
            TeclaPulsada::Tabulador if self.mostrar_pestanas() => {
                self.pestana = match self.pestana {
                    Pestana::Ventanas => Pestana::Pantallas,
                    Pestana::Pantallas => Pestana::Ventanas,
                };
                self.ultimo_clic = None;
                Tecla::Consumida
            }
            TeclaPulsada::Arriba if self.pestana == Pestana::Ventanas => {
                if !self.ventanas.is_empty() {
                    let n = self.ventanas.len();
                    self.elegida_ventana = (self.elegida_ventana + n - 1) % n;
                    self.ajustar_scroll_ventana();
                }
                Tecla::Consumida
            }
            TeclaPulsada::Abajo if self.pestana == Pestana::Ventanas => {
                if !self.ventanas.is_empty() {
                    let n = self.ventanas.len();
                    self.elegida_ventana = (self.elegida_ventana + 1) % n;
                    self.ajustar_scroll_ventana();
                }
                Tecla::Consumida
            }
            TeclaPulsada::Izquierda => {
                match self.pestana {
                    Pestana::Pantallas if !self.pantallas.is_empty() => {
                        let n = self.pantallas.len();
                        self.elegida_pantalla = (self.elegida_pantalla + n - 1) % n;
                    }
                    Pestana::Ventanas if self.mostrar_pestanas() => {
                        self.pestana = Pestana::Pantallas;
                    }
                    _ => {}
                }
                Tecla::Consumida
            }
            TeclaPulsada::Derecha => {
                match self.pestana {
                    Pestana::Pantallas if !self.pantallas.is_empty() => {
                        let n = self.pantallas.len();
                        self.elegida_pantalla = (self.elegida_pantalla + 1) % n;
                    }
                    Pestana::Ventanas if self.mostrar_pestanas() => {
                        self.pestana = Pestana::Pantallas;
                    }
                    _ => {}
                }
                Tecla::Consumida
            }
            TeclaPulsada::Caracter(' ') if self.pestana == Pestana::Ventanas => {
                self.compartir_audio = !self.compartir_audio;
                Tecla::Consumida
            }
            TeclaPulsada::Intro if self.tiene_seleccion_valida() => Tecla::Hacer(self.aceptar()),
            _ => Tecla::Ignorada,
        }
    }

    fn subtitulo(&self) -> String {
        let es = super::t("es", "en") == "es";
        match (self.permitir_ventanas, self.permitir_pantallas, es) {
            (true, true, true) => format!("«{}» quiere ver una aplicación o tu pantalla.", self.app),
            (true, true, false) => format!("“{}” wants to view an app or your screen.", self.app),
            (true, false, true) => format!("«{}» quiere ver una aplicación.", self.app),
            (true, false, false) => format!("“{}” wants to view an application.", self.app),
            (false, _, true) => format!("«{}» quiere ver tu pantalla.", self.app),
            (false, _, false) => format!("“{}” wants to see your screen.", self.app),
        }
    }

    fn vista_pestanas(&self, interior: f32) -> PanelElement<'_> {
        let ancho_seg = (interior - 6.0) / 2.0;
        let item = |etiqueta: &'static str, p: Pestana| {
            let activa = self.pestana == p;
            let sobre = self.sobre == Zona::Pestana(p);
            let fondo = if activa {
                tema::card()
            } else if sobre {
                tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.06)
            } else {
                Color::TRANSPARENT
            };
            container(
                text(etiqueta)
                    .size(13.0)
                    .font(Font {
                        weight: if activa {
                            Weight::Semibold
                        } else {
                            Weight::Normal
                        },
                        ..Font::DEFAULT
                    })
                    .color(if activa { tema::texto() } else { tema::texto2() }),
            )
            .center_x(ancho_seg)
            .center_y(PESTANA_H - 6.0)
            .style(move |_| iced_widget::container::Style {
                background: (!fondo.eq(&Color::TRANSPARENT)).then_some(fondo.into()),
                border: Border {
                    radius: tema::R_BOTON_PEQUENO.into(),
                    width: if activa { 0.5 } else { 0.0 },
                    color: if activa {
                        tema::borde()
                    } else {
                        Color::TRANSPARENT
                    },
                },
                ..Default::default()
            })
        };

        container(
            row![
                item(super::t("Aplicaciones", "Apps"), Pestana::Ventanas),
                item(super::t("Pantallas", "Screens"), Pestana::Pantallas),
            ]
            .padding(3),
        )
        .width(interior)
        .height(PESTANA_H)
        .style(|_| iced_widget::container::Style {
            background: Some(tema::superficie_en_tarjeta().into()),
            border: Border {
                radius: tema::R_CONTROL.into(),
                width: 1.0,
                color: tema::borde(),
            },
            ..Default::default()
        })
        .into()
    }

    fn vista_ventanas(&self, interior: f32) -> PanelElement<'_> {
        let alto_lista = self.alto_lista_ventanas();
        let lista: PanelElement<'_> = if self.ventanas.is_empty() {
            container(
                text(super::t(
                    "No hay aplicaciones abiertas",
                    "No open applications",
                ))
                .size(tema::T_CUERPO)
                .color(tema::texto2()),
            )
            .center_x(interior)
            .center_y(alto_lista)
            .style(|_| iced_widget::container::Style {
                background: Some(tema::superficie_en_tarjeta().into()),
                border: Border {
                    radius: tema::R_CONTROL.into(),
                    width: 1.0,
                    color: tema::borde(),
                },
                ..Default::default()
            })
            .into()
        } else {
            let hay_scroll = self.ventanas.len() > VISIBLES_VENTANA;
            let ancho_fila = if hay_scroll { interior - 10.0 } else { interior };
            let ancho_texto = ancho_fila - 28.0 - 32.0 - 12.0 - 6.0;
            let visibles = self.ventanas.len().min(VISIBLES_VENTANA);
            let mut col = column![];
            for vis in 0..visibles {
                let idx = self.primera_ventana + vis;
                let Some(v) = self.ventanas.get(idx) else {
                    continue;
                };
                let activa = idx == self.elegida_ventana;
                let sobre = self.sobre == Zona::Ventana(idx);
                let icono_el: PanelElement<'_> = match (&v.icono, &self.icono_ventana_defecto) {
                    (Some(img), _) => icono::ver(img, 32.0, 32.0),
                    // El de por defecto es de trazo blanco: sin teñir no se
                    // veía sobre la tarjeta clara.
                    (None, Some(img)) => icono::ver_teñido(img, 32.0, Some(tema::texto())),
                    (None, None) => container(Space::new())
                        .width(32.0)
                        .height(32.0)
                        .style(|_| iced_widget::container::Style {
                            background: Some(tema::alfa(tema::acento(), 0.16).into()),
                            border: Border {
                                radius: 8.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .into(),
                };
                let linea1_raw = if v.datos.titulo.trim().is_empty() {
                    v.app_legible.as_str()
                } else {
                    v.datos.titulo.as_str()
                };
                let linea1 = super::recortar_texto(linea1_raw, ancho_texto, tema::T_CUERPO);
                let sub_raw = match (&v.datos.detalle, v.datos.titulo.trim().is_empty()) {
                    (Some(det), false) => {
                        format!(
                            "{} · {} · {}×{}",
                            v.app_legible, det, v.datos.ancho, v.datos.alto
                        )
                    }
                    (Some(det), true) => format!("{det} · {}×{}", v.datos.ancho, v.datos.alto),
                    (None, false) => format!("{} · {}×{}", v.app_legible, v.datos.ancho, v.datos.alto),
                    (None, true) => format!("{}×{}", v.datos.ancho, v.datos.alto),
                };
                let linea2 = super::recortar_texto(&sub_raw, ancho_texto, 11.5);
                let fondo_fila = if activa {
                    tema::alfa(tema::acento(), if sobre { 0.22 } else { 0.14 })
                } else if sobre {
                    tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.06)
                } else {
                    Color::TRANSPARENT
                };

                let fila = container(
                    row![
                        icono_el,
                        Space::new().width(12),
                        column![
                            text(linea1)
                                .size(tema::T_CUERPO)
                                .font(Font {
                                    weight: if activa {
                                        Weight::Semibold
                                    } else {
                                        Weight::Medium
                                    },
                                    ..Font::DEFAULT
                                })
                                .color(tema::texto()),
                            Space::new().height(2),
                            text(linea2)
                                .size(11.5)
                                .color(if activa { tema::acento() } else { tema::texto2() }),
                        ]
                        .width(Length::Fill),
                    ]
                    .align_y(Vertical::Center),
                )
                .padding([0, 12])
                .width(ancho_fila)
                .height(FILA_VENTANA_H)
                .center_y(FILA_VENTANA_H)
                .style(move |_| iced_widget::container::Style {
                    background: (!fondo_fila.eq(&Color::TRANSPARENT)).then_some(fondo_fila.into()),
                    border: Border {
                        radius: (tema::R_CONTROL - 2.0).into(),
                        width: if activa { 1.5 } else { 0.0 },
                        color: if activa {
                            tema::acento()
                        } else {
                            Color::TRANSPARENT
                        },
                    },
                    ..Default::default()
                });
                col = col.push(fila);
            }

            let contenido_lista: PanelElement<'_> = if hay_scroll {
                let total = self.ventanas.len() as f32;
                let frac_h = (VISIBLES_VENTANA as f32 / total).clamp(0.15, 1.0);
                let pulgar_h = (alto_lista - 12.0) * frac_h;
                let max_primera = (self.ventanas.len() - VISIBLES_VENTANA).max(1) as f32;
                let pos_frac = self.primera_ventana as f32 / max_primera;
                let y_pulgar = 6.0 + ((alto_lista - 12.0) - pulgar_h) * pos_frac;
                let barra = stack![
                    Space::new().width(8).height(alto_lista),
                    container(
                        container(Space::new().width(4).height(pulgar_h)).style(|_| {
                            iced_widget::container::Style {
                                background: Some(tema::alfa(tema::tinta(), 0.25).into()),
                                border: Border {
                                    radius: 2.0.into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }
                        }),
                    )
                    .padding(iced_core::Padding::ZERO.top(y_pulgar).right(4.0)),
                ];
                row![col, barra].into()
            } else {
                col.into()
            };

            container(contenido_lista)
                .width(interior)
                .height(alto_lista)
                .style(|_| iced_widget::container::Style {
                    background: Some(tema::superficie_en_tarjeta().into()),
                    border: Border {
                        radius: tema::R_CONTROL.into(),
                        width: 1.0,
                        color: tema::borde(),
                    },
                    ..Default::default()
                })
                .into()
        };

        let sobre_audio = self.sobre == Zona::Audio;
        let icono_audio_el: PanelElement<'_> = match &self.icono_audio {
            Some(ic) => icono::ver_teñido(
                ic,
                18.0,
                Some(if self.compartir_audio {
                    tema::acento()
                } else {
                    tema::texto2()
                }),
            ),
            None => text("🔊")
                .size(15)
                .color(if self.compartir_audio {
                    tema::acento()
                } else {
                    tema::texto2()
                })
                .into(),
        };
        let audio_lbl = super::recortar_texto(
            super::t(
                "Compartir audio de esta aplicación",
                "Share this app's audio",
            ),
            interior - 28.0 - 18.0 - 10.0 - 44.0 - 16.0,
            13.0,
        );
        let fila_audio = container(
            row![
                icono_audio_el,
                Space::new().width(10),
                text(audio_lbl)
                    .size(13.0)
                    .font(Font {
                        weight: Weight::Medium,
                        ..Font::DEFAULT
                    })
                    .color(tema::texto()),
                Space::new().width(Length::Fill),
                super::lista::interruptor(if self.compartir_audio { 1.0 } else { 0.0 }),
            ]
            .align_y(Vertical::Center),
        )
        .padding([0, 14])
        .width(interior)
        .height(FILA_AUDIO_H)
        .center_y(FILA_AUDIO_H)
        .style(move |_| iced_widget::container::Style {
            background: Some(
                if sobre_audio {
                    tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.06)
                } else {
                    tema::superficie_en_tarjeta()
                }
                .into(),
            ),
            border: Border {
                radius: tema::R_CONTROL.into(),
                width: 1.0,
                color: tema::borde(),
            },
            ..Default::default()
        });

        column![lista, Space::new().height(AUDIO_HUECO), fila_audio].into()
    }

    fn vista_pantallas(&self, interior: f32) -> PanelElement<'_> {
        if self.pantallas.is_empty() {
            return container(
                text(super::t("Sin pantallas disponibles", "No displays available"))
                    .size(tema::T_CUERPO)
                    .color(tema::texto2()),
            )
            .width(interior)
            .height(CELDA_H)
            .align_x(Horizontal::Center)
            .align_y(Vertical::Center)
            .into();
        }
        let cols = self.cols_pantallas();
        let filas = self.filas_pantallas();
        let celda_w = self.ancho_celda_pantalla();
        let ancho_max_nombre = celda_w - 24.0;
        let mut grid = column![].spacing(HUECO).align_x(Horizontal::Center);

        for f in 0..filas {
            let mut celdas = row![].spacing(HUECO);
            let inicio = f * cols;
            let fin = (inicio + cols).min(self.pantallas.len());
            for (i, pantalla) in self.pantallas[inicio..fin].iter().enumerate() {
                let idx = inicio + i;
                let activa = idx == self.elegida_pantalla;
                let sobre = self.sobre == Zona::Pantalla(idx);
                let icono_pantalla: PanelElement<'_> = match &self.icono_monitor {
                    Some(ic) => icono::ver_teñido(
                        ic,
                        32.0,
                        Some(if activa {
                            tema::acento()
                        } else {
                            tema::texto2()
                        }),
                    ),
                    None => text("▣")
                        .size(30)
                        .color(if activa {
                            tema::acento()
                        } else {
                            tema::texto2()
                        })
                        .into(),
                };
                let nombre = super::recortar_texto(&pantalla.nombre, ancho_max_nombre, tema::T_CUERPO);
                let sub = if activa {
                    format!(
                        "{} · {}×{}",
                        super::t("Seleccionada", "Selected"),
                        pantalla.ancho,
                        pantalla.alto
                    )
                } else {
                    format!("{}×{}", pantalla.ancho, pantalla.alto)
                };
                let sub = super::recortar_texto(&sub, ancho_max_nombre, 11.5);
                celdas = celdas.push(
                    container(
                        column![
                            icono_pantalla,
                            Space::new().height(8),
                            text(nombre)
                                .size(tema::T_CUERPO)
                                .font(Font {
                                    weight: Weight::Medium,
                                    ..Font::DEFAULT
                                })
                                .color(tema::texto()),
                            Space::new().height(2),
                            text(sub)
                                .size(11.5)
                                .font(Font {
                                    weight: if activa {
                                        Weight::Medium
                                    } else {
                                        Weight::Normal
                                    },
                                    ..Font::DEFAULT
                                })
                                .color(if activa {
                                    tema::acento()
                                } else {
                                    tema::texto2()
                                }),
                        ]
                        .align_x(Horizontal::Center),
                    )
                    // `center_x/center_y` con el tamaño, no `.width().height()`
                    // seguido de `.center(Fill)`: `center(len)` fija **ancho y
                    // alto** a `len`, así que el `Fill` se comía el tamaño de la
                    // celda y esta se estiraba hasta el borde de la tarjeta.
                    .center_x(celda_w)
                    .center_y(CELDA_H)
                    .style(move |_| iced_widget::container::Style {
                        background: Some(
                            if activa {
                                tema::alfa(tema::acento(), if sobre { 0.22 } else { 0.14 })
                            } else if sobre {
                                tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.06)
                            } else {
                                tema::superficie_en_tarjeta()
                            }
                            .into(),
                        ),
                        border: Border {
                            radius: tema::R_CONTROL.into(),
                            width: if activa { 2.0 } else { 1.0 },
                            color: if activa {
                                tema::acento()
                            } else {
                                tema::borde()
                            },
                        },
                        ..Default::default()
                    }),
                );
            }
            grid = grid.push(celdas);
        }

        container(grid)
            .width(interior)
            .align_x(Horizontal::Center)
            .into()
    }

    // 0.1.0
    pub fn view(&self) -> PanelElement<'_> {
        let icono_el: PanelElement<'_> = match &self.icono_cabecera {
            Some(ic) => icono::ver(ic, ICONO_CABECERA, ICONO_CABECERA),
            None => Space::new()
                .width(ICONO_CABECERA)
                .height(ICONO_CABECERA)
                .into(),
        };
        let (ancho_contenido, _) = self.contenido_size();
        let interior = ancho_contenido - MARGEN * 2.0;
        let sub_recortado = super::recortar_texto(&self.subtitulo(), interior, tema::T_CUERPO);
        let cabecera = column![
            icono_el,
            Space::new().height(ICONO_AIRE),
            container(
                text(super::t("Compartir pantalla", "Share screen"))
                    .size(17.0)
                    .font(Font {
                        weight: Weight::Bold,
                        ..Font::DEFAULT
                    })
                    .color(tema::texto()),
            )
            .height(LH_TITULO)
            .center_y(LH_TITULO),
            Space::new().height(4),
            container(text(sub_recortado).size(tema::T_CUERPO).color(tema::texto2()))
                .height(LH_SUB)
                .center_y(LH_SUB),
        ]
        .align_x(Horizontal::Center);

        let cuerpo = match self.pestana {
            Pestana::Ventanas => self.vista_ventanas(interior),
            Pestana::Pantallas => self.vista_pantallas(interior),
        };

        let botones = row![
            self.boton(super::t("Cancelar", "Cancel"), 0, false),
            Space::new().width(HUECO),
            self.boton(
                super::t("Compartir", "Share"),
                1,
                !self.tiene_seleccion_valida(),
            ),
        ];

        let mut contenido = column![cabecera, Space::new().height(CABECERA_HUECO)];
        if self.mostrar_pestanas() {
            contenido = contenido
                .push(self.vista_pestanas(interior))
                .push(Space::new().height(PESTANA_HUECO));
        }
        contenido = contenido
            .push(cuerpo)
            .push(Space::new().height(BOTONES_HUECO))
            .push(
                container(botones)
                    .width(Length::Fill)
                    .align_x(Horizontal::Right),
            );

        let tarjeta = container(contenido.align_x(Horizontal::Center))
            .padding(MARGEN)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(tarjeta);
        container(tarjeta).padding(MARGEN_SOMBRA).into()
    }

    // 0.1.0
    fn boton(&self, texto: &'static str, indice: usize, deshabilitado: bool) -> PanelElement<'_> {
        let principal = indice == 1;
        let sobre = !deshabilitado && self.sobre == Zona::Boton(indice);
        let fondo = if principal {
            if deshabilitado {
                tema::alfa(tema::acento(), 0.45)
            } else if sobre {
                tema::mezclar(tema::acento(), Color::WHITE, 0.10)
            } else {
                tema::acento()
            }
        } else if sobre {
            tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.08)
        } else {
            tema::superficie_en_tarjeta()
        };
        container(
            text(texto)
                .size(tema::T_CUERPO)
                .font(Font {
                    weight: Weight::Medium,
                    ..Font::DEFAULT
                })
                .color(if principal {
                    if deshabilitado {
                        tema::alfa(Color::WHITE, 0.7)
                    } else {
                        Color::WHITE
                    }
                } else {
                    tema::texto()
                }),
        )
        .center_x(BOTON_W)
        .center_y(BOTON_H)
        .align_y(Vertical::Center)
        .style(move |_| iced_widget::container::Style {
            background: Some(fondo.into()),
            border: Border {
                radius: tema::R_CONTROL.into(),
                width: if principal { 0.0 } else { 1.0 },
                color: if principal {
                    Color::TRANSPARENT
                } else {
                    tema::borde()
                },
            },
            ..Default::default()
        })
        .into()
    }
}

// 0.1.0
fn tarjeta(_: &iced_widget::Theme) -> iced_widget::container::Style {
    iced_widget::container::Style {
        background: Some(tema::material_fondo(tema::card()).into()),
        border: Border {
            radius: tema::R_TARJETA.into(),
            width: 1.0,
            color: tema::material_borde(tema::borde()),
        },
        // Popover y no modal aunque sea un diálogo: la de modal pide 56 px
        // alrededor y el búfer reserva 22.
        shadow: tema::sombra_popover(),
        ..Default::default()
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn pantallas_ejemplo() -> Vec<Pantalla> {
        vec![
            Pantalla {
                nombre: "eDP-1".into(),
                ancho: 1920,
                alto: 1080,
            },
            Pantalla {
                nombre: "HDMI-A-1".into(),
                ancho: 2560,
                alto: 1440,
            },
        ]
    }

    fn ventanas_ejemplo(cuantas: usize) -> Vec<Ventana> {
        (0..cuantas)
            .map(|i| Ventana {
                titulo: format!("Ventana #{i}"),
                app: format!("App {i}"),
                app_id: format!("app-{i}"),
                ancho: 1280,
                alto: 720,
                detalle: None,
            })
            .collect()
    }

    fn solo_pantallas() -> Compartir {
        Compartir::new(7, "Firefox".into(), pantallas_ejemplo(), Vec::new(), true, false)
    }

    fn mixto(ventanas: usize) -> Compartir {
        Compartir::new(
            11,
            "Discord".into(),
            pantallas_ejemplo(),
            ventanas_ejemplo(ventanas),
            true,
            true,
        )
    }

    #[test]
    fn el_raton_elige_pantalla_y_comparte() {
        let mut c = solo_pantallas();
        let x = MARGEN_SOMBRA + c.pantallas_x(0) + CELDA_W + HUECO + CELDA_W / 2.0;
        let y = MARGEN_SOMBRA + c.y_cuerpo() + CELDA_H / 2.0;
        assert!(c.puntero(Some((x, y))));
        assert!(c.pulsar(x, y).is_none());

        let bx = MARGEN_SOMBRA + c.botones_x() + BOTON_W + HUECO + BOTON_W / 2.0;
        let by = MARGEN_SOMBRA + c.botones_y() + BOTON_H / 2.0;
        assert_eq!(
            c.pulsar(bx, by),
            Some(Accion::Compartir {
                sesion: 7,
                fuente: Some(FuenteCompartir::Pantalla(1)),
            })
        );
    }

    #[test]
    fn elige_ventana_alterna_audio_y_cambia_a_pantallas() {
        let mut c = mixto(3);
        // Al abrir con ventanas disponibles empieza en Aplicaciones.
        let vx = MARGEN_SOMBRA + MARGEN + 40.0;
        let vy = MARGEN_SOMBRA + c.y_cuerpo() + FILA_VENTANA_H * 1.5;
        assert!(c.pulsar(vx, vy).is_none());

        // Alternar el interruptor de audio (default true -> false).
        let ay = MARGEN_SOMBRA + c.y_audio() + FILA_AUDIO_H / 2.0;
        assert!(c.pulsar(vx, ay).is_none());

        let bx = MARGEN_SOMBRA + c.botones_x() + BOTON_W + HUECO + BOTON_W / 2.0;
        let by = MARGEN_SOMBRA + c.botones_y() + BOTON_H / 2.0;
        assert_eq!(
            c.pulsar(bx, by),
            Some(Accion::Compartir {
                sesion: 11,
                fuente: Some(FuenteCompartir::Ventana {
                    indice: 1,
                    audio: false,
                }),
            })
        );

        // Cambiar a la pestaña Pantallas por clic y elegir la primera.
        let tx = MARGEN_SOMBRA + c.contenido_size().0 - MARGEN - 40.0;
        let ty = MARGEN_SOMBRA + c.y_pestanas() + PESTANA_H / 2.0;
        assert!(c.pulsar(tx, ty).is_none());
        let bx2 = MARGEN_SOMBRA + c.botones_x() + BOTON_W + HUECO + BOTON_W / 2.0;
        let by2 = MARGEN_SOMBRA + c.botones_y() + BOTON_H / 2.0;
        assert_eq!(
            c.pulsar(bx2, by2),
            Some(Accion::Compartir {
                sesion: 11,
                fuente: Some(FuenteCompartir::Pantalla(0)),
            })
        );
    }

    #[test]
    fn teclado_navega_scroll_espacio_y_tab() {
        let mut c = mixto(7);
        assert!(matches!(c.tecla(TeclaPulsada::Abajo), Tecla::Consumida));
        assert!(matches!(c.tecla(TeclaPulsada::Abajo), Tecla::Consumida));
        // Espacio alterna compartir audio (de true a false) y luego vuelve a true.
        assert!(matches!(
            c.tecla(TeclaPulsada::Caracter(' ')),
            Tecla::Consumida
        ));
        assert!(matches!(
            c.tecla(TeclaPulsada::Intro),
            Tecla::Hacer(Accion::Compartir {
                sesion: 11,
                fuente: Some(FuenteCompartir::Ventana {
                    indice: 2,
                    audio: false,
                }),
            })
        ));

        assert!(c.desplazar(FILA_VENTANA_H * 2.0));
        assert_eq!(c.primera_ventana, 2);

        assert!(matches!(c.tecla(TeclaPulsada::Tabulador), Tecla::Consumida));
        assert_eq!(c.pestana, Pestana::Pantallas);
    }

    #[test]
    fn cancelar_y_escape_contestan_que_no() {
        let mut c = solo_pantallas();
        let bx = MARGEN_SOMBRA + c.botones_x() + BOTON_W / 2.0;
        let by = MARGEN_SOMBRA + c.botones_y() + BOTON_H / 2.0;
        assert_eq!(
            c.pulsar(bx, by),
            Some(Accion::Compartir {
                sesion: 7,
                fuente: None,
            })
        );
        // Escape no cierra a secas: manda la negativa, porque el portal está
        // bloqueado esperándola.
        assert!(matches!(
            c.tecla(TeclaPulsada::Escape),
            Tecla::Hacer(Accion::Compartir { fuente: None, .. })
        ));
    }

    #[test]
    fn pulsar_compartir_sin_pantallas_ni_ventanas_no_acepta_indice_invalido() {
        let mut c = Compartir::new(9, "App".into(), Vec::new(), Vec::new(), true, true);
        let by = MARGEN_SOMBRA + c.botones_y() + BOTON_H / 2.0;
        let bx_ok = MARGEN_SOMBRA + c.botones_x() + BOTON_W + HUECO + BOTON_W / 2.0;
        assert_eq!(c.pulsar(bx_ok, by), None);
        let bx_cancel = MARGEN_SOMBRA + c.botones_x() + BOTON_W / 2.0;
        assert_eq!(
            c.pulsar(bx_cancel, by),
            Some(Accion::Compartir {
                sesion: 9,
                fuente: None,
            })
        );
    }

    #[test]
    fn pestana_pantallas_vacia_renderiza_y_cuadra_altura() {
        let c = Compartir::new(10, "App".into(), Vec::new(), Vec::new(), true, false);
        assert_eq!(c.pestana, Pestana::Pantallas);
        assert_eq!(c.alto_cuerpo(), CELDA_H);
        let _ = c.view();
    }
}

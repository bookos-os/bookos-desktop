use bookos_shell::bloqueo::{self, Peticion};
use bookos_shell::confirmacion::Confirmacion;
use bookos_shell::{Icono, Link, Network, icono, tema};
use iced::font::Weight;
use iced::widget::{
    Space, Stack, button, column, container, image, mouse_area, row, svg, text, text_input,
};
use iced::{Border, Center, Color, Element, Fill, Font, Padding, Right, Size};

use crate::sistema::{DISTRIBUCIONES, Idioma};
use crate::usuarios::Persona;
use crate::{
    Acceso, CargaSesion, Estado, FaseCarga, Mensaje, Operacion, Panel, SACUDIDA, TipoEntrada,
};

/// Lo que se ve mientras llega el fondo: el mismo casi negro que el compositor
/// pone en los monitores sin imagen durante el bloqueo.
pub const FONDO: Color = Color::from_rgb(0.015, 0.02, 0.03);
/// El avatar elegido y lo que mide uno de los de al lado respecto a él.
const AVATAR: f32 = 96.0;
const VECINO: f32 = 0.5833;
/// Del elegido al primero de al lado, y de ahí en adelante.
const PRIMER_PASO: f32 = 128.0;
const PASO: f32 = 104.0;
const ANCHO_CAMPO: f32 = 304.0;
const BOTON_CAMPO: f32 = 32.0;
const ALTO_MENSAJE: f32 = 28.0;
/// Los ocho radios de `cargando`, uno por paso, como en el bloqueo.
const VUELTA_RUEDA: f32 = 0.9;
const MARGEN: f32 = 28.0;
const BOTON_ESTADO: f32 = 32.0;
const ICONO_ESTADO: f32 = tema::ICONO_PANEL;
/// Ancho y márgenes de las tarjetas emergentes del escritorio (`emergente::{energia,lista}.rs`).
const ANCHO_PANEL: f32 = 336.0;
const MARGEN_PANEL: f32 = 16.0;
const INTERIOR_PANEL: f32 = ANCHO_PANEL - MARGEN_PANEL * 2.0;
const GRUPO_PANEL: f32 = 6.0;
const BALDOSA_PANEL: f32 = INTERIOR_PANEL - GRUPO_PANEL * 2.0;
const CAPSULA_PAD: f32 = 6.0;

pub const TECLADO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><g transform="translate(-0.960 -0.960) scale(1.08)"><mask id="bp-teclado-13" maskUnits="userSpaceOnUse" x="-2" y="-2" width="28" height="28"><rect x="-2" y="-2" width="28" height="28" fill="#fff"/><path d="M6.500 10h.01M10 10h.01M14 10h.01M17.500 10h.01M6.500 14h.01M17.500 14h.01" fill="none" stroke="#000" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.500 14h5" fill="none" stroke="#000" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/></mask><g mask="url(#bp-teclado-13)"><rect x="2" y="5.5" width="20" height="13" rx="3.2" fill="#ffffff"/></g></g></svg>"##;

type Elemento<'a> = Element<'a, Mensaje>;

/// Una cuenta de la fila, ya colocada.
pub struct Puesta {
    pub cual: usize,
    /// El centro, desde la izquierda de la pantalla.
    pub centro: f32,
    pub lado: f32,
    alfa: f32,
    /// Cuánto se ve su nombre: el de la elegida va aparte, más grande.
    nombre: f32,
}

/// Tinta adaptada al tema actual sobre las superficies (`fondo_campo`), igual que `bloqueo.rs`.
fn tinta_campo(a: f32) -> Color {
    tema::alfa(bloqueo::tinta_campo(), a)
}

/// El color de aviso de un error, legible sobre las superficies de cada tema.
// añadido en la 0.2.4 -- los mismos que el bloqueo
fn rojo_aviso() -> Color {
    tema::hex(if tema::es_claro() { 0xb3141b } else { 0xff8a8a })
}

// 0.1.1
fn peso(weight: Weight) -> Font {
    Font {
        weight,
        ..Font::DEFAULT
    }
}

// 0.1.1
fn alto(valor: f32) -> Space {
    Space::new().height(valor.max(0.0))
}

// 0.1.1
fn pictograma<'a>(icono: &Icono, ancho: f32, alto: f32, color: Option<Color>) -> Elemento<'a> {
    match icono {
        // El alfa va aparte: el teñido de un SVG sustituye el color y no hace
        // caso de su transparencia (una sombra al 35 % salía negra maciza).
        Icono::Svg(dibujo) => svg(dibujo.clone())
            .width(ancho)
            .height(alto)
            .opacity(color.map_or(1.0, |c| c.a))
            .style(move |_, _| svg::Style {
                color: color.map(|c| Color { a: 1.0, ..c }),
            })
            .into(),
        Icono::Raster(foto) => image(foto.clone()).width(ancho).height(alto).into(),
    }
}

fn propio<'a>(nombre: &str, lado: f32, color: Color) -> Elemento<'a> {
    match icono::propio(nombre) {
        Some(icono) => pictograma(&icono, lado, lado, Some(color)),
        None => Space::new().width(lado).height(lado).into(),
    }
}

fn solido<'a>(nombre: &str, lado: f32, color: Color) -> Elemento<'a> {
    match icono::propio_solido(nombre) {
        Some(icono) => pictograma(&icono, lado, lado, Some(color)),
        None => propio(nombre, lado, color),
    }
}

fn encendido_colores() -> (Color, Color) {
    let acento = tema::acento();
    if tema::es_claro() || tema::contraste(Color::WHITE, acento) < 3.0 {
        (acento, tema::sobre_acento())
    } else {
        (Color::WHITE, acento)
    }
}

/// Título de tarjeta de escritorio (`emergente::control::titulo`).
fn titulo_panel<'a>(texto: &'a str, u: f32, alfa: f32) -> Elemento<'a> {
    text(texto)
        .size(17.0 * u)
        .font(peso(Weight::Bold))
        .color(tema::alfa(tema::texto(), alfa))
        .into()
}

/// Grupo gris redondeado dentro de una tarjeta (`emergente::lista::grupo`).
fn grupo_panel<'a>(contenido: Elemento<'a>, u: f32, alfa: f32) -> Elemento<'a> {
    container(contenido)
        .width(INTERIOR_PANEL * u)
        .padding(GRUPO_PANEL * u)
        .style(move |_| container::Style {
            background: Some(tema::alfa(tema::superficie_en_tarjeta(), alfa).into()),
            border: Border {
                radius: (tema::R_TARJETA * u).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// Selector segmentado con píldora deslizante (`emergente::energia::selector`).
fn capsula_segmentada<'a>(
    opciones: Vec<(&'a str, Mensaje)>,
    posicion: f32,
    alto_capsula: f32,
    u: f32,
    alfa: f32,
) -> Elemento<'a> {
    let n = opciones.len().max(1);
    let ancho_seg = (INTERIOR_PANEL - CAPSULA_PAD * 2.0) / n as f32;
    let alto_pulgar = alto_capsula - CAPSULA_PAD * 2.0;

    let pista = container(Space::new())
        .width(INTERIOR_PANEL * u)
        .height(alto_capsula * u)
        .style(move |_| container::Style {
            background: Some(tema::alfa(tema::superficie_en_tarjeta(), alfa).into()),
            border: Border {
                radius: (alto_capsula * 0.5 * u).into(),
                ..Default::default()
            },
            ..Default::default()
        });

    let pulgar_color = tema::texto();
    let pulgar = container(Space::new())
        .width(ancho_seg * u)
        .height(alto_pulgar * u)
        .style(move |_| container::Style {
            background: Some(tema::alfa(pulgar_color, alfa).into()),
            border: Border {
                radius: (alto_pulgar * 0.5 * u).into(),
                ..Default::default()
            },
            ..Default::default()
        });

    let pulgar_pos = container(pulgar)
        .width(INTERIOR_PANEL * u)
        .height(alto_capsula * u)
        .padding(Padding {
            left: (CAPSULA_PAD + posicion * ancho_seg).max(0.0) * u,
            top: CAPSULA_PAD * u,
            ..Padding::ZERO
        });

    let tinta_elegido = tema::tinta_sobre(pulgar_color);
    let mut fila = row![];
    for (i, (etiqueta, msg)) in opciones.into_iter().enumerate() {
        let elegido = (1.0 - (posicion - i as f32).abs()).clamp(0.0, 1.0);
        let color = tema::alfa(tema::mezclar(tema::texto2(), tinta_elegido, elegido), alfa);
        let font = peso(if elegido > 0.5 {
            Weight::Semibold
        } else {
            Weight::Medium
        });
        fila = fila.push(
            button(
                container(
                    text(etiqueta)
                        .size(13.0 * u)
                        .font(font)
                        .color(color),
                )
                .width(ancho_seg * u)
                .height(alto_capsula * u)
                .center_x(ancho_seg * u)
                .center_y(alto_capsula * u),
            )
            .width(ancho_seg * u)
            .height(alto_capsula * u)
            .padding(0)
            .on_press(msg)
            .style(|_, _| sin_fondo()),
        );
    }

    Stack::new()
        .push(pista)
        .push(pulgar_pos)
        .push(
            container(fila)
                .width(INTERIOR_PANEL * u)
                .height(alto_capsula * u)
                .padding(Padding {
                    left: CAPSULA_PAD * u,
                    ..Padding::ZERO
                }),
        )
        .into()
}

/// Interruptor deslizante de escritorio (`emergente::lista::interruptor`).
fn interruptor_panel<'a>(avance: f32, u: f32, alfa: f32, msg: Mensaje) -> Elemento<'a> {
    let ancho = 46.0;
    let alto = 28.0;
    let lado = alto - 6.0;
    let bolita = container(Space::new())
        .width(lado * u)
        .height(lado * u)
        .style(move |_| container::Style {
            background: Some(Color {
                a: alfa,
                ..Color::WHITE
            }
            .into()),
            border: Border {
                radius: (lado * 0.5 * u).into(),
                ..Default::default()
            },
            shadow: iced::Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.2 * alfa),
                offset: iced::Vector::new(0.0, 1.0 * u),
                blur_radius: 3.0 * u,
            },
            ..Default::default()
        });
    let recorrido = ((ancho - alto) * avance).max(0.0) * u;
    let pista = container(
        row![Space::new().width(recorrido), bolita].align_y(Center),
    )
    .width(ancho * u)
    .height(alto * u)
    .padding(3.0 * u)
    .style(move |_| container::Style {
        background: Some(
            tema::alfa(
                tema::mezclar(
                    tema::control_apagado(),
                    tema::acento(),
                    avance.clamp(0.0, 1.0),
                ),
                alfa,
            )
            .into(),
        ),
        border: Border {
            radius: (alto * 0.5 * u).into(),
            ..Default::default()
        },
        ..Default::default()
    });
    button(pista)
        .padding(0)
        .on_press(msg)
        .style(|_, _| sin_fondo())
        .into()
}

fn nivel_senal(senal: u8) -> usize {
    match senal {
        67.. => 2,
        34..=66 => 1,
        _ => 0,
    }
}

fn duracion_bateria(min: u32) -> String {
    match (min / 60, min % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

// 0.1.1
fn sin_fondo() -> button::Style {
    button::Style {
        background: None,
        ..Default::default()
    }
}

/// El avatar de una cuenta: su foto o su inicial en los tonos de su acento.
// 0.1.1
// modificado en la 0.2.4 -- sin aro: en la fila, quién está elegido lo dice el tamaño
fn avatar<'a>(persona: &Persona, lado: f32, alfa: f32) -> Elemento<'a> {
    // La miniatura mide 128: por encima se vería ampliada.
    let foto = if lado > 128.0 {
        &persona.foto
    } else {
        &persona.miniatura
    };
    if let Some(foto) = foto {
        return image(foto.clone())
            .width(lado)
            .height(lado)
            .opacity(alfa)
            .into();
    }
    let acento = persona.acento();
    let inicial = text(persona.inicial())
        .size((lado * 0.4).round())
        .font(peso(Weight::Semibold))
        .color(tema::alfa(bloqueo::tono_claro(acento), alfa));
    disco(inicial.into(), lado, tema::alfa(bloqueo::tono_oscuro(acento), alfa))
}

// añadido en la 0.2.4
fn disco<'a>(dentro: Elemento<'a>, lado: f32, relleno: Color) -> Elemento<'a> {
    container(dentro)
        .center_x(lado)
        .center_y(lado)
        .style(move |_| container::Style {
            background: Some(relleno.into()),
            border: Border {
                radius: (lado / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

// 0.1.1
fn separador_panel<'a>(ancho: f32, u: f32, alfa: f32) -> Elemento<'a> {
    container(
        container(Space::new().height(u.round()))
            .width(ancho * u)
            .style(move |_| container::Style {
                background: Some(tinta_campo(0.12 * alfa).into()),
                ..Default::default()
            }),
    )
    .center_x(Fill)
    .into()
}

impl Acceso {
    // 0.1.1
    fn paleta(&self) -> Option<crate::usuarios::Paleta> {
        self.personas.get(self.de)?.apariencia.paleta
    }

    // 0.1.1
    fn acento(&self) -> Color {
        self.paleta().map_or_else(tema::acento, |p| p.acento)
    }

    // 0.1.1
    fn sobre_acento(&self) -> Color {
        self.paleta().map_or(Color::WHITE, |p| p.sobre_acento)
    }

    // 0.1.1
    fn config(&self) -> bookos_shell::ConfigBloqueo {
        self.personas
            .get(self.de)
            .map(|p| p.apariencia.bloqueo)
            .unwrap_or_default()
    }

    // 0.1.1
    fn sacudida(&self) -> f32 {
        let t = self
            .fallo_desde
            .map_or(1.0, |desde| tema::avance(desde.elapsed(), SACUDIDA));
        (t * std::f32::consts::TAU * 3.0).sin() * (1.0 - t) * 11.0 * self.escala
    }

    // 0.1.1
    // modified 0.2.4 -- quitar la vista de carga no debe aclarar el fondo de golpe
    pub fn vista(&self) -> Elemento<'_> {
        if let Some(carga) = &self.carga_sesion {
            return self.carga(carga);
        }
        let [reloj_avance, nombre, estado_avance, campo] = self.entradas();
        let mut capas = Stack::new().width(Fill).height(Fill);
        // Siempre hay capa de fondo, aunque aún no se haya leído la foto: iced
        // reconoce los widgets por su puesto, y si aparecía después el campo
        // pasaba a ser otro y perdía el foco. Al encender el equipo la foto
        // llega tarde y lo tecleado se perdía.
        // modificado en la 0.2.4
        capas = capas.push(
            self.fondo_en_losas()
                .unwrap_or_else(|| Space::new().into()),
        );
        capas = capas.push(self.reloj(reloj_avance));
        capas = self.centro(capas, campo, nombre, None);
        capas = capas.push(self.fila_de_estado(estado_avance));
        let abierto = self.menu_avance();
        if abierto > 0.001 {
            let panel = self
                .panel_abierto
                .or(self.panel_visible)
                .unwrap_or(Panel::Energia);
            capas = capas
                .push(
                    mouse_area(Space::new().width(Fill).height(Fill))
                        .on_press(Mensaje::AbrirPanel(None)),
                )
                .push(self.panel_emergente(panel, abierto));
        }
        if let Some((peticion, aceptar)) = self.confirmacion {
            capas = capas.push(self.confirmacion_energia(peticion, aceptar));
        }
        let velo = if self.prototipo_relevo {
            self.atenuado_de_vuelta()
        } else {
            self.velo_entrada().max(self.atenuado_de_vuelta())
        };
        if velo > 0.002 {
            capas = capas.push(
                container(Space::new().width(Fill).height(Fill)).style(move |_| container::Style {
                    background: Some(Color {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: velo,
                    }
                    .into()),
                    ..Default::default()
                }),
            );
        }
        container(capas)
            .style(|_| container::Style {
                background: Some(FONDO.into()),
                ..Default::default()
            })
            .into()
    }

    // añadido en la 0.2.4
    fn fondo_en_losas(&self) -> Option<Elemento<'_>> {
        let fondo = self.fondo.as_ref()?;
        let Some((previo, desde)) = &self.fondo_previo else {
            return Some(losas(fondo, 1.0));
        };
        let Some(desde) = desde else {
            return Some(losas(previo, 1.0));
        };
        let llegado = tema::C_ENTRADA.eval(tema::avance(desde.elapsed(), tema::D_TEMA));
        Some(
            Stack::new()
                .push(losas(previo, 1.0))
                .push(losas(fondo, llegado))
                .into(),
        )
    }

    /// Mientras se inicia la sesión quedan quien entra y su fondo; lo demás se
    /// va como vino. Al confirmar PAM se oscurece hasta negro, que es como lo
    /// recoge el compositor, o en el relevo se queda el fondo solo.
    // modificado en la 0.2.4 -- el fondo en vez del emblema con la barra sobre negro
    // modified 0.2.4 -- al confirmar el prototipo se retira el velo sobre el fondo compartido
    // modificado en la 0.2.4 -- sin atenuar: el velo del fondo ya deja leer el estado
    fn carga<'a>(&'a self, carga: &CargaSesion) -> Elemento<'a> {
        let ida = tema::C_ENTRADA.eval(tema::avance(carga.desde.elapsed(), tema::D_TARJETA));
        let confirmado = carga.progreso_confirmado(std::time::Instant::now());
        let iniciando = matches!(self.estado, Estado::Ocupado(Operacion::Iniciar))
            || matches!(carga.fase, FaseCarga::ArranquePendiente | FaseCarga::Cediendo);
        let estado = match &self.estado {
            _ if iniciando => self.idioma.t("Iniciando sesión…", "Signing in…"),
            Estado::Aviso(aviso) => aviso.as_str(),
            _ => self.idioma.t("Comprobando el acceso…", "Checking sign-in…"),
        };
        let mut capas = Stack::new().width(Fill).height(Fill);
        if let Some(fondo) = self.fondo_en_losas() {
            capas = capas.push(fondo);
        }
        if let Some(limpio) = &self.fondo_limpio
            && confirmado > 0.0
        {
            capas = capas.push(losas(limpio, confirmado));
        }
        let queda = 1.0 - ida;
        if queda > 0.002 {
            capas = capas
                .push(self.reloj(queda))
                .push(self.fila_de_estado(queda));
        }
        // Con el negro por encima de todo no hace falta desvanecer también lo
        // que tapa; en el relevo no hay negro y se va solo.
        let visible = if self.relevo { 1.0 - confirmado } else { 1.0 };
        capas = self.centro(capas, queda, visible, Some((estado, ida * visible)));
        if !self.relevo && confirmado > 0.0 {
            capas = capas.push(container(Space::new().width(Fill).height(Fill)).style(
                move |_| container::Style {
                    background: Some(
                        Color {
                            a: confirmado,
                            ..Color::BLACK
                        }
                        .into(),
                    ),
                    ..Default::default()
                },
            ));
        }
        container(capas)
            .style(|_| container::Style {
                background: Some(Color::BLACK.into()),
                ..Default::default()
            })
            .into()
    }

    /// Lo que ocupa el reloj, para medir la foto de detrás.
    // añadido en la 0.2.4
    pub(crate) fn zona_reloj(&self) -> (f32, f32, f32, f32) {
        let (u, config) = (self.escala, self.config());
        let es = self.idioma == Idioma::Es;
        let ancho = bloqueo::ancho_reloj(&config, &self.hora, &self.fecha, es, u)
            .min(self.pantalla.width);
        (
            (self.pantalla.width - ancho) * config.reloj_x,
            self.pantalla.height * config.reloj_y,
            ancho,
            bloqueo::alto_reloj(&config) * u,
        )
    }

    /// La altura del centro de los avatares. La fila va donde el diseño, salvo
    /// que el reloj (apilado, o escrito en palabras) llegue hasta ahí.
    // añadido en la 0.2.4
    pub(crate) fn centro_fila(&self) -> f32 {
        let (u, config, alto) = (self.escala, self.config(), self.pantalla.height);
        let bajo_el_reloj = alto * config.reloj_y
            + (bloqueo::alto_reloj(&config) + 24.0 + AVATAR / 2.0) * u;
        (alto * 0.685)
            .max(bajo_el_reloj)
            .min(alto - 232.0 * u)
            .round()
    }

    /// Dónde cae cada cuenta con la fila como está ahora mismo.
    // añadido en la 0.2.4
    pub(crate) fn fila_puesta(&self) -> Vec<Puesta> {
        let (u, posicion) = (self.escala, self.fila.valor());
        let medio = self.pantalla.width / 2.0;
        (0..self.personas.len())
            .filter_map(|cual| {
                let d = cual as f32 - posicion;
                let lejos = d.abs().min(1.0);
                let corrido = PRIMER_PASO * lejos + PASO * (d.abs() - 1.0).max(0.0);
                // A píxeles pares: el centro no baila medio píxel al crecer.
                let lado = (AVATAR * (1.0 - (1.0 - VECINO) * lejos) * u / 2.0).round() * 2.0;
                let centro = (medio + corrido * d.signum() * u).round();
                let alfa = (6.0 - d.abs()).clamp(0.0, 1.0);
                let cabe = centro - PASO / 2.0 * u >= 0.0
                    && centro + PASO / 2.0 * u <= self.pantalla.width;
                (alfa > 0.0 && cabe).then_some(Puesta {
                    cual,
                    centro,
                    lado,
                    alfa,
                    nombre: (2.0 * lejos - 1.0).max(0.0) * alfa,
                })
            })
            .collect()
    }

    /// Una superficie del material puesto, con su trozo de cristal detrás. El
    /// sitio se calcula con el tamaño final porque el alto de un menú no se
    /// sabe hasta maquetarlo.
    // añadido en la 0.2.4
    fn superficie<'a>(
        &'a self,
        contenido: Elemento<'a>,
        radio: f32,
        (opaco, velo): (Color, Color),
        alfa: f32,
        sitio: impl Fn(Size) -> (f32, f32) + 'a,
    ) -> Elemento<'a> {
        let con_cristal = tema::cristal() && self.fondo.as_ref().is_some_and(|f| f.con_cristal());
        let caja = container(contenido).style(move |_| container::Style {
            background: (!con_cristal).then(|| tema::alfa(opaco, opaco.a * alfa).into()),
            border: Border {
                radius: radio.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        // Por el material y no por si ya hay foto: envolver el campo a mitad le
        // quitaría el foco (ver `vista`). Sin foto, `vidrio` no da trozo.
        if !tema::cristal() {
            return caja.into();
        }
        Stack::new()
            .push(caja)
            .push_under(iced::widget::responsive(move |tamano| {
                match self.vidrio(sitio(tamano), tamano, radio, velo) {
                    Some(trozo) => image(trozo)
                        .width(tamano.width)
                        .height(tamano.height)
                        .filter_method(image::FilterMethod::Nearest)
                        .opacity(alfa)
                        .into(),
                    None => Space::new().into(),
                }
            }))
            .into()
    }

    /// El trozo se guarda: iced reconoce las imágenes por su identificador, y
    /// uno nuevo por fotograma se volvería a convertir cada vez.
    // añadido en la 0.2.4
    fn vidrio(
        &self,
        (x, y): (f32, f32),
        tamano: Size,
        radio: f32,
        velo: Color,
    ) -> Option<image::Handle> {
        let px = |v: f32| (v * self.densidad).round();
        let medidas = (px(tamano.width) as u32, px(tamano.height) as u32);
        if medidas.0 == 0 || medidas.1 == 0 {
            return None;
        }
        let radio = px(radio);
        let clave = (
            (px(x) as i32, px(y) as i32),
            medidas,
            radio as u32,
            velo.into_rgba8(),
        );
        let mut guardados = self.vidrios.borrow_mut();
        if let Some((_, trozo)) = guardados.iter().find(|(c, _)| *c == clave) {
            return Some(trozo.clone());
        }
        let trozo = self
            .fondo
            .as_ref()?
            .vidrio(clave.0, medidas, radio, velo)?;
        // Campo, mensaje, disco y menú, con sitio para el que se está yendo.
        if guardados.len() >= 6 {
            guardados.remove(0);
        }
        guardados.push((clave, trozo.clone()));
        Some(trozo)
    }

    /// Los colores del campo y de lo que va suelto con él: opaco y velo.
    // añadido en la 0.2.4
    fn material_campo(&self) -> (Color, Color) {
        let bloque = tema::superficie_en_tarjeta();
        if tema::es_claro() || !tema::cristal() {
            let opaco = if tema::es_claro() {
                tema::card()
            } else {
                bloque
            };
            (opaco, tema::material_fondo(tema::card()))
        } else {
            // Un escalón por encima del bloque: con su tono justo, el campo no
            // se distinguía de una foto oscura.
            let claro = tema::mezclar(bloque, tema::tinta(), 0.12);
            (bloque, tema::alfa(claro, 0.6))
        }
    }

    /// Los de los menús.
    // añadido en la 0.2.4
    fn material_menu(&self) -> (Color, Color) {
        (tema::card(), tema::material_fondo(tema::card()))
    }

    /// La posición elegida para Meta+L debe sobrevivir también al salir de la sesión.
    // modificado en la 0.2.4 -- el reloj se dibuja en el mismo componente que el bloqueo
    // modificado en la 0.2.4 -- con tinta oscura si la foto de detrás es clara
    // 0.1.1
    fn reloj(&self, alfa: f32) -> Elemento<'_> {
        let (u, config) = (self.escala, self.config());
        column![
            alto(self.pantalla.height * config.reloj_y + (1.0 - alfa) * 22.0 * u),
            bloqueo::reloj_con_tinta(
                &config,
                &self.hora,
                &self.fecha,
                self.idioma == Idioma::Es,
                self.acento(),
                (self.pantalla.width, u),
                alfa,
                self.tintas.reloj,
            ),
        ]
        .into()
    }

    // 0.1.1
    fn boton_estado<'a>(
        &'a self,
        contenido: Elemento<'a>,
        cual: Panel,
        circular: bool,
    ) -> Elemento<'a> {
        let u = self.escala;
        let alto_boton = BOTON_ESTADO * u;
        let activo = self.panel_abierto == Some(cual) && self.menu.destino() > 0.0;
        let tinta = bloqueo::tinta_foto(self.tintas.estado);
        let caja = if circular {
            container(contenido)
                .center_x(alto_boton)
                .center_y(alto_boton)
        } else {
            container(contenido)
                .padding([0.0, 9.0 * u])
                .center_y(alto_boton)
        };
        button(caja)
            .padding(0)
            .on_press(Mensaje::AbrirPanel(Some(cual)))
            .style(move |_, estado| button::Style {
                background: (activo || estado != button::Status::Active)
                    .then(|| tema::alfa(tinta, 0.18).into()),
                border: Border {
                    radius: (alto_boton / 2.0).into(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .into()
    }

    // 0.1.1
    fn fila_de_estado(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let lado = ICONO_ESTADO * u;
        let base = bloqueo::tinta_foto(self.tintas.estado);
        let tinta = tema::alfa(base, alfa);
        let etiqueta = |texto: &str| {
            text(texto.to_string())
                .size((13.0 * u).round())
                .font(peso(Weight::Semibold))
                .color(tinta)
        };
        let dibujo = |icono: &Icono, color| pictograma(icono, lado, lado, Some(color));

        let mut fila = row![].spacing(6.0 * u).align_y(Center);
        if let Some(distribucion) = &self.teclado {
            fila = fila.push(
                self.boton_estado(
                    row![etiqueta(distribucion), dibujo(&self.tecla, tinta)]
                        .spacing(6.0 * u)
                        .align_y(Center)
                        .into(),
                    Panel::Idioma,
                    false,
                ),
            );
        }
        if let Some((icono, cifra, _)) = &self.bateria {
            // El color va dentro del dibujo: sin teñir, el alfa hay que dárselo.
            let pila: Elemento<'_> = match icono {
                Icono::Svg(pila) => svg(pila.clone())
                    .width(28.0 * u)
                    .height(28.0 * u)
                    .opacity(alfa)
                    .into(),
                Icono::Raster(_) => pictograma(icono, 28.0 * u, 28.0 * u, None),
            };
            fila = fila.push(
                self.boton_estado(
                    row![pila, etiqueta(cifra)]
                        .spacing(5.0 * u)
                        .align_y(Center)
                        .into(),
                    Panel::Bateria,
                    false,
                ),
            );
        }
        let icono_red: Elemento<'_> = match self.red {
            Some(Network {
                kind: Link::Cable,
                up: true,
            }) => propio("panel/cable", lado, tinta),
            Some(Network { up: true, .. }) => dibujo(&self.wifi, tinta),
            _ => dibujo(&self.wifi, tema::alfa(base, 0.45 * alfa)),
        };
        fila = fila.push(self.boton_estado(icono_red, Panel::Red, true));
        fila = fila.push(self.boton_estado(dibujo(&self.encendido, tinta), Panel::Energia, true));
        container(fila)
            .width(Fill)
            .align_x(Right)
            .padding((MARGEN - (BOTON_ESTADO - ICONO_ESTADO) / 2.0) * u)
            .into()
    }

    // 0.1.1
    fn panel_emergente(&self, panel: Panel, avance: f32) -> Elemento<'_> {
        let u = self.escala;
        let alfa = avance.clamp(0.0, 1.0);
        let escritorio = !matches!(panel, Panel::Energia);
        let (contenido, ancho) = match panel {
            Panel::Energia => (self.menu_de_energia(alfa), bloqueo::ANCHO_MENU),
            Panel::Idioma => (self.menu_de_idioma(alfa), ANCHO_PANEL),
            Panel::Bateria => (self.menu_de_bateria(alfa), ANCHO_PANEL),
            Panel::Red => (self.menu_de_red(alfa), ANCHO_PANEL),
        };
        let radio = if escritorio {
            tema::R_POPOVER
        } else {
            tema::R_TARJETA
        } * u;
        let derecha = (MARGEN - (BOTON_ESTADO - ICONO_ESTADO) / 2.0) * u;
        let arriba = (MARGEN + BOTON_ESTADO + 6.0) * u;
        let tarjeta = self.superficie(
            container(contenido)
                .width(ancho * u)
                .padding(if escritorio { MARGEN_PANEL * u } else { 0.0 })
                .clip(true)
                .into(),
            radio,
            self.material_menu(),
            alfa,
            // Con el menú en su sitio: baja 18 al abrirse, y rehacer el cristal
            // en cada fotograma por eso no se nota y cuesta.
            move |t| (self.pantalla.width - derecha - t.width, arriba),
        );
        // El clic dentro de la tarjeta no debe cerrar el emergente.
        let protegida = mouse_area(tarjeta).on_press(Mensaje::Fotograma);
        container(protegida)
            .width(Fill)
            .align_x(Right)
            .padding(Padding {
                top: (arriba - (1.0 - avance) * 18.0 * u).round().max(0.0),
                right: derecha,
                ..Padding::ZERO
            })
            .into()
    }

    // 0.1.1
    fn menu_de_idioma(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let sub = tema::alfa(tema::texto2(), alfa);
        let texto_principal = tema::alfa(tema::texto(), alfa);
        let (disco_activo, glifo_activo) = encendido_colores();

        let cabecera = container(
            row![
                titulo_panel(self.idioma.t("Idioma y teclado", "Language & keyboard"), u, alfa),
                Space::new().width(Fill),
                container(
                    text("Alt + Shift")
                        .size(11.0 * u)
                        .font(peso(Weight::Semibold))
                        .color(sub),
                )
                .height(20.0 * u)
                .center_y(20.0 * u)
                .padding([0.0, 8.0 * u])
                .style(move |_| container::Style {
                    background: Some(tema::alfa(tema::superficie_en_tarjeta(), alfa).into()),
                    border: Border {
                        radius: (tema::R_CHIP * u).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            ]
            .align_y(Center),
        )
        .width(INTERIOR_PANEL * u)
        .height(32.0 * u)
        .center_y(32.0 * u)
        .padding([0.0, 4.0 * u]);

        let selector_idioma = capsula_segmentada(
            Idioma::TODOS
                .iter()
                .map(|idioma| (idioma.etiqueta(), Mensaje::ElegirIdioma(*idioma)))
                .collect(),
            self.idioma_pulgar.valor(),
            46.0,
            u,
            alfa,
        );

        let rotulo_teclado = container(
            text(self.idioma.t("Distribución de teclado", "Keyboard layout"))
                .size(12.0 * u)
                .font(peso(Weight::Medium))
                .color(sub),
        )
        .padding([0.0, 4.0 * u])
        .height(16.0 * u)
        .center_y(16.0 * u);

        let mut filas = column![].spacing(6.0 * u);
        for (codigo, nombre_es, nombre_en) in DISTRIBUCIONES {
            let activo = self.teclado_codigo == *codigo;
            let nombre = self.idioma.t(nombre_es, nombre_en);
            let disco = if activo { disco_activo } else { tema::elevado() };
            let badge: Elemento<'_> = if activo {
                pictograma(
                    &self.comprobado,
                    14.0 * u,
                    14.0 * u,
                    Some(tema::alfa(glifo_activo, alfa)),
                )
            } else {
                text(codigo.to_uppercase())
                    .size(10.0 * u)
                    .font(peso(Weight::Bold))
                    .color(sub)
                    .into()
            };
            let icono = container(badge)
                .width(32.0 * u)
                .height(32.0 * u)
                .center_x(32.0 * u)
                .center_y(32.0 * u)
                .style(move |_| container::Style {
                    background: Some(tema::alfa(disco, alfa).into()),
                    border: Border {
                        radius: (16.0 * u).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            let fila = row![
                icono,
                Space::new().width(10.0 * u),
                text(nombre)
                    .size(14.0 * u)
                    .font(peso(if activo { Weight::Semibold } else { Weight::Medium }))
                    .color(texto_principal),
                Space::new().width(Fill),
                text(codigo.to_uppercase())
                    .size(12.0 * u)
                    .font(peso(Weight::Semibold))
                    .color(if activo {
                        tema::alfa(tema::acento_en(tema::superficie_en_tarjeta()), alfa)
                    } else {
                        sub
                    }),
            ]
            .align_y(Center);
            filas = filas.push(
                button(container(fila).center_y(42.0 * u))
                    .width(BALDOSA_PANEL * u)
                    .height(42.0 * u)
                    .padding(Padding {
                        left: 6.0 * u,
                        right: 12.0 * u,
                        ..Padding::ZERO
                    })
                    .on_press(Mensaje::ElegirTeclado((*codigo).to_string()))
                    .style(move |_, estado| {
                        let hover = estado != button::Status::Active;
                        let fondo = if hover {
                            tema::elevado()
                        } else {
                            tema::superficie_en_tarjeta()
                        };
                        button::Style {
                            background: Some(tema::alfa(fondo, alfa).into()),
                            border: Border {
                                radius: (tema::R_CONTROL * u).into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }
                    }),
            );
        }

        column![
            cabecera,
            alto(12.0 * u),
            selector_idioma,
            alto(18.0 * u),
            rotulo_teclado,
            alto(8.0 * u),
            grupo_panel(filas.into(), u, alfa),
        ]
        .into()
    }

    // 0.1.1
    // modificado en la 0.2.1 -- diseño idéntico al popover de batería del escritorio (`emergente::energia.rs`)
    fn menu_de_bateria(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let detalle = &self.bateria_detalle;
        let texto_principal = tema::alfa(tema::texto(), alfa);
        let sub = tema::alfa(tema::texto2(), alfa);
        let es_es = matches!(self.idioma, Idioma::Es);

        let color_perfil = match detalle.perfil.as_str() {
            "power-saver" => tema::perfil_ahorro(),
            "balanced" => tema::perfil_equilibrado(),
            "performance" => tema::perfil_rendimiento(),
            _ => tema::texto2(),
        };

        let baja = detalle
            .dato
            .as_ref()
            .is_some_and(|b| !b.charging && !b.plugged && b.percent <= 15);
        let pastilla = match &detalle.dato {
            None => Some((
                self.idioma.t("Corriente", "AC power"),
                "rayo",
                tema::verde(),
            )),
            Some(b) if b.charging => {
                Some((self.idioma.t("Cargando", "Charging"), "rayo", tema::verde()))
            }
            Some(b) if b.plugged => Some((
                self.idioma.t("Enchufado", "Plugged in"),
                "rayo",
                tema::verde(),
            )),
            Some(_) if baja => Some((
                self.idioma.t("Batería baja", "Low battery"),
                "aviso",
                tema::rojo(),
            )),
            Some(_) => None,
        };

        let mut titulo_fila = row![
            text(self.idioma.t("Batería", "Battery"))
                .size(15.0 * u)
                .font(peso(Weight::Semibold))
                .color(texto_principal),
        ]
        .spacing(8.0 * u)
        .height(22.0 * u)
        .align_y(Center);
        if let Some((rotulo, nombre_icono, color_icono)) = pastilla {
            titulo_fila = titulo_fila.push(
                container(
                    row![
                        propio(nombre_icono, 12.0 * u, tema::alfa(color_icono, alfa)),
                        text(rotulo)
                            .size(11.0 * u)
                            .font(peso(Weight::Semibold))
                            .color(texto_principal),
                    ]
                    .spacing(4.0 * u)
                    .align_y(Center),
                )
                .height(18.0 * u)
                .center_y(18.0 * u)
                .padding([0.0, 8.0 * u])
                .style(move |_| container::Style {
                    background: Some(tema::alfa(tema::superficie_en_tarjeta(), alfa).into()),
                    border: Border {
                        radius: (tema::R_CHIP * u).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }

        let estado_txt: String = match &detalle.dato {
            None => self
                .idioma
                .t(
                    "Este equipo funciona solo con corriente",
                    "This computer runs on AC power only",
                )
                .into(),
            Some(b) if b.charging => match (b.minutes, detalle.tope) {
                (Some(m), Some(tope)) if m > 0 => {
                    let pct_tope = if es_es {
                        format!("{tope} %")
                    } else {
                        format!("{tope}%")
                    };
                    if es_es {
                        format!("Al {pct_tope} en {}", duracion_bateria(m))
                    } else {
                        format!("{pct_tope} in {}", duracion_bateria(m))
                    }
                }
                (Some(m), None) if m > 0 => {
                    if es_es {
                        format!("Llena en {}", duracion_bateria(m))
                    } else {
                        format!("Full in {}", duracion_bateria(m))
                    }
                }
                _ => self
                    .idioma
                    .t("Cargando la batería", "Charging the battery")
                    .into(),
            },
            Some(b) if b.plugged && detalle.tope.is_some_and(|tope| b.percent + 1 >= tope) => self
                .idioma
                .t(
                    "En pausa para cuidar la batería",
                    "Paused to protect the battery",
                )
                .into(),
            Some(b) if b.plugged && b.percent >= 99 => {
                self.idioma.t("Batería cargada", "Fully charged").into()
            }
            Some(b) if b.plugged => self
                .idioma
                .t("Enchufado, sin cargar", "Plugged in, not charging")
                .into(),
            Some(b) => match b.minutes {
                Some(m) if m > 0 => {
                    if es_es {
                        format!("{} restantes", duracion_bateria(m))
                    } else {
                        format!("{} left", duracion_bateria(m))
                    }
                }
                _ => self.idioma.t("Usando la batería", "On battery").into(),
            },
        };

        let nivel = match &detalle.dato {
            Some(b) => {
                let pct = b.percent.min(100);
                if es_es {
                    format!("{pct} %")
                } else {
                    format!("{pct}%")
                }
            }
            None => self.idioma.t("Sin batería", "No battery").into(),
        };
        let color_nivel = if baja {
            tema::alfa(tema::rojo(), alfa)
        } else {
            texto_principal
        };

        let cabecera_izquierda = column![
            titulo_fila,
            alto(4.0 * u),
            container(
                text(bookos_shell::recortar_texto(
                    &estado_txt,
                    INTERIOR_PANEL - 100.0,
                    12.0,
                ))
                .size(12.0 * u)
                .color(sub),
            )
            .height(16.0 * u)
            .center_y(16.0 * u),
        ];
        let mut cabecera = column![
            row![
                cabecera_izquierda,
                Space::new().width(Fill),
                container(
                    text(nivel)
                        .size(34.0 * u)
                        .font(peso(Weight::ExtraBold))
                        .color(color_nivel),
                )
                .height(42.0 * u)
                .center_y(42.0 * u),
            ]
            .height(42.0 * u),
        ];

        if let Some(bat) = &detalle.dato {
            let pct = bat.percent.min(100);
            let ancho_barra = INTERIOR_PANEL * u;
            let bar_h = 8.0 * u;
            let marca_h = bar_h + 6.0 * u;
            let lleno = (ancho_barra * (pct as f32 / 100.0)).max(bar_h);
            let color_barra = if baja {
                tema::rojo()
            } else if bat.charging || bat.plugged {
                tema::verde()
            } else {
                color_perfil
            };
            let pista = container(
                container(Space::new())
                    .width(lleno)
                    .height(bar_h)
                    .style(move |_| container::Style {
                        background: Some(tema::alfa(color_barra, alfa).into()),
                        border: Border {
                            radius: (tema::R_PILL * u).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
            )
            .width(ancho_barra)
            .height(bar_h)
            .style(move |_| container::Style {
                background: Some(tema::alfa(tema::control_apagado(), alfa).into()),
                border: Border {
                    radius: (tema::R_PILL * u).into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            let mut capas = Stack::new().push(
                container(pista)
                    .height(marca_h)
                    .padding([(marca_h - bar_h) * 0.5, 0.0]),
            );
            if bat.plugged
                && let Some(tope) = detalle.tope
            {
                let x = (ancho_barra * (tope.min(100) as f32 / 100.0) - u).max(0.0);
                capas = capas.push(row![
                    Space::new().width(x),
                    container(Space::new())
                        .width(2.0 * u)
                        .height(marca_h)
                        .style(move |_| container::Style {
                            background: Some(texto_principal.into()),
                            border: Border {
                                radius: u.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                ]);
            }
            cabecera = cabecera
                .push(alto(12.0 * u))
                .push(container(capas).height(marca_h));
        }

        let perfiles: Vec<(&str, &str, &str)> = [
            (
                "power-saver",
                self.idioma.t("Ahorro", "Saver"),
                self.idioma.t(
                    "Más autonomía, menos potencia",
                    "Longer battery life, less power",
                ),
            ),
            (
                "balanced",
                self.idioma.t("Equilibrado", "Balanced"),
                self.idioma
                    .t("Potencia según lo que hagas", "Power adapts to what you do"),
            ),
            (
                "performance",
                self.idioma.t("Rendimiento", "Performance"),
                self.idioma
                    .t("Máxima potencia, más consumo", "Maximum power, higher usage"),
            ),
        ]
        .into_iter()
        .filter(|(clave, _, _)| {
            detalle.perfiles_disponibles.is_empty()
                || detalle.perfiles_disponibles.iter().any(|p| p == clave)
        })
        .collect();

        let mut col = column![cabecera];
        if !perfiles.is_empty() {
            let detalle_activo = perfiles
                .iter()
                .find(|(clave, _, _)| *clave == detalle.perfil)
                .map_or("", |(_, _, d)| *d);
            let selector = capsula_segmentada(
                perfiles
                    .iter()
                    .map(|(clave, corto, _)| (*corto, Mensaje::PerfilEnergia((*clave).into())))
                    .collect(),
                self.pulgar.valor(),
                54.0,
                u,
                alfa,
            );
            col = col
                .push(alto(18.0 * u))
                .push(
                    container(
                        text(self.idioma.t("Modo de energía", "Power mode"))
                            .size(12.0 * u)
                            .font(peso(Weight::Medium))
                            .color(sub),
                    )
                    .padding([0.0, 4.0 * u])
                    .height(16.0 * u)
                    .center_y(16.0 * u),
                )
                .push(alto(8.0 * u))
                .push(selector)
                .push(alto(10.0 * u))
                .push(
                    container(text(detalle_activo).size(12.0 * u).color(sub))
                        .padding([0.0, 4.0 * u])
                        .height(17.0 * u)
                        .center_y(17.0 * u),
                );
        }
        col.into()
    }

    // 0.1.1
    // modificado en la 0.2.1 -- tarjetas y filas del sistema de diseño (`emergente::{red,lista}.rs`)
    fn menu_de_red(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let wifi = &self.wifi_estado;
        let acento = tema::acento();
        let sobre = tema::sobre_acento();
        let texto_principal = tema::alfa(tema::texto(), alfa);
        let sub = tema::alfa(tema::texto2(), alfa);
        let (disco_activo, glifo_activo) = encendido_colores();

        let mut fila_cabecera = row![titulo_panel("Wi-Fi", u, alfa), Space::new().width(Fill)]
            .spacing(8.0 * u)
            .align_y(Center);
        if wifi.encendida {
            let recargar = button(
                container(propio("reiniciar", 15.0 * u, sub))
                    .center_x(26.0 * u)
                    .center_y(26.0 * u),
            )
            .padding(0)
            .on_press(Mensaje::WifiRefrescar)
            .style(move |_, estado| button::Style {
                background: (estado != button::Status::Active)
                    .then(|| tema::alfa(tema::superficie_en_tarjeta(), alfa).into()),
                border: Border {
                    radius: (13.0 * u).into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            fila_cabecera = fila_cabecera.push(recargar);
        }
        fila_cabecera = fila_cabecera.push(interruptor_panel(
            self.wifi_switch.valor(),
            u,
            alfa,
            Mensaje::WifiAlternar(!wifi.encendida),
        ));

        let cabecera = container(fila_cabecera)
            .width(INTERIOR_PANEL * u)
            .height(32.0 * u)
            .center_y(32.0 * u)
            .padding([0.0, 4.0 * u]);

        let vacia = |mensaje: String| -> Elemento<'_> {
            container(text(mensaje).size(13.0 * u).color(sub))
                .width(BALDOSA_PANEL * u)
                .height(48.0 * u)
                .center_x(BALDOSA_PANEL * u)
                .center_y(48.0 * u)
                .into()
        };

        let mut cuerpo = column![].spacing(6.0 * u);
        if wifi.cable {
            cuerpo = cuerpo.push(
                container(
                    row![
                        propio("cable", 16.0 * u, tema::alfa(tema::verde(), alfa)),
                        text(
                            self.idioma
                                .t("Conectado por cable Ethernet", "Ethernet cable connected"),
                        )
                        .size(12.0 * u)
                        .font(peso(Weight::Medium))
                        .color(texto_principal),
                    ]
                    .spacing(8.0 * u)
                    .align_y(Center),
                )
                .width(BALDOSA_PANEL * u)
                .padding([6.0 * u, 10.0 * u])
                .style(move |_| container::Style {
                    background: Some(tema::alfa(tema::elevado(), alfa).into()),
                    border: Border {
                        radius: (tema::R_CONTROL * u).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }),
            );
        }
        if let Some(err) = self.wifi_error.as_deref().or(wifi.error.as_deref()) {
            let err = if err == crate::sistema::SIN_NETWORKMANAGER {
                self.idioma.t(err, "NetworkManager is unavailable")
            } else {
                err
            };
            cuerpo = cuerpo.push(
                container(
                    text(err)
                        .size(12.0 * u)
                        .color(tema::alfa(tema::rojo(), alfa)),
                )
                .width(BALDOSA_PANEL * u)
                .padding([4.0 * u, 8.0 * u]),
            );
        }

        let clave_card = |ssid: &str| -> Elemento<'_> {
            let listo = self.wifi_clave.chars().count() >= 8;
            let estilo_input = move |_: &iced::Theme, _| text_input::Style {
                background: tema::alfa(tema::elevado(), alfa).into(),
                border: Border {
                    radius: (tema::R_CONTROL * u).into(),
                    width: 1.5 * u,
                    color: tema::alfa(acento, alfa),
                },
                icon: texto_principal,
                placeholder: sub,
                value: texto_principal,
                selection: tema::alfa(acento, 0.35 * alfa),
            };
            column![
                text_input(
                    self.idioma
                        .t("Contraseña (mín. 8 caracteres)", "Password (min. 8 chars)"),
                    &self.wifi_clave,
                )
                .id("wifi_clave")
                .secure(true)
                .size(14.0 * u)
                .padding([10.0 * u, 12.0 * u])
                .on_input(Mensaje::WifiClave)
                .on_submit(Mensaje::WifiConectar)
                .style(estilo_input),
                row![
                    button(
                        container(
                            text(self.idioma.t("Cancelar", "Cancel"))
                                .size(13.0 * u)
                                .font(peso(Weight::Semibold))
                                .color(texto_principal),
                        )
                        .center_x(Fill)
                        .center_y(32.0 * u),
                    )
                    .width(Fill)
                    .padding(0)
                    .on_press(Mensaje::WifiCancelarClave)
                    .style(move |_, estado| button::Style {
                        background: Some(
                            tema::alfa(
                                tema::mezclar(
                                    tema::elevado(),
                                    tema::tinta(),
                                    if estado != button::Status::Active { 0.06 } else { 0.0 },
                                ),
                                alfa,
                            )
                            .into(),
                        ),
                        border: Border {
                            radius: (tema::R_BOTON_PEQUENO * u).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                    button(
                        container(
                            text(self.idioma.t("Conectar", "Connect"))
                                .size(13.0 * u)
                                .font(peso(Weight::Semibold))
                                .color(if listo {
                                    tema::alfa(sobre, alfa)
                                } else {
                                    sub
                                }),
                        )
                        .center_x(Fill)
                        .center_y(32.0 * u),
                    )
                    .width(Fill)
                    .padding(0)
                    .on_press_maybe(listo.then_some(Mensaje::WifiConectar))
                    .style(move |_, _| button::Style {
                        background: Some(if listo {
                            tema::alfa(acento, alfa).into()
                        } else {
                            tema::alfa(tema::elevado(), alfa).into()
                        }),
                        border: Border {
                            radius: (tema::R_BOTON_PEQUENO * u).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }),
                ]
                .spacing(6.0 * u),
                text(format!(
                    "{} «{ssid}»",
                    self.idioma.t("Red seleccionada:", "Selected network:")
                ))
                .size(11.0 * u)
                .color(sub),
            ]
            .spacing(6.0 * u)
            .width(BALDOSA_PANEL * u)
            .padding(Padding {
                top: 2.0 * u,
                bottom: 4.0 * u,
                ..Padding::ZERO
            })
            .into()
        };

        let seccion_wifi = |titulo: &str| -> Elemento<'_> {
            container(
                text(titulo.to_string())
                    .size(12.0 * u)
                    .font(peso(Weight::Semibold))
                    .color(sub),
            )
            .width(BALDOSA_PANEL * u)
            .height(26.0 * u)
            .padding(Padding {
                left: 6.0 * u,
                ..Padding::ZERO
            })
            .center_y(26.0 * u)
            .into()
        };

        if self.wifi_cargando {
            cuerpo = cuerpo.push(vacia(
                self.idioma
                    .t("Buscando redes…", "Scanning networks…")
                    .into(),
            ));
        } else if !wifi.encendida {
            cuerpo = cuerpo.push(vacia(
                self.idioma.t("Wi-Fi apagado", "Wi-Fi off").into(),
            ));
        } else if wifi.redes.is_empty() {
            cuerpo = cuerpo.push(vacia(
                self.idioma
                    .t("No hay redes a la vista", "No networks in range")
                    .into(),
            ));
        } else {
            let ancho_nombre = BALDOSA_PANEL - 12.0 - 36.0 - 12.0 - 44.0;
            let mut en_conocidas = false;
            let mut en_otras = false;
            let mut clave_mostrada = false;

            for (i, red) in wifi.redes.iter().enumerate() {
                if !red.activa {
                    if red.guardada && !en_conocidas {
                        en_conocidas = true;
                        cuerpo = cuerpo.push(seccion_wifi(
                            self.idioma.t("Redes conocidas", "Known networks"),
                        ));
                    } else if !red.guardada && !en_otras {
                        en_otras = true;
                        cuerpo = cuerpo.push(seccion_wifi(
                            self.idioma.t("Otras redes", "Other networks"),
                        ));
                    }
                }

                let (disco, glifo, estado_color) = if red.activa {
                    (
                        disco_activo,
                        glifo_activo,
                        tema::alfa(tema::acento_en(tema::superficie_en_tarjeta()), alfa),
                    )
                } else {
                    (tema::elevado(), tema::texto(), sub)
                };
                let nombre_icono = ["wifi-1", "wifi-2", "wifi"][nivel_senal(red.senal)];
                let dibujo = container(solido(nombre_icono, 18.0 * u, tema::alfa(glifo, alfa)))
                    .width(36.0 * u)
                    .height(36.0 * u)
                    .center_x(36.0 * u)
                    .center_y(36.0 * u)
                    .style(move |_| container::Style {
                        background: Some(tema::alfa(disco, alfa).into()),
                        border: Border {
                            radius: (18.0 * u).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    });

                let mut textos = column![
                    text(bookos_shell::recortar_texto(&red.ssid, ancho_nombre, 14.0))
                        .size(14.0 * u)
                        .font(peso(if red.activa {
                            Weight::Semibold
                        } else {
                            Weight::Medium
                        }))
                        .color(texto_principal),
                ];
                if red.activa {
                    let calidad = match nivel_senal(red.senal) {
                        2 => self.idioma.t("Excelente", "Excellent"),
                        1 => self.idioma.t("Buena", "Good"),
                        _ => self.idioma.t("Débil", "Weak"),
                    };
                    textos = textos.push(
                        text(format!(
                            "{} · {calidad}",
                            self.idioma.t("Conectado", "Connected"),
                        ))
                        .size(11.0 * u)
                        .color(estado_color),
                    );
                }

                let mut fila = row![dibujo, Space::new().width(12.0 * u), textos].align_y(Center);
                if red.segura && !red.activa {
                    fila = fila
                        .push(Space::new().width(Fill))
                        .push(solido("bloquear", 13.0 * u, sub));
                }

                cuerpo = cuerpo.push(
                    button(container(fila).center_y(48.0 * u))
                        .width(BALDOSA_PANEL * u)
                        .height(48.0 * u)
                        .padding(Padding {
                            left: 6.0 * u,
                            right: 12.0 * u,
                            ..Padding::ZERO
                        })
                        .on_press(Mensaje::WifiElegir(i))
                        .style(move |_, estado| {
                            let fondo = if estado != button::Status::Active {
                                tema::elevado()
                            } else {
                                tema::superficie_en_tarjeta()
                            };
                            button::Style {
                                background: Some(tema::alfa(fondo, alfa).into()),
                                border: Border {
                                    radius: (tema::R_CONTROL * u).into(),
                                    ..Default::default()
                                },
                                ..Default::default()
                            }
                        }),
                );

                if self.wifi_conectar_a.as_deref() == Some(red.ssid.as_str()) {
                    clave_mostrada = true;
                    cuerpo = cuerpo.push(clave_card(&red.ssid));
                }
            }

            if !clave_mostrada && let Some(ssid) = &self.wifi_conectar_a {
                cuerpo = cuerpo.push(clave_card(ssid));
            }

            if wifi.ssid_actual.is_some() {
                let color_desconectar = tema::alfa(tema::rojo_en(tema::elevado()), alfa);
                let pie = button(
                    container(
                        text(self.idioma.t("Desconectar", "Disconnect"))
                            .size(14.0 * u)
                            .font(peso(Weight::Semibold))
                            .color(color_desconectar),
                    )
                    .width(BALDOSA_PANEL * u)
                    .height(36.0 * u)
                    .center_x(BALDOSA_PANEL * u)
                    .center_y(36.0 * u),
                )
                .width(BALDOSA_PANEL * u)
                .height(36.0 * u)
                .padding(0)
                .on_press(Mensaje::WifiDesconectar)
                .style(move |_, estado| {
                    let s = if estado != button::Status::Active {
                        1.0
                    } else {
                        0.0
                    };
                    button::Style {
                        background: Some(
                            tema::alfa(tema::mezclar(tema::elevado(), tema::tinta(), 0.05 * s), alfa)
                                .into(),
                        ),
                        border: Border {
                            radius: (tema::R_CONTROL * u).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });
                cuerpo = cuerpo
                    .push(alto(4.5 * u))
                    .push(pie);
            }
        }

        column![cabecera, alto(12.0 * u), grupo_panel(cuerpo.into(), u, alfa)].into()
    }

    // 0.1.1
    // modificado en la 0.2.0 -- glifos y peso Medium emparejados con el bloqueo (`bloqueo.rs`)
    fn menu_de_energia(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let tinta = tinta_campo(alfa);
        let entradas: Vec<_> = bloqueo::entradas()
            .iter()
            // Sin sesión abierta, cerrarla o cambiar de usuario no significan
            // nada: la lista de cuentas ya está en pantalla.
            .filter(|(_, _, peticion)| {
                !matches!(peticion, Peticion::CerrarSesion | Peticion::CambiarUsuario)
            })
            .collect();
        let mut filas = column![];
        for (i, (etiqueta, icono, peticion)) in entradas.iter().enumerate() {
            let etiqueta_traducida = match peticion {
                Peticion::Apagar => self.idioma.t("Apagar", "Shut down"),
                Peticion::Reiniciar => self.idioma.t("Reiniciar", "Restart"),
                Peticion::Suspender => self.idioma.t("Suspender", "Sleep"),
                Peticion::Hibernar => self.idioma.t("Hibernar", "Hibernate"),
                Peticion::CerrarSesion | Peticion::CambiarUsuario => *etiqueta,
            };
            let fila = row![
                propio(icono, 20.0 * u, tinta),
                text(etiqueta_traducida)
                    .size(15.0 * u)
                    .font(peso(Weight::Medium))
                    .color(tinta),
            ]
            .spacing(12.0 * u)
            .align_y(Center);
            filas = filas.push(
                button(container(fila).center_y(Fill))
                    .padding([0.0, 18.0 * u])
                    .width(Fill)
                    .height((bloqueo::ALTO_ENTRADA - 1.0) * u)
                    .on_press(Mensaje::Energia(*peticion))
                    .style(move |_, estado| button::Style {
                        background: (estado != button::Status::Active)
                            .then(|| tinta_campo(0.10 * alfa).into()),
                        ..Default::default()
                    }),
            );
            if i + 1 < entradas.len() {
                filas = filas.push(separador_panel(bloqueo::ANCHO_MENU - 36.0, u, alfa));
            }
        }
        filas.into()
    }

    /// Diálogo de confirmación de energía (Apagar / Reiniciar), siguiendo `confirmacion.rs`.
    fn confirmacion_energia(&self, peticion: Peticion, aceptar: bool) -> Elemento<'_> {
        let u = self.escala;
        let energia = peticion
            .energia()
            .expect("solo se confirma lo que tiene acción de energía");
        let destructiva = energia.es_destructiva();
        let (titulo, cuerpo, etiqueta_accion) = match peticion {
            Peticion::Apagar => (
                self.idioma.t("¿Apagar el equipo?", "Shut down the computer?"),
                self.idioma.t(
                    "El equipo se apagará por completo.",
                    "The computer will shut down completely.",
                ),
                self.idioma.t("Apagar", "Shut down"),
            ),
            Peticion::Reiniciar => (
                self.idioma.t("¿Reiniciar el equipo?", "Restart the computer?"),
                self.idioma.t(
                    "El equipo volverá a iniciarse.",
                    "The computer will restart.",
                ),
                self.idioma.t("Reiniciar", "Restart"),
            ),
            _ => (energia.titulo(), energia.mensaje(), energia.etiqueta()),
        };
        let (fondo_insignia, tinta_insignia) = if destructiva {
            let fondo = tema::rojo_suave();
            (fondo, tema::rojo_en(fondo))
        } else {
            (tema::superficie_en_tarjeta(), tema::texto())
        };
        let insignia = container(propio(energia.icono(), 20.0 * u, tinta_insignia))
            .width(40.0 * u)
            .height(40.0 * u)
            .center_x(40.0 * u)
            .center_y(40.0 * u)
            .style(move |_| container::Style {
                background: Some(fondo_insignia.into()),
                border: Border {
                    radius: (20.0 * u).into(),
                    ..Default::default()
                },
                ..Default::default()
            });

        let acento_primario = if destructiva {
            tema::rojo()
        } else {
            self.acento()
        };
        let tinta_primario = if destructiva {
            tema::tinta_sobre(tema::rojo())
        } else {
            self.sobre_acento()
        };
        let cancelar = button(
            container(
                text(self.idioma.t("Cancelar", "Cancel"))
                    .size(14.0 * u)
                    .font(peso(Weight::Semibold))
                    .color(tema::texto()),
            )
            .center_x(Fill)
            .center_y(48.0 * u),
        )
        .width(Fill)
        .padding(0)
        .on_press(Mensaje::ConfirmarEnergia(false))
        .style(move |_, estado| button::Style {
            background: Some(
                if estado != button::Status::Active {
                    tema::mezclar(tema::superficie_en_tarjeta(), tema::tinta(), 0.08)
                } else {
                    tema::superficie_en_tarjeta()
                }
                .into(),
            ),
            border: Border {
                radius: (24.0 * u).into(),
                width: if !aceptar { (2.0 * u).round() } else { 0.0 },
                color: tema::acento(),
            },
            ..Default::default()
        });

        let confirmar = button(
            container(
                text(etiqueta_accion)
                    .size(14.0 * u)
                    .font(peso(Weight::Semibold))
                    .color(tinta_primario),
            )
            .center_x(Fill)
            .center_y(48.0 * u),
        )
        .width(Fill)
        .padding(0)
        .on_press(Mensaje::ConfirmarEnergia(true))
        .style(move |_, estado| button::Style {
            background: Some(
                if estado != button::Status::Active {
                    tema::mezclar(acento_primario, Color::WHITE, 0.10)
                } else {
                    acento_primario
                }
                .into(),
            ),
            border: Border {
                radius: (24.0 * u).into(),
                width: if aceptar { (2.0 * u).round() } else { 0.0 },
                color: tema::tinta(),
            },
            ..Default::default()
        });

        let tarjeta = container(
            column![
                insignia,
                alto(8.0 * u),
                text(titulo)
                    .size(17.0 * u)
                    .font(peso(Weight::Bold))
                    .color(tema::texto())
                    .align_x(Center),
                alto(6.0 * u),
                text(cuerpo)
                    .size(13.0 * u)
                    .color(tema::texto2())
                    .align_x(Center),
                alto(16.0 * u),
                row![cancelar, confirmar].spacing(10.0 * u),
            ]
            .align_x(Center),
        )
        .width(Confirmacion::ANCHO * u)
        .padding(Padding {
            top: 18.0 * u,
            right: 24.0 * u,
            bottom: 20.0 * u,
            left: 24.0 * u,
        })
        .style(move |_| container::Style {
            background: Some(tema::card().into()),
            border: Border {
                radius: (34.0 * u).into(),
                ..Default::default()
            },
            ..Default::default()
        });

        // Velo al 45 % igual que `bloqueo.rs`.
        mouse_area(
            container(mouse_area(tarjeta).on_press(Mensaje::Fotograma))
                .center_x(Fill)
                .center_y(Fill)
                .style(|_| container::Style {
                    background: Some(
                        Color {
                            a: 0.45,
                            ..Color::BLACK
                        }
                        .into(),
                    ),
                    ..Default::default()
                }),
        )
        .on_press(Mensaje::ConfirmarEnergia(false))
        .into()
    }

    /// Lo que va en el centro: la fila de cuentas, el nombre de la elegida, su
    /// campo y el mensaje. `vivo` es el alfa de lo que se va al entrar, y
    /// `visible` el de quien entra.
    // 0.1.1
    // modificado en la 0.2.4 -- una sola pantalla en vez de la lista y luego el acceso
    fn centro<'a>(
        &'a self,
        mut capas: Stack<'a, Mensaje, iced::Theme, iced::Renderer>,
        vivo: f32,
        visible: f32,
        carga: Option<(&'a str, f32)>,
    ) -> Stack<'a, Mensaje, iced::Theme, iced::Renderer> {
        let u = self.escala;
        let base = bloqueo::tinta_foto(self.tintas.acceso);
        let caida = if carga.is_some() {
            0.0
        } else {
            ((1.0 - vivo) * 22.0 * u).round()
        };
        let centro = self.centro_fila() + caida;
        // Al entrar, el elegido no se va con los demás.
        let quieto = if carga.is_some() { visible } else { vivo };

        if self.manual {
            let lado = (AVATAR * u).round();
            let (opaco, velo) = self.material_campo();
            let glifo = container(propio(
                "usuario-simple",
                44.0 * u,
                tinta_campo(quieto),
            ))
            .center_x(lado)
            .center_y(lado);
            let sitio = move |t: Size| ((self.pantalla.width - t.width) / 2.0, centro - lado / 2.0);
            capas = capas.push(
                container(self.superficie(glifo.into(), lado / 2.0, (opaco, velo), quieto, sitio))
                    .width(Fill)
                    .align_x(Center)
                    .padding(Padding::ZERO.top(centro - lado / 2.0)),
            );
        } else {
            let puestas = self.fila_puesta();
            let mut avatares = row![].height((AVATAR * u).round()).align_y(Center);
            let mut nombres = row![];
            let (mut x, mut x_nombre) = (0.0, 0.0);
            for puesta in &puestas {
                let persona = &self.personas[puesta.cual];
                let suyo = if puesta.cual == self.señalada {
                    quieto
                } else {
                    vivo
                };
                let izquierda = puesta.centro - puesta.lado / 2.0;
                avatares = avatares
                    .push(Space::new().width((izquierda - x).max(0.0)))
                    .push(
                        mouse_area(avatar(persona, puesta.lado, puesta.alfa * suyo))
                            .interaction(iced::mouse::Interaction::Pointer),
                    );
                x = izquierda + puesta.lado;

                let alfa = puesta.nombre * vivo;
                if alfa <= 0.01 {
                    continue;
                }
                let ancho = (PASO * u).round();
                let izquierda = puesta.centro - ancho / 2.0;
                let mut rotulo = column![
                    // Dos líneas: la tercera llega a la altura del campo.
                    text(bookos_shell::recortar_texto(&persona.nombre, PASO * 1.7, 13.0))
                        .size((13.0 * u).round())
                        .font(peso(Weight::Medium))
                        .align_x(Center)
                        .color(tema::alfa(base, alfa)),
                ]
                .width(ancho)
                .align_x(Center);
                if self.abiertas.contains(&persona.cuenta) {
                    rotulo = rotulo.push(
                        text(self.idioma.t("Sesión abierta", "Signed in"))
                            .size((12.0 * u).round())
                            .color(tema::alfa(base, alfa)),
                    );
                }
                nombres = nombres
                    .push(Space::new().width((izquierda - x_nombre).max(0.0)))
                    .push(container(rotulo).max_height(52.0 * u).clip(true));
                x_nombre = izquierda + ancho;
            }
            capas = capas
                .push(column![alto(centro - AVATAR / 2.0 * u), avatares])
                .push(column![alto(centro + 36.0 * u), nombres]);
        }

        let nombre = match (&self.estado, self.personas.get(self.señalada)) {
            (_, Some(persona)) if !self.manual => persona.nombre.as_str(),
            (Estado::Usuario, _) => self.idioma.t("Otro usuario", "Other user"),
            _ => self.usuario.as_str(),
        };
        let ancho = 400.0 * u;
        let bajo_nombre = centro + (66.0 + 27.0 + 13.0) * u;
        let alto_campo = bloqueo::ALTO_CAMPO * u;
        let mut col = column![
            alto(centro + 66.0 * u),
            // Alto fijo: un nombre más alto por sus tildes no puede mover el campo.
            container(
                text(nombre)
                    .size((20.0 * u).round())
                    .font(peso(Weight::Bold))
                    .wrapping(iced::widget::text::Wrapping::None)
                    .color(tema::alfa(base, visible * quieto)),
            )
            .height(27.0 * u)
            .center_y(27.0 * u)
            .max_width(ancho)
            .clip(true),
            alto(13.0 * u),
        ]
        .width(Fill)
        .align_x(Center);
        if let Some((texto, alfa)) = carga {
            let tinta = tema::alfa(base, alfa);
            col = col.push(
                container(
                    row![
                        self.rueda_de_carga(18.0 * u, tinta),
                        text(texto)
                            .size((14.0 * u).round())
                            .font(peso(Weight::Medium))
                            .color(tinta),
                    ]
                    .spacing(10.0 * u)
                    .align_y(Center),
                )
                .center_y(alto_campo),
            );
            if vivo <= 0.002 {
                return capas.push(col);
            }
            // El campo se va por debajo del texto que llega a su sitio.
            return capas
                .push(
                    column![alto(bajo_nombre), self.acceso(vivo, bajo_nombre)]
                        .width(Fill)
                        .align_x(Center),
                )
                .push(col);
        }
        col = col
            .push(self.acceso(vivo, bajo_nombre))
            .push(alto(12.0 * u))
            .push(self.mensaje(vivo, bajo_nombre + alto_campo + 12.0 * u));
        capas = capas.push(col);
        if !self.personas.is_empty() {
            capas = capas.push(self.otro_usuario(vivo));
        }
        capas
    }

    /// Lo que se usa para entrar: el campo o, si no hay nada que escribir, un
    /// botón.
    // añadido en la 0.2.4
    fn acceso(&self, alfa: f32, y: f32) -> Elemento<'_> {
        if !self.manual && matches!(self.estado, Estado::Usuario) {
            self.boton_principal(alfa)
        } else {
            self.campo(alfa, y)
        }
    }

    /// Con la sesión abierta se vuelve a ella; si greetd rechazó la cuenta sin
    /// preguntar nada, se reintenta.
    // añadido en la 0.2.4
    fn boton_principal(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let acento = self.acento();
        let tinta = tema::alfa(self.tinta_de_acento(), alfa);
        let rotulo = if self.sesion_abierta() {
            self.idioma.t("Volver a tu sesión", "Return to your session")
        } else {
            self.idioma.t("Intentar de nuevo", "Try again")
        };
        let alto_boton = bloqueo::ALTO_CAMPO * u;
        button(
            container(
                text(rotulo)
                    .size((14.0 * u).round())
                    .font(peso(Weight::Semibold))
                    .color(tinta),
            )
            .center_x(Fill)
            .center_y(alto_boton),
        )
        .padding(0)
        .width(ANCHO_CAMPO * u)
        .on_press(Mensaje::Continuar)
        .style(move |_, estado| button::Style {
            background: Some(
                tema::alfa(
                    if estado == button::Status::Active {
                        acento
                    } else {
                        tema::mezclar(acento, Color::WHITE, 0.10)
                    },
                    alfa,
                )
                .into(),
            ),
            border: Border {
                radius: (alto_boton / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
    }

    // añadido en la 0.2.4
    fn otro_usuario(&self, alfa: f32) -> Elemento<'_> {
        let u = self.escala;
        let base = bloqueo::tinta_foto(self.tintas.esquina);
        let tinta = tema::alfa(base, alfa);
        let (icono, rotulo, mensaje) = if self.manual {
            (
                "chevron-izquierda",
                self.idioma.t("Volver", "Back"),
                Mensaje::VolverALaFila,
            )
        } else {
            (
                "usuario-simple-mas",
                self.idioma.t("Otro usuario", "Other user"),
                Mensaje::Elegir(self.personas.len()),
            )
        };
        let boton = button(
            container(
                row![
                    propio(icono, 20.0 * u, tinta),
                    text(rotulo)
                        .size((14.0 * u).round())
                        .font(peso(Weight::Semibold))
                        .color(tinta),
                ]
                .spacing(10.0 * u)
                .align_y(Center),
            )
            .center_y(44.0 * u),
        )
        .padding([0.0, 12.0 * u])
        .on_press(mensaje)
        .style(move |_, estado| button::Style {
            background: (estado != button::Status::Active)
                .then(|| tema::alfa(base, 0.14).into()),
            border: Border {
                radius: (tema::R_CONTROL * u).into(),
                ..Default::default()
            },
            ..Default::default()
        });
        column![Space::new().height(Fill), boton]
            // 50 hasta el icono: el relleno del botón se sale hacia fuera.
            .padding(Padding::ZERO.left(38.0 * u).bottom(32.0 * u))
            .into()
    }

    /// El giro va dentro del SVG: `svg.rotation` no vale con tiny-skia, que saca
    /// el tamaño de la matriz ya girada y encoge el dibujo hasta perderlo.
    // añadido en la 0.2.4
    fn rueda_de_carga<'a>(&self, lado: f32, tinta: Color) -> Elemento<'a> {
        let paso = match (&self.carga_sesion, tema::efectos_reducidos()) {
            (Some(carga), false) => {
                (carga.desde.elapsed().as_secs_f32() / VUELTA_RUEDA * 8.0) as u32 % 8
            }
            _ => 0,
        };
        let rueda = include_str!("../../bookos-shell/assets/iconos/cargando.svg")
            .replacen("<g ", &format!("<g transform=\"rotate({} 12 12)\"><g ", paso * 45), 1)
            .replacen("</g>", "</g></g>", 1);
        svg(svg::Handle::from_memory(rueda.into_bytes()))
            .width(lado)
            .height(lado)
            .opacity(tinta.a)
            .style(move |_, _| svg::Style {
                color: Some(Color { a: 1.0, ..tinta }),
            })
            .into()
    }

    // añadido en la 0.2.4
    fn tinta_de_acento(&self) -> Color {
        let (acento, sobre) = (self.acento(), self.sobre_acento());
        if tema::contraste(sobre, acento) >= 4.5 {
            sobre
        } else if tema::contraste(Color::WHITE, acento) >= 4.5 {
            Color::WHITE
        } else {
            Color::BLACK
        }
    }

    // 0.1.1
    // modificado en la 0.2.4 -- sin borde: el error lo dicen el mensaje y la sacudida
    fn campo(&self, alfa: f32, y: f32) -> Elemento<'_> {
        let u = self.escala;
        let acento = self.acento();
        let tinta = tinta_campo(alfa);
        let comprobando = matches!(self.estado, Estado::Ocupado(Operacion::Autenticar))
            && !self.escribible();
        let estilo = move |_: &iced::Theme, estado| text_input::Style {
            background: Color::TRANSPARENT.into(),
            border: Border::default(),
            icon: tinta,
            placeholder: tinta_campo(if matches!(estado, text_input::Status::Focused { .. }) {
                0.85 * alfa
            } else {
                0.72 * alfa
            }),
            value: tinta,
            selection: tema::alfa(acento, 0.5),
        };
        let mut es_secreta = false;
        let (dentro, listo): (Elemento<'_>, bool) = match &self.estado {
            Estado::Usuario => (
                text_input(
                    self.idioma.t("Nombre de usuario", "Username"),
                    &self.usuario,
                )
                .id("usuario")
                .size(14.0 * u)
                .padding(0)
                .on_input(Mensaje::Usuario)
                .on_submit(Mensaje::Continuar)
                .style(estilo)
                .into(),
                !self.usuario.trim().is_empty(),
            ),
            _ if self.escribible() => {
                let secreta = !matches!(
                    self.estado,
                    Estado::Pregunta {
                        tipo: TipoEntrada::Visible,
                        ..
                    }
                );
                es_secreta = secreta;
                let con_puntos = secreta && !self.mostrar_respuesta;
                let ocultar = con_puntos && !self.respuesta.is_empty();
                // Los «•» de `secure` salen diminutos al tamaño del texto. Se
                // deja el campo de verdad, invisible, para el teclado y el foco,
                // y encima se ven los mismos puntos del bloqueo.
                let estilo_campo = move |tema_: &iced::Theme, estado| text_input::Style {
                    value: if ocultar { Color::TRANSPARENT } else { tinta },
                    selection: if con_puntos {
                        Color::TRANSPARENT
                    } else {
                        tema::alfa(acento, 0.5)
                    },
                    ..estilo(tema_, estado)
                };
                (
                    text_input(
                        if secreta {
                            self.idioma.t("Contraseña", "Password")
                        } else {
                            self.idioma.t("Respuesta", "Response")
                        },
                        &self.respuesta,
                    )
                    .id("respuesta")
                    .secure(secreta && !self.mostrar_respuesta)
                    .size(14.0 * u)
                    .padding(0)
                    .on_input(Mensaje::Respuesta)
                    .on_submit(Mensaje::Continuar)
                    .style(estilo_campo)
                    .into(),
                    !self.respuesta.is_empty(),
                )
            }
            _ => (Space::new().width(Fill).into(), false),
        };
        let caben = ((ANCHO_CAMPO - 120.0) / (bloqueo::PUNTO + 6.0)) as usize;
        let dentro: Elemento<'_> = if (es_secreta && !self.mostrar_respuesta)
            || (comprobando && self.ultimo_escritos > 0)
        {
            let lado = bloqueo::PUNTO * u;
            let ola = (!tema::efectos_reducidos() && comprobando)
                .then(|| {
                    self.comprobando_desde
                        .map(|d| tema::fraccion(d.elapsed(), bloqueo::D_OLA))
                })
                .flatten()
                .filter(|t| *t < 1.0);
            let cuantos = if comprobando {
                self.ultimo_escritos
            } else {
                self.respuesta.chars().count()
            }
            .min(caben);
            let mut puntos = row![].spacing(6.0 * u).align_y(Center);
            for i in 0..cuantos {
                let alza = ola.map_or(0.0, |t| {
                    ((t * 2.0 - i as f32 * 0.08) * std::f32::consts::TAU)
                        .sin()
                        .max(0.0)
                        * 5.0
                        * u
                });
                let punto = container(Space::new().width(lado).height(lado)).style(move |_| {
                    container::Style {
                        background: Some(tinta.into()),
                        border: Border {
                            radius: (lado / 2.0).into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }
                });
                puntos = puntos.push(
                    container(punto)
                        .width(lado)
                        .height(lado + 10.0 * u)
                        .center_x(lado)
                        .padding(Padding {
                            bottom: alza * 2.0,
                            ..Padding::ZERO
                        })
                        .center_y(lado + 10.0 * u),
                );
            }
            // Quieto, como en el bloqueo. Con el campo vacío va solo la pista.
            if !comprobando && !self.respuesta.is_empty() {
                puntos = puntos.push(
                    container(
                        Space::new()
                            .width(2.0 * u)
                            .height(bloqueo::ALTO_CAMPO * 0.42 * u),
                    )
                    .style(move |_| container::Style {
                        background: Some(tinta_campo(0.8 * alfa).into()),
                        ..Default::default()
                    }),
                );
            }
            if comprobando {
                puntos.into()
            } else {
                // Con el campo arriba para que el clic siga cayendo en él.
                Stack::new()
                    .width(Fill)
                    .push(
                        container(puntos)
                            .height(bloqueo::ALTO_CAMPO * u)
                            .center_y(bloqueo::ALTO_CAMPO * u),
                    )
                    .push(
                        container(dentro)
                            .height(bloqueo::ALTO_CAMPO * u)
                            .center_y(bloqueo::ALTO_CAMPO * u),
                    )
                    .into()
            }
        } else {
            dentro
        };
        let (lado_boton, alto_campo) = (BOTON_CAMPO * u, bloqueo::ALTO_CAMPO * u);
        let tinta_flecha = self.tinta_de_acento();
        let boton = button(
            container(pictograma(
                &self.flecha,
                16.0 * u,
                16.0 * u,
                Some(tema::alfa(tinta_flecha, alfa)),
            ))
            .center_x(lado_boton)
            .center_y(lado_boton),
        )
        .padding(0)
        .on_press(Mensaje::Continuar)
        .style(move |_, _| button::Style {
            background: Some(tema::alfa(acento, alfa).into()),
            border: Border {
                radius: (lado_boton / 2.0).into(),
                ..Default::default()
            },
            ..Default::default()
        });
        let mut fila_campo = row![dentro].spacing(10.0 * u).align_y(Center);
        if es_secreta && !self.respuesta.is_empty() {
            let icono_ojo = if self.mostrar_respuesta {
                &self.ojo_tachado
            } else {
                &self.ojo
            };
            fila_campo = fila_campo.push(
                button(
                    container(pictograma(
                        icono_ojo,
                        16.0 * u,
                        16.0 * u,
                        Some(tinta_campo(0.65 * alfa)),
                    ))
                    .center_x(26.0 * u)
                    .center_y(26.0 * u),
                )
                .padding(0)
                .on_press(Mensaje::AlternarMostrarClave)
                .style(|_, _| sin_fondo()),
            );
        }
        let derecha: Elemento<'_> = if listo {
            boton.into()
        } else if matches!(&self.estado, Estado::Pregunta { texto, .. } if texto == crate::PREGUNTA_HUELLA)
        {
            container(pictograma(
                &self.huella,
                20.0 * u,
                20.0 * u,
                Some(tinta_campo(0.85 * alfa)),
            ))
            .center_x(lado_boton)
            .center_y(lado_boton)
            .into()
        } else {
            Space::new().width(lado_boton).into()
        };
        fila_campo = fila_campo.push(derecha);
        let ancho = ANCHO_CAMPO * u;
        let caja = container(fila_campo)
            .width(ancho)
            .height(alto_campo)
            .padding(Padding::ZERO.left(20.0 * u).right(6.0 * u))
            .center_y(alto_campo);
        let izquierda = ((self.pantalla.width - ancho) / 2.0).round();
        let campo = self.superficie(
            caja.into(),
            alto_campo / 2.0,
            self.material_campo(),
            alfa,
            move |_| (izquierda, y),
        );
        // La sacudida va en el relleno de una fila del ancho de la pantalla: el
        // cristal se mueve con el campo, y en 520 ms no se nota que no cambia.
        row![
            Space::new().width((izquierda + self.sacudida()).round().max(0.0)),
            campo
        ]
        .width(Fill)
        .into()
    }

    /// El único mensaje bajo el campo: con dos a la vez no se sabía a cuál
    /// atender.
    // 0.1.1
    // modificado en la 0.2.0 -- la pregunta de pam_bookos_huella invita a poner el dedo
    // modificado en la 0.2.4 -- solo cuando hay algo que decir, y nunca dos
    fn mensaje(&self, alfa: f32, y: f32) -> Elemento<'_> {
        let u = self.escala;
        let alto_pildora = ALTO_MENSAJE * u;
        let (texto, icono) = match (&self.error, &self.estado) {
            (Some(error), _) => (error.as_str(), Some(("aviso", rojo_aviso()))),
            _ if self.caps_lock && !matches!(self.estado, Estado::Usuario) => (
                self.idioma
                    .t("Bloq Mayús está activado", "Caps Lock is on"),
                Some(("bloq-mayusculas", tinta_campo(1.0))),
            ),
            (_, Estado::Usuario) if self.sesion_abierta() => {
                // Sin píldora: no es un aviso, es cómo está la cuenta.
                return container(
                    text(
                        self.idioma
                            .t("Tu sesión sigue abierta", "Your session is still open"),
                    )
                    .size((13.0 * u).round())
                    .font(peso(Weight::Medium))
                    .color(tema::alfa(
                        bloqueo::tinta_foto(self.tintas.acceso),
                        alfa,
                    )),
                )
                .center_y(alto_pildora)
                .into();
            }
            (
                _,
                Estado::Pregunta {
                    texto,
                    tipo: TipoEntrada::Visible,
                },
            ) => (texto.as_str(), None),
            (_, Estado::Aviso(aviso)) => (aviso.as_str(), None),
            _ => return Space::new().height(alto_pildora).into(),
        };
        let mut fila = row![].spacing(8.0 * u).align_y(Center);
        if let Some((nombre, color)) = icono {
            fila = fila.push(propio(nombre, 14.0 * u, tema::alfa(color, alfa)));
        }
        fila = fila.push(
            text(texto)
                .size((13.0 * u).round())
                .font(peso(Weight::Medium))
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
                .color(tinta_campo(alfa)),
        );
        let caja = container(fila)
            .max_width(400.0 * u)
            .padding([5.0 * u, 14.0 * u]);
        self.superficie(
            caja.into(),
            alto_pildora / 2.0,
            self.material_campo(),
            alfa,
            move |t| ((self.pantalla.width - t.width) / 2.0, y),
        )
    }
}

/// Las losas de un fondo. Con `alfa` por debajo de 1 cada una se mezcla con lo
/// que tiene debajo, que es bastante más caro que copiarla.
// añadido en la 0.2.4
fn losas(fondo: &crate::usuarios::Fondo, alfa: f32) -> Elemento<'_> {
    column(fondo.losas.iter().map(|fila| {
        row(fila.iter().map(|(losa, ancho, alto)| {
            image(losa.clone())
                .width(*ancho)
                .height(*alto)
                .filter_method(image::FilterMethod::Nearest)
                .opacity(alfa)
                .into()
        }))
        .into()
    }))
    .into()
}

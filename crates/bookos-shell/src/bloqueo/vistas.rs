//! Lo que se dibuja en cada capa del bloqueo.
//!
//! Aquí no hay ni posiciones en pantalla ni opacidades de entrada: cada vista
//! se rasteriza una vez en su estado final y es la GPU quien la mueve, la
//! recorta y la funde (ver [`super::Trazo`]). Tampoco hay fondos: los de las
//! superficies van en sus propias capas `Fondo…`, que son un color estirado.
// añadido en la 0.2.4

use iced_core::alignment::{Horizontal, Vertical};
use iced_core::font::Weight;
use iced_core::{Border, Color, Length, Padding};
use iced_widget::{Space, column, container, row, text};

use super::*;
use crate::icono::{self, Icono};

fn fuente(peso: Weight) -> iced_core::Font {
    iced_core::Font {
        weight: peso,
        ..iced_core::Font::DEFAULT
    }
}

/// Un renglón de alto fijo: el clic y el dibujo comparten las medidas, y un
/// alto que dependiera de la fuente los separaría.
fn linea<'a>(
    cadena: &str,
    ancho: f32,
    alto: f32,
    tamano: f32,
    peso: Weight,
    color: Color,
) -> PanelElement<'a> {
    container(
        text(crate::emergente::recortar_texto(cadena, ancho, tamano))
            .size(tamano)
            .font(fuente(peso))
            .wrapping(iced_core::text::Wrapping::None)
            .color(color),
    )
    .height(Length::Fixed(alto))
    .align_y(Vertical::Center)
    .into()
}

fn hueco<'a>(ancho: f32, alto: f32) -> PanelElement<'a> {
    Space::new()
        .width(Length::Fixed(ancho))
        .height(Length::Fixed(alto))
        .into()
}

/// `dentro` centrado en una caja, con placa redondeada si lleva color.
pub(super) fn caja<'a>(
    dentro: PanelElement<'a>,
    (ancho, alto): (f32, f32),
    placa: Option<Color>,
    radio: f32,
) -> PanelElement<'a> {
    container(dentro)
        .width(Length::Fixed(ancho))
        .height(Length::Fixed(alto))
        .center_x(Length::Fixed(ancho))
        .center_y(Length::Fixed(alto))
        .style(move |_| container::Style {
            background: placa.map(Into::into),
            border: Border {
                radius: radio.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

fn glifo<'a>(nombre: &str, lado: f32, color: Color) -> PanelElement<'a> {
    match icono::propio(nombre) {
        Some(ic) => icono::ver_teñido_propio(&ic, lado, color),
        None => hueco(lado, lado),
    }
}

/// `dentro` a partir de `(x, y)`, sin afectar a lo demás de la pila.
pub(super) fn en<'a>(x: f32, y: f32, dentro: PanelElement<'a>) -> PanelElement<'a> {
    container(dentro)
        .padding(Padding::ZERO.left(x).top(y))
        .into()
}

fn icono_aviso(aviso: &AvisoBloqueo, lado: f32) -> PanelElement<'_> {
    match &aviso.icono {
        Some(ic) if icono::es_campana(ic) => icono::ver_teñido(ic, lado, Some(tinta_campo())),
        Some(ic) => icono::ver(ic, lado, lado),
        None => hueco(lado, lado),
    }
}

/// La rueda de «comprobando» en sus ocho posiciones. Se giran en el propio SVG
/// y se guardan: un `Handle` nuevo por paso obligaría a volver a parsearlo.
fn rueda(paso: usize) -> &'static Icono {
    static PASOS: std::sync::OnceLock<Vec<Icono>> = std::sync::OnceLock::new();
    &PASOS.get_or_init(|| {
        (0..PASOS_RUEDA)
            .map(|k| {
                let giro = 360.0 / PASOS_RUEDA as f32 * k as f32;
                icono::desde_svg(
                    &include_str!("../../assets/iconos/cargando.svg")
                        .replacen(
                            "viewBox=\"0 0 24 24\">",
                            &format!(
                                "viewBox=\"0 0 24 24\"><g transform=\"rotate({giro} 12 12)\">"
                            ),
                            1,
                        )
                        .replace("</svg>", "</g></svg>"),
                )
            })
            .collect()
    })[paso % PASOS_RUEDA]
}

/// El anillo de lo que lleva la canción alrededor de la carátula plegada.
pub(crate) fn anillo(progreso: f32, pista: Color, avance: Color) -> Icono {
    const R: f32 = 22.5;
    let color = |c: Color| {
        let [r, g, b, _] = c.into_rgba8();
        format!("#{r:02x}{g:02x}{b:02x}")
    };
    let p = progreso.clamp(0.0, 1.0);
    let arco = if p >= 0.999 {
        format!(
            r#"<circle cx="24" cy="24" r="{R}" fill="none" stroke="{}" stroke-width="3"/>"#,
            color(avance)
        )
    } else if p > 0.0 {
        let a = -std::f32::consts::FRAC_PI_2 + p * std::f32::consts::TAU;
        format!(
            r#"<path d="M24 {}A{R} {R} 0 {} 1 {:.2} {:.2}" fill="none" stroke="{}" stroke-width="3" stroke-linecap="round"/>"#,
            24.0 - R,
            u8::from(p > 0.5),
            24.0 + R * a.cos(),
            24.0 + R * a.sin(),
            color(avance)
        )
    } else {
        String::new()
    };
    icono::desde_svg(&format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><circle cx="24" cy="24" r="{R}" fill="none" stroke="{}" stroke-opacity="{:.2}" stroke-width="3"/>{arco}</svg>"#,
        color(pista),
        pista.a
    ))
}

impl Bloqueo {
    // --- Acceso ------------------------------------------------------------

    pub(super) fn vista_acceso(&self) -> PanelElement<'_> {
        let avatar = self.avatar_tamano();
        let ancho = CAMPO_ANCHO.max(avatar);
        let mut acceso = column![self.avatar(avatar)].align_x(Horizontal::Center);
        if self.config.nombre {
            // Blanco siempre y con sombra: va sobre la foto en el centro de la
            // pantalla, que es donde menos se sabe qué color hay detrás.
            let nombre = |color: Color, dy: f32| {
                container(
                    text(self.usuario.nombre.clone())
                        .size(15.0)
                        .font(fuente(Weight::Semibold))
                        .wrapping(iced_core::text::Wrapping::None)
                        .color(color),
                )
                .width(Length::Fixed(ancho))
                .center_x(Length::Fixed(ancho))
                .padding(Padding::ZERO.top(dy))
            };
            acceso = acceso.push(hueco(1.0, HUECO_NOMBRE)).push(
                container(iced_widget::stack![
                    nombre(tema::alfa(Color::BLACK, 0.35), 1.0),
                    nombre(Color::WHITE, 0.0),
                ])
                .height(Length::Fixed(ALTO_NOMBRE)),
            );
        }
        acceso
            .push(hueco(1.0, HUECO_CAMPO))
            .push(self.campo())
            .width(Length::Fixed(ancho))
            .into()
    }

    /// El círculo del usuario, con su foto o sus iniciales. Sin aro: las
    /// superficies no llevan borde (HIG) y con foto competía con ella.
    fn avatar(&self, lado: f32) -> PanelElement<'_> {
        let dentro: PanelElement<'_> = match &self.usuario.foto {
            Some(handle) => iced_widget::image(handle.clone())
                .width(Length::Fixed(lado))
                .height(Length::Fixed(lado))
                // La foto se recorta al cuadrado y luego el contenedor la
                // redondea; sin `Cover` una foto apaisada saldría con franjas.
                .content_fit(iced_core::ContentFit::Cover)
                .into(),
            None => {
                let iniciales: String = self
                    .usuario
                    .nombre
                    .split_whitespace()
                    .filter_map(|p| p.chars().next())
                    .take(2)
                    .collect::<String>()
                    .to_uppercase();
                text(iniciales)
                    .size(lado * 0.38)
                    .font(fuente(Weight::Semibold))
                    .color(tono_claro(tema::acento()))
                    .into()
            }
        };
        // El contenedor del acento, opaco y oscuro: el azul vivo era lo que más
        // gritaba de la pantalla y gastaba en algo que no se pulsa el color de
        // las acciones.
        caja(
            dentro,
            (lado, lado),
            Some(tono_oscuro(tema::acento())),
            lado / 2.0,
        )
    }

    /// Cuántos puntos caben en el campo sin salirse: quitando el margen
    /// izquierdo (20), el botón con su margen (38) y el cursor.
    pub(super) fn caben(&self) -> usize {
        ((CAMPO_ANCHO - 20.0 - LADO_ENVIAR - 6.0 - 8.0) / (PUNTO + 6.0)) as usize
    }

    /// El campo de contraseña: los puntos y, a la derecha, la huella en reposo,
    /// el botón de entrar al escribir o la rueda mientras PAM comprueba.
    fn campo(&self) -> PanelElement<'_> {
        let tinta = tinta_campo();
        let comprobando = self.estado == Estado::Comprobando;
        let vacio = self.escritos == 0 && !comprobando;
        let mut dentro = row![].align_y(Vertical::Center);
        let mut puntos = row![].spacing(6.0).align_y(Vertical::Center);
        // Un punto por carácter, hasta donde caben, y **sin crecer al salir**:
        // nacer con un muelle eran ~30 repintados por tecla.
        for _ in 0..self.escritos.min(self.caben()) {
            puntos = puntos.push(caja(
                hueco(PUNTO, PUNTO),
                (PUNTO, PUNTO),
                Some(tinta),
                PUNTO / 2.0,
            ));
        }
        // El cursor **no parpadea**: serían dos repintados por segundo toda la
        // noche, y quieto dice lo mismo.
        if !comprobando {
            puntos = puntos.push(caja(hueco(2.0, 18.0), (2.0, 18.0), Some(tinta), 1.0));
        }
        dentro = dentro.push(puntos);
        if vacio {
            dentro = dentro
                .push(hueco(4.0, 1.0))
                .push(text(t("Contraseña", "Password")).size(14.0).color(texto2()));
        }
        let lado = (LADO_ENVIAR, LADO_ENVIAR);
        let derecha: PanelElement<'_> = if comprobando {
            caja(
                icono::ver_teñido_propio(rueda(self.paso_rueda), 20.0, tinta),
                lado,
                None,
                0.0,
            )
        } else if !vacio {
            caja(
                icono::ver_teñido_propio(&self.flecha, 16.0, tema::tinta_sobre(tema::acento())),
                lado,
                Some(tema::acento()),
                LADO_ENVIAR / 2.0,
            )
        } else if self.huella != Huella::Callada {
            // El latido dice que el sensor ha leído algo; el color, qué.
            let pulso = self.pulso_huella();
            let hacia = match self.huella {
                Huella::Reconocida => tema::verde(),
                Huella::NoCoincide => rojo(),
                _ => tema::acento(),
            };
            caja(
                icono::ver_teñido_propio(
                    &self.icono_huella,
                    20.0 + 4.0 * pulso,
                    tema::mezclar(tinta, hacia, pulso),
                ),
                lado,
                None,
                0.0,
            )
        } else {
            hueco(LADO_ENVIAR, LADO_ENVIAR)
        };
        container(dentro.push(Space::new().width(Length::Fill)).push(derecha))
            .width(Length::Fixed(CAMPO_ANCHO))
            .height(Length::Fixed(ALTO_CAMPO))
            .padding(Padding::ZERO.left(20.0).right(6.0))
            // Fijo y no `Fill`: `center_y(Fill)` **fija la altura a Fill**, no
            // solo centra, y el campo se estiraba hasta ocupar media pantalla.
            .center_y(Length::Fixed(ALTO_CAMPO))
            .into()
    }

    /// El renglón bajo el campo. El color va solo en el icono: el rojo del tema
    /// no llega a 4,5:1 sobre el cristal claro y el significado lo da la frase.
    pub(super) fn vista_mensaje(&self) -> PanelElement<'_> {
        let Some(m) = &self.mensaje else {
            return hueco(1.0, 1.0);
        };
        let mut fila = row![].spacing(8.0).align_y(Vertical::Center);
        if let Some((nombre, senal)) = m.icono() {
            fila = fila.push(glifo(nombre, 14.0, senal));
        }
        fila = fila.push(
            text(m.texto.as_str())
                .size(13.0)
                .font(fuente(Weight::Medium))
                .wrapping(iced_core::text::Wrapping::None)
                .color(tinta_campo()),
        );
        container(fila)
            .height(Length::Fixed(MENSAJE_ALTO))
            .center_y(Length::Fixed(MENSAJE_ALTO))
            .padding([0.0, MENSAJE_PAD])
            .into()
    }

    // --- Música ------------------------------------------------------------

    /// La carátula sola, a su tamaño grande y **cuadrada**: la redondea la GPU,
    /// que es lo que deja que pase de disco a cuadro sin volver a rasterizarla.
    pub(super) fn vista_caratula(&self) -> PanelElement<'_> {
        match self.medios.first().and_then(|m| m.caratula.clone()) {
            Some(h) => iced_widget::image(h)
                .width(Length::Fixed(MEDIOS_ARTE))
                .height(Length::Fixed(MEDIOS_ARTE))
                .into(),
            None => caja(
                glifo("musica", 32.0, texto2()),
                (MEDIOS_ARTE, MEDIOS_ARTE),
                Some(suave()),
                0.0,
            ),
        }
    }

    /// La carátula con sus esquinas ya puestas, para [`Bloqueo::view`]: allí no
    /// hay GPU que la redondee.
    pub(super) fn caratula_redondeada(&self, lado: f32) -> PanelElement<'_> {
        let medio = self.medios.first();
        let imagen = if self.musica_abierta() {
            medio
                .and_then(|m| m.fuente.as_deref())
                .and_then(|f| crate::medios::cargar_caratula(f, (lado * 3.0) as u32, 33.0))
                .map(|(h, _)| h)
        } else {
            medio
                .and_then(|m| m.caratula.as_ref())
                .and_then(crate::medios::caratula_redonda)
        };
        match imagen {
            Some(h) => iced_widget::image(h)
                .width(Length::Fixed(lado))
                .height(Length::Fixed(lado))
                .into(),
            None => caja(
                glifo("musica", lado * 0.45, texto2()),
                (lado, lado),
                Some(suave()),
                if self.musica_abierta() {
                    11.0
                } else {
                    lado / 2.0
                },
            ),
        }
    }

    /// Un mando de la música: se hunde un 8 % apretado (HIG §8).
    fn mando<'a>(
        &self,
        ic: &Icono,
        lado: f32,
        zona: f32,
        cual: Mando,
        color: Color,
        placa: bool,
    ) -> PanelElement<'a> {
        let h = self.hundimiento(cual);
        caja(
            icono::ver_teñido_propio(
                ic,
                lado * (1.0 - 0.08 * h),
                tema::mezclar(color, texto2(), h),
            ),
            (zona, MEDIOS_CONTROL),
            placa.then(suave),
            MEDIOS_CONTROL / 2.0,
        )
    }

    pub(super) fn vista_musica_plegada(&self) -> PanelElement<'_> {
        use crate::actividad::{PAUSA, PLAY, SIGUIENTE};
        use crate::medios::Orden;
        let Some(medio) = self.medios.first() else {
            return hueco(1.0, 1.0);
        };
        let tinta = tinta_campo();
        let fondo = fondo_medio(medio);
        let detalle = if medio.reproduciendo {
            medio.detalle.clone()
        } else {
            format!("{} · {}", t("En pausa", "Paused"), medio.detalle)
        };
        let lado = ISLA_ALTO - 2.0 * ISLA_PAD;
        let aro = icono::ver_propio(
            anillo(
                medio.progreso.unwrap_or(0.0),
                suave(),
                realce_medio(medio, fondo),
            ),
            lado,
            lado,
        );
        row![
            aro,
            hueco(12.0, 1.0),
            column![
                linea(
                    &medio.titulo,
                    ISLA_INFO,
                    19.0,
                    14.0,
                    Weight::Semibold,
                    tinta
                ),
                linea(&detalle, ISLA_INFO, 17.0, 12.0, Weight::Normal, texto2()),
            ]
            .width(Length::Fixed(ISLA_INFO)),
            self.mando(
                svg_cacheado(if medio.reproduciendo { PAUSA } else { PLAY }),
                22.0,
                MEDIOS_CONTROL,
                Mando::Orden(Orden::Alternar),
                tinta,
                false
            ),
            self.mando(
                svg_cacheado(SIGUIENTE),
                20.0,
                MEDIOS_CONTROL,
                Mando::Orden(Orden::Siguiente),
                tinta,
                false
            ),
        ]
        .height(Length::Fixed(ISLA_ALTO))
        .padding([0.0, ISLA_PAD])
        .align_y(Vertical::Center)
        .into()
    }

    pub(super) fn vista_musica_abierta(&self) -> PanelElement<'_> {
        use crate::actividad::{ANTERIOR, PAUSA, PLAY, SIGUIENTE};
        use crate::medios::{Nivel, Orden, Repetir};
        let Some(medio) = self.medios.first() else {
            return hueco(1.0, 1.0);
        };
        let (tinta, tinta2) = (tinta_campo(), texto2());

        let info = container(column![
            linea(&medio.titulo, MEDIOS_INFO, 23.0, 17.0, Weight::Bold, tinta),
            linea(
                &medio.detalle,
                MEDIOS_INFO,
                18.0,
                13.0,
                Weight::Normal,
                tinta2
            ),
        ])
        .height(Length::Fixed(MEDIOS_ARTE))
        .align_y(Vertical::Center);

        // Mientras se arrastra manda el dedo, tiempos incluidos.
        let progreso = self
            .arrastre
            .or(medio.progreso)
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        let posicion = match (self.arrastre, medio.duracion) {
            (Some(f), Some(d)) => Some((f * d as f32).round() as u64),
            _ => medio.posicion,
        };
        // Engorda bajo el cursor y agarrada: dice que se puede arrastrar. Cabe
        // en su fila sin mover nada.
        let grosor = 5.0 + 5.0 * self.grosor_barra.valor().clamp(0.0, 1.0);
        let tramo = |ancho: f32, color: Color| {
            caja(hueco(1.0, 1.0), (ancho, grosor), Some(color), grosor / 2.0)
        };
        // Lo recorrido va encima de la pista entera y no al lado de lo que
        // falta: dos tramos redondeados se leían como dos barras.
        let barra = container(iced_widget::stack![
            tramo(MEDIOS_BARRA_W, suave()),
            tramo(
                (MEDIOS_BARRA_W * progreso).max(grosor),
                realce_medio(medio, fondo_medio(medio))
            ),
        ])
        .height(Length::Fixed(MEDIOS_BARRA_FILA))
        .align_y(Vertical::Center);
        let restante = match (posicion, medio.duracion) {
            (Some(p), Some(d)) => format!("-{}", crate::medios::reloj(d.saturating_sub(p))),
            (_, Some(d)) => crate::medios::reloj(d),
            _ => String::new(),
        };
        // Entre los dos tiempos, que es donde sobra sitio: junto al título
        // partía la línea en cuanto el nombre era largo.
        let calidad = medio.calidad.as_ref().map_or("", |c| match c.nivel() {
            Nivel::HiRes => "Hi-Res Lossless",
            Nivel::SinPerdida => "Lossless",
            Nivel::ConPerdida => "",
        });
        let tiempo = |cadena: String| text(cadena).size(12.0).color(tinta2);
        let tiempos = row![
            container(tiempo(
                posicion.map(crate::medios::reloj).unwrap_or_default()
            ))
            .width(Length::Fixed(60.0)),
            container(
                text(calidad)
                    .size(11.0)
                    .font(fuente(Weight::Semibold))
                    .color(tinta2)
            )
            .center_x(Length::Fill),
            container(tiempo(restante))
                .width(Length::Fixed(60.0))
                .align_x(Horizontal::Right),
        ]
        .height(Length::Fixed(16.0))
        .align_y(Vertical::Center);

        let mut pila = iced_widget::stack![
            container(Space::new())
                .width(Length::Fixed(MEDIOS_ANCHO))
                .height(Length::Fixed(MEDIOS_ALTO)),
            en(MEDIOS_INFO_X, MEDIOS_PAD, info.into()),
            en(
                PLEGAR_X,
                PLEGAR_Y,
                caja(
                    glifo("chevron-arriba", 16.0, tinta2),
                    (MEDIOS_CONTROL, MEDIOS_CONTROL),
                    None,
                    0.0
                )
            ),
            en(MEDIOS_PAD, MEDIOS_BARRA_Y, barra.into()),
            en(
                MEDIOS_PAD,
                MEDIOS_BARRA_Y + MEDIOS_BARRA_FILA,
                container(tiempos)
                    .width(Length::Fixed(MEDIOS_BARRA_W))
                    .into()
            ),
        ];
        for (mando, centro) in self.mandos() {
            let (ic, lado, zona, color, placa) = match mando {
                Mando::Orden(Orden::Alternar) => (
                    svg_cacheado(if medio.reproduciendo { PAUSA } else { PLAY }),
                    30.0,
                    56.0,
                    tinta,
                    false,
                ),
                Mando::Orden(Orden::Anterior) => {
                    (svg_cacheado(ANTERIOR), 22.0, MEDIOS_CONTROL, tinta, false)
                }
                Mando::Orden(_) => (svg_cacheado(SIGUIENTE), 22.0, MEDIOS_CONTROL, tinta, false),
                Mando::Lateral(l) => {
                    let (ic, puesto) = match l {
                        Lateral::Aleatorio => {
                            (svg_cacheado(ALEATORIO_PLAYER), self.aleatorio == Some(true))
                        }
                        Lateral::Repetir => (
                            icono_repetir(),
                            self.repetir.is_some_and(|r| r != Repetir::No),
                        ),
                    };
                    let color = if puesto { tinta } else { tinta2 };
                    (ic, 18.0, MEDIOS_CONTROL, color, puesto)
                }
            };
            pila = pila.push(en(
                centro - zona / 2.0,
                MEDIOS_CONTROLES_Y,
                self.mando(ic, lado, zona, mando, color, placa),
            ));
            // Repetir la canción lleva el «1», como en el centro de control.
            if mando == Mando::Lateral(Lateral::Repetir) && self.repetir == Some(Repetir::Cancion) {
                let uno = text("1")
                    .size(8.0)
                    .font(fuente(Weight::Bold))
                    .color(tema::tinta_sobre(tinta));
                pila = pila.push(en(
                    centro + 5.0,
                    MEDIOS_CONTROLES_Y + 8.0,
                    caja(uno.into(), (11.0, 11.0), Some(tinta), 5.5),
                ));
            }
        }
        pila.into()
    }

    // --- Avisos ------------------------------------------------------------

    pub(super) fn vista_avisos_resumen(&self) -> PanelElement<'_> {
        let mut iconos = row![].spacing(4.0);
        let vistos = self.avisos.len().min(3);
        for a in &self.avisos[..vistos] {
            iconos = iconos.push(icono_aviso(a, 28.0));
        }
        let ancho = MEDIOS_ANCHO - 2.0 * 14.0 - vistos as f32 * 32.0 + 4.0 - 12.0 - 28.0;
        row![
            iconos,
            hueco(12.0, 1.0),
            column![
                linea(
                    &self.titulo_avisos(),
                    ancho,
                    19.0,
                    14.0,
                    Weight::Semibold,
                    tinta_campo()
                ),
                linea(
                    &self.nombres_avisos(),
                    ancho,
                    17.0,
                    12.0,
                    Weight::Normal,
                    texto2()
                ),
            ],
            Space::new().width(Length::Fill),
            glifo("chevron-abajo", 16.0, texto2()),
        ]
        .width(Length::Fixed(MEDIOS_ANCHO))
        .height(Length::Fixed(ISLA_ALTO))
        .padding(Padding::ZERO.left(14.0).right(18.0))
        .align_y(Vertical::Center)
        .into()
    }

    pub(super) fn vista_avisos_cabecera(&self) -> PanelElement<'_> {
        row![
            text(self.titulo_avisos())
                .size(14.0)
                .font(fuente(Weight::Bold))
                .color(tinta_campo()),
            Space::new().width(Length::Fill),
            glifo("chevron-arriba", 16.0, texto2()),
        ]
        .width(Length::Fixed(MEDIOS_ANCHO))
        .height(Length::Fixed(AVISOS_CABECERA))
        .padding(Padding::ZERO.left(MEDIOS_PAD).right(18.0))
        .align_y(Vertical::Center)
        .into()
    }

    /// Las filas `desde..hasta`, una por aplicación. Sin el contenido: con la
    /// sesión bloqueada solo se dice de quién es, cuántas y cuándo.
    pub(super) fn vista_avisos_filas(&self, desde: usize, hasta: usize) -> PanelElement<'_> {
        let mut filas = column![];
        for (i, a) in self.avisos.iter().enumerate().take(hasta).skip(desde) {
            const INFO: f32 = MEDIOS_ANCHO - 2.0 * MEDIOS_PAD - 32.0 - 12.0;
            let fila = row![
                icono_aviso(a, 32.0),
                hueco(12.0, 1.0),
                column![
                    row![
                        linea(
                            &a.app,
                            INFO - 60.0,
                            19.0,
                            14.0,
                            Weight::Semibold,
                            tinta_campo()
                        ),
                        Space::new().width(Length::Fill),
                        linea(&a.hace(), 56.0, 19.0, 12.0, Weight::Normal, texto2()),
                    ],
                    linea(
                        &cuantas(a.cuantos),
                        INFO,
                        17.0,
                        12.0,
                        Weight::Normal,
                        texto2()
                    ),
                ]
                .width(Length::Fixed(INFO)),
            ]
            .align_y(Vertical::Center);
            filas = filas.push(caja(
                caja(
                    fila.into(),
                    (MEDIOS_ANCHO - 12.0, AVISO_ALTO - 4.0),
                    (self.fila_pulsada == Some(i)).then(suave),
                    tema::R_CONTROL,
                ),
                (MEDIOS_ANCHO, AVISO_ALTO),
                None,
                0.0,
            ));
        }
        filas.into()
    }

    pub(super) fn vista_avisos_mas(&self) -> PanelElement<'_> {
        let r = self.reparto();
        let vistas = if self.avisos_todos { r.todas } else { r.base };
        let n = self.avisos.len().saturating_sub(vistas).max(1);
        let rotulo = match (n, t("es", "en")) {
            (1, "es") => "1 app más".to_string(),
            (1, _) => "1 more app".to_string(),
            (n, "es") => format!("{n} apps más"),
            (n, _) => format!("{n} more apps"),
        };
        // Sin flecha cuando ya no caben más: no prometer algo que no pasa.
        let flecha = if r.todas > vistas {
            glifo("chevron-abajo", 16.0, texto2())
        } else {
            hueco(16.0, 16.0)
        };
        row![
            caja(flecha, (32.0, 32.0), None, 0.0),
            hueco(12.0, 1.0),
            text(rotulo)
                .size(13.0)
                .font(fuente(Weight::Semibold))
                .color(tinta_campo()),
        ]
        .width(Length::Fixed(MEDIOS_ANCHO))
        .height(Length::Fixed(AVISOS_MAS))
        .padding([0.0, MEDIOS_PAD])
        .align_y(Vertical::Center)
        .into()
    }

    pub(super) fn vista_avisos_pie(&self) -> PanelElement<'_> {
        const ANCHO: f32 = MEDIOS_ANCHO - 2.0 * MEDIOS_PAD;
        column![
            crate::emergente::control::divisor(ANCHO),
            row![
                glifo("bloquear", 14.0, texto2()),
                hueco(8.0, 1.0),
                text(t(
                    "El contenido se ve al desbloquear",
                    "Unlock to see the content"
                ))
                .size(12.0)
                .color(texto2()),
            ]
            .height(Length::Fixed(AVISOS_PIE - 0.5))
            .align_y(Vertical::Center),
        ]
        .padding([0.0, MEDIOS_PAD])
        .into()
    }

    // --- Fila de estado y menús --------------------------------------------

    pub(super) fn vista_fila(&self) -> PanelElement<'_> {
        let tinta = tinta_foto(self.tinta.fila);
        let placa = |cual: Cual| {
            (self.abierto == Abierto::Menu(cual)).then(|| {
                if self.tinta.fila {
                    tema::hexa(0x0b2226, 0.16)
                } else {
                    tema::alfa(Color::WHITE, 0.24)
                }
            })
        };
        // En tinta oscura no hay sombra: solo ensuciaría el trazo.
        let con_sombra = !self.tinta.fila;
        let pictograma = |nombre: &str| -> PanelElement<'_> {
            let capa = |color: Color, dy: f32| {
                container(glifo(nombre, 20.0, color)).padding(Padding {
                    top: dy,
                    bottom: 1.0 - dy,
                    ..Padding::ZERO
                })
            };
            if con_sombra {
                iced_widget::stack![capa(tema::alfa(Color::BLACK, 0.35), 1.0), capa(tinta, 0.0)]
                    .into()
            } else {
                capa(tinta, 0.0).into()
            }
        };
        let zona = |dentro, ancho: f32, cual: Cual| {
            caja(
                caja(dentro, (ancho - 6.0, 32.0), placa(cual), 16.0),
                (ancho, FILA_ALTO),
                None,
                0.0,
            )
        };
        let mut fila = row![];
        if let Some((ic, cifra, color)) = &self.bateria {
            fila = fila.push(zona(
                row![
                    icono::ver(ic, 28.0, 28.0),
                    hueco(7.0, 1.0),
                    text(cifra.clone())
                        .size(13.0)
                        .font(fuente(Weight::Semibold))
                        .color(*color),
                ]
                .align_y(Vertical::Center)
                .into(),
                self.ancho_bateria(),
                Cual::Bateria,
            ));
        }
        let con_red = self.red.is_some_and(|r| r.up);
        fila.push(zona(
            pictograma(if con_red { "wifi" } else { "wifi-apagado" }),
            FILA_ZONA,
            Cual::Wifi,
        ))
        .push(zona(pictograma("apagar"), FILA_ZONA, Cual::Apagar))
        .into()
    }

    pub(super) fn vista_menu(&self) -> PanelElement<'_> {
        match &self.menu {
            Some(Menu::Bateria(e)) => container(e.contenido()).padding(MENU_PAD).into(),
            Some(Menu::Wifi(r)) => container(r.contenido(false)).padding(MENU_PAD).into(),
            Some(Menu::Apagar) => self.vista_apagar(),
            None => hueco(1.0, 1.0),
        }
    }

    fn vista_apagar(&self) -> PanelElement<'_> {
        let mut filas = column![];
        for (i, peticion) in acciones().iter().enumerate() {
            if Some(i) == corte_acciones() {
                filas = filas.push(en(
                    12.0,
                    6.0,
                    column![
                        crate::emergente::control::divisor(APAGAR_ANCHO - 36.0),
                        hueco(1.0, 6.0)
                    ]
                    .into(),
                ));
            }
            filas = filas.push(caja(
                row![
                    hueco(12.0, 1.0),
                    glifo(peticion.icono(), 20.0, tinta_campo()),
                    hueco(12.0, 1.0),
                    text(peticion.rotulo())
                        .size(14.0)
                        .font(fuente(Weight::Medium))
                        .color(tinta_campo()),
                    Space::new().width(Length::Fill),
                ]
                .align_y(Vertical::Center)
                .into(),
                (APAGAR_ANCHO - 12.0, APAGAR_FILA),
                (self.accion_senalada == Some(i)).then(suave),
                tema::R_CONTROL,
            ));
        }
        container(filas).padding(6.0).into()
    }

    /// La pregunta antes de apagar, reiniciar o cerrar sesión, dentro del mismo
    /// menú: no salta un diálogo al centro para algo que se pidió arriba.
    pub(super) fn vista_confirmar(&self) -> PanelElement<'_> {
        let Some((_, c)) = &self.confirmacion else {
            return hueco(1.0, 1.0);
        };
        let mut cuerpo = column![];
        for l in lineas_confirmar(c.accion) {
            cuerpo = cuerpo.push(linea(
                &l,
                f32::INFINITY,
                CONFIRMAR_LINEA,
                13.0,
                Weight::Normal,
                texto2(),
            ));
        }
        let (fondo_si, tinta_si) = if c.accion.es_destructiva() {
            tema::pareja_destructiva()
        } else {
            (tema::acento(), tema::sobre_acento())
        };
        let boton = |rotulo: &'static str, fondo: Color, tinta: Color, foco: bool| {
            container(
                text(rotulo)
                    .size(14.0)
                    .font(fuente(Weight::Semibold))
                    .color(tinta),
            )
            .center_x(Length::Fixed(CONFIRMAR_BOTON))
            .center_y(Length::Fixed(CONFIRMAR_BOTON_ALTO))
            .style(move |_| container::Style {
                background: Some(fondo.into()),
                border: Border {
                    radius: tema::R_CONTROL.into(),
                    // Es el foco del teclado, no un borde: solo sale al usarlo.
                    width: if foco { 2.0 } else { 0.0 },
                    color: tinta_campo(),
                },
                ..Default::default()
            })
        };
        let aceptar = c.aceptar();
        column![
            en(
                CONFIRMAR_PAD,
                0.0,
                column![
                    linea(
                        c.accion.titulo(),
                        APAGAR_ANCHO - 2.0 * CONFIRMAR_PAD,
                        23.0,
                        17.0,
                        Weight::Bold,
                        tinta_campo()
                    ),
                    hueco(1.0, 6.0),
                    cuerpo,
                ]
                .into()
            ),
            hueco(1.0, 16.0),
            en(
                14.0,
                0.0,
                row![
                    boton(
                        t("Cancelar", "Cancel"),
                        suave(),
                        tinta_campo(),
                        self.foco_teclado && !aceptar
                    ),
                    hueco(8.0, 1.0),
                    boton(
                        c.accion.etiqueta(),
                        fondo_si,
                        tinta_si,
                        self.foco_teclado && aceptar
                    ),
                ]
                .into()
            ),
        ]
        .padding(Padding::ZERO.top(CONFIRMAR_PAD))
        .into()
    }
}

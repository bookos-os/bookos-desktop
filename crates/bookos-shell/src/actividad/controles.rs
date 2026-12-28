use super::*;
use crate::TeclaPulsada;

pub(crate) struct Control {
    pub nombre: String,
    pub rect: (f32, f32, f32, f32),
    pub porcentaje: Option<f32>,
}

impl Control {
    fn boton(nombre: &str, x: f32, y: f32, w: f32, h: f32) -> Self {
        Self {
            nombre: nombre.into(),
            rect: (x, y, w, h),
            porcentaje: None,
        }
    }

    fn centro(&self) -> (f32, f32) {
        let (x, y, w, h) = self.rect;
        (x + w / 2.0 + MARGEN_SOMBRA, y + h / 2.0 + MARGEN_SOMBRA)
    }
}

impl Actividad {
    // El teclado y el lector activan los mismos puntos que el puntero para que
    // el menú, la cola y las acciones locales sigan un único camino.
    pub(crate) fn controles_isla(&self) -> Vec<Control> {
        let mut lista = Vec::new();
        if self.vista == Vista::Compacta {
            if let Clase::Asistente(fase) = self.estado.clase {
                let accion = match fase {
                    Fase::Escuchando => t("Terminar de hablar", "Finish speaking"),
                    Fase::Pensando => t("Minimizar", "Minimize"),
                    Fase::Hecho => t("Cerrar", "Close"),
                    Fase::Minimizado | Fase::Respuesta | Fase::Error => t("Expandir", "Expand"),
                };
                let w = self.ancho_pildora();
                let h = self.alto_pildora();
                if matches!(fase, Fase::Minimizado | Fase::Hecho) {
                    return vec![Control::boton(accion, 0.0, 0.0, w, h)];
                }
                let x = w - ASIS_LADO - ASIS_CERRAR_PILDORA;
                return vec![
                    Control::boton(accion, 0.0, 0.0, x, h),
                    Control::boton(t("Cerrar", "Close"), x, 0.0, ASIS_CERRAR_PILDORA, h),
                ];
            }
            for (i, b) in self.indicadores().take(self.otras()).enumerate() {
                lista.push(Control::boton(
                    b.nombre(),
                    self.inicio_indicadores() + i as f32 * CONTADOR_W,
                    0.0,
                    CONTADOR_W,
                    self.alto_pildora(),
                ));
            }
            return lista;
        }
        let ancho = ABIERTO_W - PAD * 2.0;
        if let Clase::Asistente(fase) = self.estado.clase {
            return vec![
                Control::boton(
                    t("Cerrar", "Close"),
                    ABIERTO_W - PAD - ASIS_CERRAR,
                    PAD,
                    ASIS_CERRAR,
                    ASIS_CERRAR,
                ),
                Control::boton(
                    if fase == Fase::Error {
                        t("Reintentar", "Retry")
                    } else {
                        t("Aceptar", "OK")
                    },
                    PAD,
                    self.boton_asistente_y(),
                    ancho,
                    BOTON_H,
                ),
            ];
        }
        lista.push(Control::boton(
            &format!("{} {}", t("Abrir", "Open"), self.app_nombre),
            CAB_APP_X,
            CAB_APP_Y,
            self.ancho_cab_app(),
            CAB_APP_H,
        ));
        lista.push(Control::boton(
            t("Más opciones", "More options"),
            ABIERTO_W - MAS_DER - MAS_W,
            CAB_APP_Y,
            MAS_W,
            CAB_APP_H,
        ));
        if self.vista == Vista::Menu {
            for (i, nombre) in [
                t("Abrir", "Open"),
                t("Mostrar primero", "Show first"),
                t("Ocultar de la isla", "Hide from the island"),
                t("Ajustes", "Settings"),
            ]
            .into_iter()
            .enumerate()
            {
                if i != 1 || !self.es_la_primera() {
                    lista.push(Control::boton(
                        nombre,
                        PAD,
                        PAD + CAB_EXTRA + i as f32 * MENU_FILA_H,
                        ancho,
                        MENU_FILA_H,
                    ));
                }
            }
        } else {
            let pausa = if self.estado.pausado {
                t("Reanudar", "Resume")
            } else {
                t("Pausar", "Pause")
            };
            let parar = t("Detener", "Stop");
            match self.estado.clase {
                Clase::Player => {
                    let centro = ABIERTO_W / 2.0;
                    let lado = CTRL_PLAY / 2.0 + CTRL_SEP + CTRL_LADO / 2.0;
                    let fin = lado + CTRL_LADO / 2.0 + CTRL_SEP + CTRL_PLANO / 2.0;
                    for (nombre, dx, w) in [
                        (t("Aleatorio", "Shuffle"), -fin, CTRL_PLANO),
                        (t("Anterior", "Previous"), -lado, CTRL_LADO),
                        (pausa, 0.0, CTRL_PLAY),
                        (t("Siguiente", "Next"), lado, CTRL_LADO),
                        (t("Favorita", "Favorite"), fin, CTRL_PLANO),
                    ] {
                        if dx != fin || self.estado.cola.iter().any(|i| i.actual) {
                            lista.push(Control::boton(
                                nombre,
                                centro + dx - w / 2.0,
                                CAB_EXTRA + CTRL_Y,
                                w,
                                CTRL_H,
                            ));
                        }
                    }
                    if self.estado.duracion_ms > 0 {
                        let x = PAD + TIEMPO_W + 10.0;
                        lista.push(Control {
                            porcentaje: Some(
                                (100.0 * self.estado.posicion_ms as f32
                                    / self.estado.duracion_ms as f32)
                                    .clamp(0.0, 100.0),
                            ),
                            ..Control::boton(
                                t("Posición", "Position"),
                                x,
                                CAB_EXTRA + BARRA_Y,
                                ABIERTO_W - 2.0 * x,
                                BARRA_H,
                            )
                        });
                    }
                    if self.filas_cola() > 0 {
                        lista.push(Control::boton(
                            t("A continuación", "Up next"),
                            PAD,
                            CAB_EXTRA + SEC_Y,
                            centro - PAD,
                            SEC_H,
                        ));
                    }
                    lista.push(Control {
                        porcentaje: Some(self.estado.volumen as f32),
                        ..Control::boton(
                            t("Volumen", "Volume"),
                            VOL_X0 + VOL_PULGAR / 2.0,
                            CAB_EXTRA + SEC_Y,
                            VOL_X1 - VOL_X0 - VOL_PULGAR,
                            SEC_H,
                        )
                    });
                    if self.vista == Vista::Cola {
                        for (i, item) in self.cola_visible().iter().enumerate() {
                            let y = CAB_EXTRA
                                + PLAYER_H
                                + COLA_SEP
                                + COLA_PAD
                                + COLA_CAB_H
                                + i as f32 * COLA_FILA_H;
                            lista.push(Control::boton(
                                &item.titulo,
                                COLA_PAD,
                                y,
                                ABIERTO_W - COLA_PAD * 2.0 - 40.0,
                                COLA_FILA_H,
                            ));
                            lista.push(Control::boton(
                                &format!("{} · {}", t("Favorita", "Favorite"), item.titulo),
                                ABIERTO_W - COLA_PAD - 40.0,
                                y,
                                40.0,
                                COLA_FILA_H,
                            ));
                        }
                    }
                }
                Clase::Timer => {
                    let izquierda = if self.estado.restante_ms < 0 {
                        t("Aplazar", "Snooze")
                    } else {
                        pausa
                    };
                    lista.push(Control::boton(
                        izquierda,
                        PAD,
                        CAB_EXTRA + TIMER_BOTON_Y,
                        ancho / 2.0 - 6.0,
                        BOTON_H,
                    ));
                    lista.push(Control::boton(
                        parar,
                        ABIERTO_W / 2.0 + 6.0,
                        CAB_EXTRA + TIMER_BOTON_Y,
                        ancho / 2.0 - 6.0,
                        BOTON_H,
                    ));
                }
                Clase::Recorder => {
                    for (nombre, x) in [
                        (pausa, ABIERTO_W / 2.0 - 14.0 - REC_BOTON),
                        (parar, ABIERTO_W / 2.0 + 14.0),
                    ] {
                        lista.push(Control::boton(
                            nombre,
                            x,
                            CAB_EXTRA + REC_BOTON_Y,
                            REC_BOTON,
                            REC_BOTON,
                        ));
                    }
                }
                Clase::Transfer => lista.push(Control::boton(
                    self.estado.transferencia.boton().0,
                    PAD,
                    CAB_EXTRA + TRANSFER_BOTON_Y,
                    ancho,
                    BOTON_H,
                )),
                Clase::Calendar => lista.push(Control::boton(
                    t("Descartar", "Dismiss"),
                    PAD,
                    CAB_EXTRA + CAL_BOTON_Y,
                    ancho,
                    BOTON_H,
                )),
                Clase::Auriculares if self.estado.anc.is_some() => {
                    for (i, nombre) in [
                        t("Desactivada", "Off"),
                        t("Ambiente", "Ambient"),
                        t("Cancelación", "Noise cancelling"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        lista.push(Control::boton(
                            nombre,
                            PAD + i as f32 * ancho / 3.0,
                            CAB_EXTRA + AUR_BOTON_Y,
                            ancho / 3.0,
                            BOTON_H,
                        ));
                    }
                }
                Clase::Auriculares => lista.push(Control::boton(
                    t("Ajustes", "Settings"),
                    PAD,
                    CAB_EXTRA + AUR_BOTON_Y,
                    ancho,
                    BOTON_H,
                )),
                Clase::Monitor | Clase::Asistente(_) => {}
            }
        }
        if self.con_columna() {
            for ((y, lado), b) in self.columna().into_iter().zip(&self.burbujas) {
                if !b.actual {
                    lista.push(Control::boton(
                        b.nombre(),
                        ABIERTO_W + (COLUMNA - lado) / 2.0,
                        y - lado / 2.0,
                        lado,
                        lado,
                    ));
                }
            }
        }
        lista
    }

    pub(super) fn con_foco<'a>(&self, tarjeta: PanelElement<'a>) -> PanelElement<'a> {
        let Some(i) = self.foco else { return tarjeta };
        let Some(control) = self.controles_isla().into_iter().nth(i) else {
            return tarjeta;
        };
        let (x, y, w, h) = control.rect;
        let borde = container(Space::new())
            .width(w + 4.0)
            .height(h + 4.0)
            .style(|_| container::Style {
                border: Border {
                    color: tema::acento(),
                    width: 2.0,
                    radius: 10.0.into(),
                },
                ..Default::default()
            });
        stack![
            tarjeta,
            container(borde).padding(iced_core::Padding {
                left: x - 2.0,
                top: y - 2.0,
                ..Default::default()
            })
        ]
        .into()
    }
}

impl Burbuja {
    fn nombre(&self) -> &'static str {
        match self.clase {
            Clase::Recorder => t("Grabadora", "Recorder"),
            Clase::Timer => t("Temporizador", "Timer"),
            Clase::Transfer if self.app_id == "com.bookos.explorer" => t("Archivos", "Files"),
            Clase::Transfer => "Book Share",
            Clase::Calendar => t("Calendario", "Calendar"),
            Clase::Player => t("Música", "Music"),
            Clase::Monitor => "Monitor",
            Clase::Auriculares => t("Auriculares", "Headphones"),
            Clase::Asistente(_) => "Zenith",
        }
    }
}

impl crate::Shell {
    pub fn tecla_actividad(&mut self, tecla: &TeclaPulsada) -> Option<Option<crate::Accion>> {
        use TeclaPulsada::*;
        let (a, canvas) = self.actividad.as_mut()?;
        if !a.desplegada() {
            return None;
        }
        if *tecla == Escape {
            self.recoger_actividad();
            return Some(None);
        }
        if a.foco.is_none() && *tecla != Tabulador {
            return None;
        }
        let controles = a.controles_isla();
        let n = controles.len();
        let i = a.foco.filter(|i| *i < n);
        let control = i.and_then(|i| controles.get(i));
        match tecla {
            Tabulador | Abajo => a.foco = Some(i.map_or(0, |v| (v + 1) % n)),
            Arriba => a.foco = Some((i.unwrap_or(0) + n - 1) % n),
            Intro | Caracter(' ') => {
                let control = control?;
                if control.porcentaje.is_none() {
                    let (x, y) = control.centro();
                    return Some(self.actividad_pulsar(x, y));
                }
            }
            Izquierda | Derecha => {
                let control = control?;
                if let Some(valor) = control.porcentaje {
                    let paso = if *tecla == Derecha { 5.0 } else { -5.0 };
                    let (x, _, w, _) = control.rect;
                    return Some(self.actividad_pulsar(
                        MARGEN_SOMBRA + x + w * (valor + paso).clamp(0.0, 100.0) / 100.0,
                        control.centro().1,
                    ));
                }
                a.foco = Some(if *tecla == Derecha {
                    (i? + 1) % n
                } else {
                    (i? + n - 1) % n
                });
            }
            _ => return None,
        }
        canvas.painted_once = false;
        Some(None)
    }
}

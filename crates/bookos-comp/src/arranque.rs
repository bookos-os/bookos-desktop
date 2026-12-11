//! Pantalla de carga durante el arranque de la sesión gráfica.
//!
//! Nada más abrir KMS —antes de cargar el shell, compilar shaders o
//! decodificar el fondo— la pantalla sigue en negro, como la deja el greeter
//! al ceder el VT. Si la sesión anterior dejó su fondo guardado
//! ([`guardar_fondo`]), al terminar la carga el negro se abre a ese fondo
//! difuminado, que se enfoca hasta el escritorio mientras entran el panel y el
//! dock. Sin fondo guardado —el primer inicio— se enseña el emblema de BookOS
//! con una barra fina y se disuelve hacia el escritorio.
//!
//! Todo lo animado va después de «listo»: mientras se inicializa, el hilo del
//! compositor no pinta, y una animación empezada antes saltaría de golpe.

use std::time::{Duration, Instant};

use resvg::tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Transform as SkiaTransform};
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::memory::{
    MemoryRenderBuffer, MemoryRenderBufferRenderElement,
};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::utils::{Logical, Physical, Point, Rectangle, Transform};

use crate::cursor::OverlayElement;

use bookos_shell::carga_sesion::{
    ALTO_BARRA as BARRA_ALTO, ANCHO_BARRA as BARRA_ANCHO, DESFASE_Y,
    LOGO as LOGO_LOGICO, PISTA, PROGRESO_INICIAL, PROGRESO_REDUCIDO, RELLENO, SEPARACION,
};

const PROGRESO_ESPERA_MAX: f32 = 0.56;
const DURACION_ESPERA: Duration = Duration::from_millis(450);
const DURACION_LLENADO: Duration = Duration::from_millis(320);
const PAUSA_COMPLETO: Duration = Duration::from_millis(60);
const DURACION_SALIDA: Duration = bookos_shell::tema::D_PAGINA;

/// Desde «listo», cuándo empieza a enfocarse el fondo: con el negro ya a
/// medio abrir, para que se lea primero el fondo y luego el escritorio.
const RETRASO_ENFOQUE: Duration = Duration::from_millis(140);
const DURACION_ENFOQUE: Duration = bookos_shell::tema::D_DESBLOQUEO;
/// Desde «listo», cuándo entran el panel y el dock: con el escritorio ya
/// casi nítido, para que no se pierdan bajo el difuminado.
pub const RETRASO_BARRAS: Duration = Duration::from_millis(260);

const LOGO_SALIDA_LOGICO: i32 = 88;
const DURACION_SALIDA_PANTALLA: Duration = bookos_shell::tema::D_VENTANA;
const PAUSA_SALIDA_PANTALLA: Duration = Duration::from_millis(70);

/// Acción que se ejecutará al completar el fundido elegante de salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotivoSalida {
    CerrarSesion,
    Reiniciar,
    Apagar,
}

/// Pantalla de salida suave al cerrar sesión, reiniciar o apagar.
pub struct PantallaSalida {
    inicio: Instant,
    motivo: MotivoSalida,
    ejecutado: bool,
    escala: f64,
    logo: Option<MemoryRenderBuffer>,
    logo_fisico: (i32, i32),
    fondo_id: Id,
}

fn normalizar_escala(escala: f64) -> f64 {
    if escala.is_finite() { escala } else { 1.0 }.clamp(0.5, 4.0)
}

impl PantallaSalida {
    /// Prepara el fundido a negro con el emblema de BookOS.
    pub fn nueva(motivo: MotivoSalida, escala: f64) -> Self {
        let escala = normalizar_escala(escala);
        let logo_lado = (f64::from(LOGO_SALIDA_LOGICO) * escala).round().max(16.0) as i32;
        let logo = rasterizar_logo(logo_lado as u32).map(|pixmap| {
            MemoryRenderBuffer::from_slice(
                pixmap.data(),
                Fourcc::Abgr8888,
                (logo_lado, logo_lado),
                1,
                Transform::Normal,
                None,
            )
        });
        Self {
            inicio: Instant::now(),
            motivo,
            ejecutado: false,
            escala,
            logo,
            logo_fisico: (logo_lado, logo_lado),
            fondo_id: Id::new(),
        }
    }

    /// ¿Sigue animando la transición hacia negro antes de lanzar la acción?
    pub fn animando(&self) -> bool {
        self.animando_en(Instant::now(), bookos_shell::tema::efectos_reducidos())
    }

    fn animando_en(&self, ahora: Instant, reducidos: bool) -> bool {
        !self.ejecutado
            && !reducidos
            && ahora.saturating_duration_since(self.inicio)
                < DURACION_SALIDA_PANTALLA + PAUSA_SALIDA_PANTALLA
    }

    /// Devuelve la acción una única vez cuando ya se ha cubierto la pantalla de negro.
    pub fn tomar_accion_en(&mut self, ahora: Instant) -> Option<MotivoSalida> {
        if self.ejecutado {
            return None;
        }
        let listo = bookos_shell::tema::efectos_reducidos()
            || ahora.saturating_duration_since(self.inicio)
                >= DURACION_SALIDA_PANTALLA + PAUSA_SALIDA_PANTALLA;
        if listo {
            self.ejecutado = true;
            Some(self.motivo)
        } else {
            None
        }
    }

    fn opacidades_en(&self, ahora: Instant, reducidos: bool) -> (f32, f32) {
        if reducidos {
            return (1.0, 1.0);
        }
        let t = bookos_shell::tema::fraccion(
            ahora.saturating_duration_since(self.inicio),
            DURACION_SALIDA_PANTALLA,
        );
        let alfa_fondo = bookos_shell::tema::C_ENTRADA.eval(t).clamp(0.0, 1.0);
        let t_logo = ((t - 0.22) / 0.78).clamp(0.0, 1.0);
        let alfa_logo = bookos_shell::tema::C_ENTRADA.eval(t_logo).clamp(0.0, 1.0);
        (alfa_fondo, alfa_logo)
    }

    /// Devuelve los elementos de salida ordenados de delante hacia atrás.
    pub fn elementos(
        &self,
        renderer: &mut GlesRenderer,
        origen_logico: Point<i32, Logical>,
        tamano_fisico: (i32, i32),
        escala: f64,
        ahora: Instant,
    ) -> Vec<OverlayElement> {
        let (alfa_fondo, alfa_logo) =
            self.opacidades_en(ahora, bookos_shell::tema::efectos_reducidos());
        if alfa_fondo <= 0.002 {
            return Vec::new();
        }
        let origen_fisico: Point<i32, Physical> = origen_logico
            .to_f64()
            .to_physical_precise_round(escala);
        let mut salida = Vec::with_capacity(2);
        if alfa_logo > 0.005
            && let Some(logo) = self.logo.as_ref()
        {
            let cx = f64::from(origen_fisico.x) + f64::from(tamano_fisico.0) * 0.5;
            let cy = f64::from(origen_fisico.y) + f64::from(tamano_fisico.1) * 0.5;
            let logo_w = f64::from(LOGO_SALIDA_LOGICO) * self.escala;
            let logo_x = (cx - logo_w * 0.5).round();
            let logo_y = (cy - logo_w * 0.5).round();
            if let Ok(el_logo) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (logo_x, logo_y),
                logo,
                Some(alfa_logo),
                Some(Rectangle::from_size(
                    (f64::from(self.logo_fisico.0), f64::from(self.logo_fisico.1)).into(),
                )),
                Some(
                    (
                        (f64::from(LOGO_SALIDA_LOGICO) * self.escala / escala)
                            .round()
                            .max(1.0) as i32,
                        (f64::from(LOGO_SALIDA_LOGICO) * self.escala / escala)
                            .round()
                            .max(1.0) as i32,
                    )
                        .into(),
                ),
                Kind::Unspecified,
            ) {
                salida.push(OverlayElement::Memory(el_logo));
            }
        }
        salida.push(OverlayElement::Color(SolidColorRenderElement::new(
            self.fondo_id.clone(),
            Rectangle::new(origen_fisico, tamano_fisico.into()),
            0,
            [0.0, 0.0, 0.0, alfa_fondo],
            Kind::Unspecified,
        )));
        salida
    }
}

/// Inicia la salida suave si hay sesión gráfica activa, o ejecuta la orden al instante.
pub fn solicitar_salida(state: &mut crate::state::BookosComp, motivo: MotivoSalida) {
    if state.pantalla_salida.is_some() {
        return;
    }
    let escala = state
        .space
        .outputs()
        .next()
        .map(|o| o.current_scale().fractional_scale())
        .or(state.escala_forzada);
    if bookos_shell::tema::efectos_reducidos() || state.modo.kiosko() || escala.is_none() {
        ejecutar_salida(state, motivo);
        return;
    }
    if let Some(shell) = state.shell.as_mut() {
        shell.cerrar_emergente();
    }
    state.pantalla_salida = Some(PantallaSalida::nueva(motivo, escala.unwrap_or(1.0)));
    state.needs_redraw = true;
}

/// Ejecuta la orden de salida real tras completar el fundido a negro.
pub fn ejecutar_salida(state: &mut crate::state::BookosComp, motivo: MotivoSalida) {
    match motivo {
        MotivoSalida::CerrarSesion => state.loop_signal.stop(),
        MotivoSalida::Reiniciar => crate::keybinds::lanzar(state, "systemctl reboot"),
        MotivoSalida::Apagar => crate::keybinds::lanzar(state, "systemctl poweroff"),
    }
}

#[derive(Debug, Clone, Copy)]
struct EstadoCarga {
    progreso: f32,
    alfa_contenido: f32,
    /// El negro, delante de todo.
    alfa_fondo: f32,
    /// El fondo difuminado, detrás del negro y delante del escritorio.
    alfa_imagen: f32,
    terminado: bool,
}

/// El fondo de la sesión anterior, reducido a 1/16 y suavizado: ampliado con
/// filtro lineal ya se ve difuminado, y pesa ~80 KB en vez de los 20 MB del
/// fondo entero, que todavía no está decodificado en el primer fotograma.
struct FondoArranque {
    buffer: MemoryRenderBuffer,
    tam: (i32, i32),
    original: (i32, i32),
    encaje: bookos_shell::EncajeFondo,
}

const MAGIA_FONDO: &[u8; 4] = b"BKA1";

fn ruta_fondo() -> Option<std::path::PathBuf> {
    let cache = match std::env::var_os("XDG_CACHE_HOME") {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::PathBuf::from(std::env::var_os("HOME")?).join(".cache"),
    };
    Some(cache.join("bookos/arranque-fondo"))
}

/// Guarda el fondo para el próximo inicio de sesión, en un hilo aparte.
///
/// `reducido` es el fondo a 1/8 que ya prepara el cristal; aquí se suaviza
/// a 1/16. Solo en la sesión real: anidado, con un `panel.conf` de prueba,
/// pisaría el de verdad.
// añadido en la 0.2.4
pub fn guardar_fondo(reducido: Vec<u8>, tam_reducido: (i32, i32), original: (i32, i32)) {
    if !crate::publicar::activa() {
        return;
    }
    let Some(ruta) = ruta_fondo() else { return };
    let lanzado = std::thread::Builder::new()
        .name("bookos-fondo-arranque".into())
        .spawn(move || {
            let (suave, tam) = crate::desenfoque::suavizar_para_pantalla(&reducido, tam_reducido);
            let datos = serializar_fondo(&suave, tam, original);
            let temporal = ruta.with_extension("parcial");
            let escrito = ruta
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&temporal, &datos))
                .and_then(|()| std::fs::rename(&temporal, &ruta));
            if let Err(error) = escrito {
                tracing::debug!(?ruta, "fondo de arranque sin guardar: {error}");
            }
        });
    if let Err(error) = lanzado {
        tracing::warn!("no se pudo lanzar el guardado del fondo de arranque: {error}");
    }
}

fn serializar_fondo(rgba: &[u8], tam: (i32, i32), original: (i32, i32)) -> Vec<u8> {
    let mut datos = Vec::with_capacity(20 + rgba.len());
    datos.extend_from_slice(MAGIA_FONDO);
    for n in [tam.0, tam.1, original.0, original.1] {
        datos.extend_from_slice(&(n as u32).to_le_bytes());
    }
    datos.extend_from_slice(rgba);
    datos
}

/// Píxeles, su tamaño y el del fondo original, que hace falta para encajarlo.
type FondoGuardado = (Vec<u8>, (i32, i32), (i32, i32));

fn leer_fondo() -> Option<FondoGuardado> {
    parsear_fondo(&std::fs::read(ruta_fondo()?).ok()?)
}

/// `None` si no es un fondo guardado entero: un fichero a medias o de otra
/// versión se ignora y se enseña el emblema.
fn parsear_fondo(datos: &[u8]) -> Option<FondoGuardado> {
    let (cabecera, pixeles) = datos.split_at_checked(20)?;
    if &cabecera[..4] != MAGIA_FONDO {
        return None;
    }
    let n = |i: usize| {
        u32::from_le_bytes(
            cabecera[4 + i * 4..8 + i * 4]
                .try_into()
                .expect("cuatro bytes"),
        ) as i32
    };
    let (tam, original) = ((n(0), n(1)), (n(2), n(3)));
    (tam.0 > 0
        && tam.1 > 0
        && original.0 > 0
        && original.1 > 0
        && pixeles.len() == (tam.0 * tam.1 * 4) as usize)
        .then(|| (pixeles.to_vec(), tam, original))
}

/// Estado visual de la pantalla de carga hasta que el escritorio está listo.
pub struct PantallaCarga {
    inicio: Instant,
    listo_en: Option<(Instant, f32)>,
    escala: f64,
    logo: MemoryRenderBuffer,
    logo_fisico: (i32, i32),
    barra: MemoryRenderBuffer,
    barra_fisico: (i32, i32),
    ultimo_relleno_px: i32,
    fondo_id: Id,
    imagen: Option<FondoArranque>,
}

impl PantallaCarga {
    /// Prepara el emblema de BookOS y la barra de progreso a la escala de la salida.
    pub fn nuevo(escala: f64) -> Option<Self> {
        let escala = normalizar_escala(escala);
        let logo_lado = (f64::from(LOGO_LOGICO) * escala).round().max(16.0) as i32;
        let logo_pixmap = rasterizar_logo(logo_lado as u32)?;
        let logo = MemoryRenderBuffer::from_slice(
            logo_pixmap.data(),
            Fourcc::Abgr8888,
            (logo_lado, logo_lado),
            1,
            Transform::Normal,
            None,
        );
        let barra_w = (f64::from(BARRA_ANCHO) * escala).round().max(32.0) as i32;
        let barra_h = (f64::from(BARRA_ALTO) * escala).round().max(3.0) as i32;
        let (barra, ultimo_relleno_px) = rasterizar_barra(barra_w, barra_h, PROGRESO_INICIAL)?;
        Some(Self {
            inicio: Instant::now(),
            listo_en: None,
            escala,
            logo,
            logo_fisico: (logo_lado, logo_lado),
            barra,
            barra_fisico: (barra_w, barra_h),
            ultimo_relleno_px,
            fondo_id: Id::new(),
            imagen: None,
        })
    }

    /// Usa el fondo guardado por la sesión anterior, si lo hay, en lugar del
    /// emblema con la barra.
    // añadido en la 0.2.4
    pub fn usar_fondo_guardado(&mut self, encaje: bookos_shell::EncajeFondo) {
        self.imagen = leer_fondo().map(|(rgba, tam, original)| FondoArranque {
            buffer: MemoryRenderBuffer::from_slice(
                &rgba,
                Fourcc::Abgr8888,
                tam,
                1,
                Transform::Normal,
                None,
            ),
            tam,
            original,
            encaje,
        });
    }

    /// ¿Termina abriéndose al fondo, con el panel y el dock entrando?
    // añadido en la 0.2.4
    pub fn con_fondo(&self) -> bool {
        self.imagen.is_some()
    }

    /// Marca el fin de la inicialización del compositor para completar la barra
    /// y disolver hacia el escritorio.
    pub fn marcar_listo(&mut self) {
        self.marcar_listo_en(Instant::now());
    }

    fn marcar_listo_en(&mut self, ahora: Instant) {
        if self.listo_en.is_none() {
            let p = self.estado_en(ahora, false).progreso;
            self.listo_en = Some((ahora, p));
        }
    }

    /// ¿Ha concluido por completo la carga y su fundido de salida?
    pub fn terminado(&self) -> bool {
        self.terminado_en(Instant::now())
    }

    pub fn terminado_en(&self, ahora: Instant) -> bool {
        self.estado_en(ahora, bookos_shell::tema::efectos_reducidos())
            .terminado
    }

    fn estado_en(&self, ahora: Instant, reducidos: bool) -> EstadoCarga {
        if self.imagen.is_some() {
            return self.estado_con_fondo_en(ahora, reducidos);
        }
        match self.listo_en {
            None => {
                let t = bookos_shell::tema::fraccion(
                    ahora.saturating_duration_since(self.inicio),
                    DURACION_ESPERA,
                );
                let progreso = if reducidos {
                    PROGRESO_REDUCIDO
                } else {
                    PROGRESO_INICIAL
                        + (PROGRESO_ESPERA_MAX - PROGRESO_INICIAL) * bookos_shell::tema::C_ENTRADA.eval(t)
                };
                EstadoCarga {
                    progreso,
                    alfa_contenido: 1.0,
                    alfa_fondo: 1.0,
                    alfa_imagen: 0.0,
                    terminado: false,
                }
            }
            Some((desde, base)) => {
                if reducidos {
                    return EstadoCarga {
                        progreso: 1.0,
                        alfa_contenido: 0.0,
                        alfa_fondo: 0.0,
                        alfa_imagen: 0.0,
                        terminado: true,
                    };
                }
                let transcurrido = ahora.saturating_duration_since(desde);
                if transcurrido < DURACION_LLENADO {
                    let t = bookos_shell::tema::fraccion(transcurrido, DURACION_LLENADO);
                    let progreso = base + (1.0 - base) * bookos_shell::tema::C_ENTRADA.eval(t);
                    EstadoCarga {
                        progreso,
                        alfa_contenido: 1.0,
                        alfa_fondo: 1.0,
                        alfa_imagen: 0.0,
                        terminado: false,
                    }
                } else if transcurrido < DURACION_LLENADO + PAUSA_COMPLETO {
                    EstadoCarga {
                        progreso: 1.0,
                        alfa_contenido: 1.0,
                        alfa_fondo: 1.0,
                        alfa_imagen: 0.0,
                        terminado: false,
                    }
                } else {
                    let salida = transcurrido - (DURACION_LLENADO + PAUSA_COMPLETO);
                    let t = bookos_shell::tema::fraccion(salida, DURACION_SALIDA);
                    if t >= 1.0 {
                        EstadoCarga {
                            progreso: 1.0,
                            alfa_contenido: 0.0,
                            alfa_fondo: 0.0,
                            alfa_imagen: 0.0,
                            terminado: true,
                        }
                    } else {
                        let alfa = (1.0 - bookos_shell::tema::C_ENTRADA.eval(t)).clamp(0.0, 1.0);
                        EstadoCarga {
                            progreso: 1.0,
                            alfa_contenido: alfa,
                            alfa_fondo: alfa,
                            alfa_imagen: 0.0,
                            terminado: false,
                        }
                    }
                }
            }
        }
    }

    /// Negro hasta «listo»; luego el negro se abre al fondo difuminado y este
    /// se funde, ya enfocado, en el escritorio.
    fn estado_con_fondo_en(&self, ahora: Instant, reducidos: bool) -> EstadoCarga {
        let negro = EstadoCarga {
            progreso: 0.0,
            alfa_contenido: 0.0,
            alfa_fondo: 1.0,
            alfa_imagen: 0.0,
            terminado: false,
        };
        let Some((desde, _)) = self.listo_en else {
            return negro;
        };
        if reducidos {
            return EstadoCarga {
                alfa_fondo: 0.0,
                terminado: true,
                ..negro
            };
        }
        let t = ahora.saturating_duration_since(desde);
        let curva = |t, d| bookos_shell::tema::C_ENTRADA.eval(bookos_shell::tema::fraccion(t, d));
        EstadoCarga {
            alfa_fondo: 1.0 - curva(t, bookos_shell::tema::D_PAGINA),
            alfa_imagen: 1.0 - curva(t.saturating_sub(RETRASO_ENFOQUE), DURACION_ENFOQUE),
            terminado: t >= RETRASO_ENFOQUE + DURACION_ENFOQUE,
            ..negro
        }
    }

    /// Devuelve los elementos de la pantalla de carga ordenados de delante hacia atrás.
    pub fn elementos(
        &mut self,
        renderer: &mut GlesRenderer,
        origen_logico: Point<i32, Logical>,
        tamano_fisico: (i32, i32),
        escala: f64,
        ahora: Instant,
    ) -> Vec<OverlayElement> {
        let estado = self.estado_en(ahora, bookos_shell::tema::efectos_reducidos());
        if estado.terminado || (estado.alfa_fondo <= 0.002 && estado.alfa_imagen <= 0.002) {
            return Vec::new();
        }
        if let Some(imagen) = &self.imagen {
            let origen_fisico: Point<i32, Physical> =
                origen_logico.to_f64().to_physical_precise_round(escala);
            let mut salida = Vec::with_capacity(2);
            if estado.alfa_fondo > 0.002 {
                salida.push(OverlayElement::Color(SolidColorRenderElement::new(
                    self.fondo_id.clone(),
                    Rectangle::new(origen_fisico, tamano_fisico.into()),
                    0,
                    [0.0, 0.0, 0.0, estado.alfa_fondo],
                    Kind::Unspecified,
                )));
            }
            // Las bandas que deje un encaje que no llena la pantalla quedan
            // en el negro de debajo, como en el escritorio.
            let encuadre =
                crate::fondo::Encuadre::calcular(imagen.encaje, imagen.original, tamano_fisico);
            let (i, p) = (encuadre.imagen, encuadre.pantalla);
            let (tw, th) = (f64::from(imagen.tam.0), f64::from(imagen.tam.1));
            let (pw, ph) = (f64::from(tamano_fisico.0), f64::from(tamano_fisico.1));
            if estado.alfa_imagen > 0.002
                && let Ok(el) = MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    (
                        f64::from(origen_fisico.x) + (p.x * pw).round(),
                        f64::from(origen_fisico.y) + (p.y * ph).round(),
                    ),
                    &imagen.buffer,
                    Some(estado.alfa_imagen),
                    Some(Rectangle::new(
                        (i.x * tw, i.y * th).into(),
                        (i.w * tw, i.h * th).into(),
                    )),
                    Some(
                        (
                            (p.w * pw / escala).round().max(1.0) as i32,
                            (p.h * ph / escala).round().max(1.0) as i32,
                        )
                            .into(),
                    ),
                    Kind::Unspecified,
                )
            {
                salida.push(OverlayElement::Memory(el));
            }
            return salida;
        }
        let relleno_px = (f32::from(self.barra_fisico.0 as i16) * estado.progreso)
            .round()
            .clamp(self.barra_fisico.1 as f32, self.barra_fisico.0 as f32) as i32;
        if relleno_px != self.ultimo_relleno_px
            && let Some((nueva, px)) =
                rasterizar_barra(self.barra_fisico.0, self.barra_fisico.1, estado.progreso)
        {
            self.barra = nueva;
            self.ultimo_relleno_px = px;
        }

        let origen_fisico: Point<i32, Physical> = origen_logico
            .to_f64()
            .to_physical_precise_round(escala);
        let cx = f64::from(origen_fisico.x) + f64::from(tamano_fisico.0) * 0.5;
        let cy = f64::from(origen_fisico.y) + f64::from(tamano_fisico.1) * 0.5;

        let logo_w = f64::from(LOGO_LOGICO) * self.escala;
        let barra_w = f64::from(BARRA_ANCHO) * self.escala;
        let alto_total = f64::from(LOGO_LOGICO + SEPARACION + BARRA_ALTO) * self.escala;
        let logo_x = (cx - logo_w * 0.5).round();
        let logo_y = (cy - alto_total * 0.5 - f64::from(DESFASE_Y) * self.escala).round();
        let barra_x = (cx - barra_w * 0.5).round();
        let barra_y = (logo_y + f64::from(LOGO_LOGICO + SEPARACION) * self.escala).round();

        let mut salida = Vec::with_capacity(3);
        if estado.alfa_contenido > 0.005 {
            if let Ok(el_barra) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (barra_x, barra_y),
                &self.barra,
                Some(estado.alfa_contenido),
                Some(Rectangle::from_size(
                    (f64::from(self.barra_fisico.0), f64::from(self.barra_fisico.1)).into(),
                )),
                Some(
                    (
                        (f64::from(BARRA_ANCHO) * self.escala / escala).round().max(1.0) as i32,
                        (f64::from(BARRA_ALTO) * self.escala / escala).round().max(1.0) as i32,
                    )
                        .into(),
                ),
                Kind::Unspecified,
            ) {
                salida.push(OverlayElement::Memory(el_barra));
            }
            if let Ok(el_logo) = MemoryRenderBufferRenderElement::from_buffer(
                renderer,
                (logo_x, logo_y),
                &self.logo,
                Some(estado.alfa_contenido),
                Some(Rectangle::from_size(
                    (f64::from(self.logo_fisico.0), f64::from(self.logo_fisico.1)).into(),
                )),
                Some(
                    (
                        (f64::from(LOGO_LOGICO) * self.escala / escala).round().max(1.0) as i32,
                        (f64::from(LOGO_LOGICO) * self.escala / escala).round().max(1.0) as i32,
                    )
                        .into(),
                ),
                Kind::Unspecified,
            ) {
                salida.push(OverlayElement::Memory(el_logo));
            }
        }
        salida.push(OverlayElement::Color(SolidColorRenderElement::new(
            self.fondo_id.clone(),
            Rectangle::new(origen_fisico, tamano_fisico.into()),
            0,
            [0.0, 0.0, 0.0, estado.alfa_fondo],
            Kind::Unspecified,
        )));
        salida
    }
}

fn rasterizar_logo(lado_px: u32) -> Option<Pixmap> {
    let (circulo, onda) = bookos_shell::marca::Canal::leer().colores();
    let svg = include_str!("../../bookos-shell/assets/bookos.svg")
        .replace("#A4BBFE", circulo)
        .replace("#7E9FFF", onda);
    let arbol = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(lado_px, lado_px)?;
    let tam = arbol.size();
    let esc = (lado_px as f32 / tam.width().max(1.0)).min(lado_px as f32 / tam.height().max(1.0));
    resvg::render(
        &arbol,
        SkiaTransform::from_scale(esc, esc),
        &mut pixmap.as_mut(),
    );
    Some(pixmap)
}

fn construir_pildora(x: f32, y: f32, w: f32, h: f32) -> Option<Path> {
    let r = (h * 0.5).min(w * 0.5);
    let k = r * 0.552_284_8;
    let x1 = x + w;
    let y1 = y + h;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x1 - r, y);
    pb.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x + r, y1);
    pb.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

fn rasterizar_barra(w: i32, h: i32, progreso: f32) -> Option<(MemoryRenderBuffer, i32)> {
    let mut pixmap = Pixmap::new(w as u32, h as u32)?;
    let fw = w as f32;
    let fh = h as f32;
    if let Some(pista) = construir_pildora(0.0, 0.0, fw, fh) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(PISTA[0], PISTA[1], PISTA[2], PISTA[3]));
        paint.anti_alias = true;
        pixmap.fill_path(&pista, &paint, FillRule::Winding, SkiaTransform::identity(), None);
    }
    let relleno_px = (fw * progreso.clamp(0.0, 1.0)).round().clamp(fh, fw);
    if let Some(relleno) = construir_pildora(0.0, 0.0, relleno_px, fh) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(RELLENO[0], RELLENO[1], RELLENO[2], RELLENO[3]));
        paint.anti_alias = true;
        pixmap.fill_path(&relleno, &paint, FillRule::Winding, SkiaTransform::identity(), None);
    }
    let buffer = MemoryRenderBuffer::from_slice(
        pixmap.data(),
        Fourcc::Abgr8888,
        (w, h),
        1,
        Transform::Normal,
        None,
    );
    Some((buffer, relleno_px as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_logo_y_la_barra_se_rasterizan_sin_error() {
        let pixmap = rasterizar_logo(182).expect("debe rasterizar el logo de BookOS");
        assert!(pixmap.pixels().iter().any(|p| p.alpha() > 200));

        let carga = PantallaCarga::nuevo(1.75).expect("debe construir la pantalla de carga HiDPI");
        assert_eq!(carga.logo_fisico, (182, 182));
        assert_eq!(carga.barra_fisico, (350, 9));
    }

    #[test]
    fn la_carga_avanza_y_termina_tras_marcar_listo() {
        let mut carga = PantallaCarga::nuevo(1.0).unwrap();
        let t0 = carga.inicio;
        let e0 = carga.estado_en(t0, false);
        assert!((e0.progreso - PROGRESO_INICIAL).abs() < 0.01);
        assert_eq!(e0.alfa_fondo, 1.0);
        assert!(!e0.terminado);

        let t_espera = t0 + DURACION_ESPERA;
        let e_espera = carga.estado_en(t_espera, false);
        assert!(e_espera.progreso <= PROGRESO_ESPERA_MAX + 0.001);
        assert!(e_espera.progreso > PROGRESO_INICIAL);

        carga.marcar_listo_en(t_espera);
        let e_completo = carga.estado_en(t_espera + DURACION_LLENADO, false);
        assert!((e_completo.progreso - 1.0).abs() < 0.001);
        assert_eq!(e_completo.alfa_fondo, 1.0);

        let t_mitad_salida = t_espera + DURACION_LLENADO + PAUSA_COMPLETO + DURACION_SALIDA / 2;
        let e_salida = carga.estado_en(t_mitad_salida, false);
        assert!(e_salida.alfa_fondo > 0.0 && e_salida.alfa_fondo < 1.0);
        assert!(!e_salida.terminado);

        let t_fin = t_espera + DURACION_LLENADO + PAUSA_COMPLETO + DURACION_SALIDA + Duration::from_millis(5);
        assert!(carga.estado_en(t_fin, false).terminado);
    }

    fn con_fondo(carga: &mut PantallaCarga) {
        let rgba = [30u8, 60, 90, 255].repeat(4 * 2);
        carga.imagen = Some(FondoArranque {
            buffer: MemoryRenderBuffer::from_slice(
                &rgba,
                Fourcc::Abgr8888,
                (4, 2),
                1,
                Transform::Normal,
                None,
            ),
            tam: (4, 2),
            original: (64, 32),
            encaje: bookos_shell::EncajeFondo::Rellenar,
        });
    }

    // añadido en la 0.2.4
    #[test]
    fn con_fondo_espera_en_negro_y_se_abre_al_fondo_y_al_escritorio() {
        let mut carga = PantallaCarga::nuevo(1.0).expect("pantalla de carga");
        con_fondo(&mut carga);
        let t0 = carga.inicio + Duration::from_secs(2);
        let espera = carga.estado_en(t0, false);
        assert_eq!(
            (espera.alfa_fondo, espera.alfa_imagen),
            (1.0, 0.0),
            "negro mientras carga"
        );
        assert!(!espera.terminado);

        carga.marcar_listo_en(t0);
        let abierto = carga.estado_en(t0 + bookos_shell::tema::D_PAGINA, false);
        assert_eq!(abierto.alfa_fondo, 0.0, "el negro ya se abrió");
        assert!(
            abierto.alfa_imagen > 0.0 && abierto.alfa_imagen < 1.0,
            "el fondo se va enfocando"
        );
        assert!(!abierto.terminado);
        let fin = carga.estado_en(t0 + RETRASO_ENFOQUE + DURACION_ENFOQUE, false);
        assert!(fin.terminado && fin.alfa_imagen == 0.0);
        assert!(
            carga.estado_en(t0, true).terminado,
            "con efectos reducidos, corte"
        );
    }

    // añadido en la 0.2.4
    #[test]
    fn el_fondo_guardado_se_lee_entero_o_no_se_usa() {
        let rgba = vec![7u8; 3 * 2 * 4];
        let datos = serializar_fondo(&rgba, (3, 2), (2880, 1800));
        assert_eq!(parsear_fondo(&datos), Some((rgba, (3, 2), (2880, 1800))));
        assert_eq!(parsear_fondo(&datos[..datos.len() - 1]), None, "a medias");
        let mut otra = datos.clone();
        otra[3] = b'0';
        assert_eq!(parsear_fondo(&otra), None, "de otra versión");
    }

    /// Pinta en GPU, sin pantalla, la apertura al fondo sobre un escritorio
    /// de pega (el fondo nítido con un panel y un dock lisos) y vuelca un PPM
    /// cada 40 ms a `BOOKOS_ARRANQUE_MUESTRAS`. El fondo sale de
    /// `BOOKOS_ARRANQUE_FONDO`. El panel y el dock de verdad, con su entrada,
    /// los mueve el shell y no salen aquí.
    // añadido en la 0.2.4
    #[test]
    #[ignore = "requiere EGL, BOOKOS_ARRANQUE_FONDO y BOOKOS_ARRANQUE_MUESTRAS"]
    fn vuelca_la_apertura_al_fondo() -> anyhow::Result<()> {
        use smithay::backend::egl::{EGLContext, EGLDevice, EGLDisplay};
        use smithay::backend::renderer::element::{Element, RenderElement};
        use smithay::backend::renderer::gles::GlesTexture;
        use smithay::backend::renderer::{Bind, ExportMem, Frame, Offscreen, Renderer};

        let ruta =
            std::path::PathBuf::from(std::env::var_os("BOOKOS_ARRANQUE_FONDO").expect("fondo"));
        let carpeta = std::path::PathBuf::from(
            std::env::var_os("BOOKOS_ARRANQUE_MUESTRAS").expect("carpeta"),
        );
        let dispositivo = EGLDevice::enumerate()?
            .next()
            .ok_or_else(|| anyhow::anyhow!("no hay dispositivo EGL"))?;
        // El contexto se crea y utiliza solo en este hilo.
        let display = unsafe { EGLDisplay::new(dispositivo)? };
        let mut renderer = unsafe { GlesRenderer::new(EGLContext::new(&display)?)? };
        let (ancho, alto) = (1440, 900);
        let (rgba, fw, fh) = crate::fondo::decodificar_estatico(&ruta).expect("fondo legible");
        let original = (fw as i32, fh as i32);
        let (reducido, tam_reducido) = crate::desenfoque::reducir_rgba(&rgba, original);
        let (suave, tam) = crate::desenfoque::suavizar_para_pantalla(&reducido, tam_reducido);
        let mut carga = PantallaCarga::nuevo(1.0).expect("pantalla de carga");
        carga.imagen = Some(FondoArranque {
            buffer: MemoryRenderBuffer::from_slice(
                &suave,
                Fourcc::Abgr8888,
                tam,
                1,
                Transform::Normal,
                None,
            ),
            tam,
            original,
            encaje: bookos_shell::EncajeFondo::Rellenar,
        });
        let nitido = MemoryRenderBuffer::from_slice(
            &rgba,
            Fourcc::Abgr8888,
            original,
            1,
            Transform::Normal,
            None,
        );
        let encuadre = crate::fondo::Encuadre::calcular(
            bookos_shell::EncajeFondo::Rellenar,
            original,
            (ancho, alto),
        );
        let i = encuadre.imagen;
        let (ow, oh) = (f64::from(original.0), f64::from(original.1));
        let escritorio = |renderer: &mut GlesRenderer| -> anyhow::Result<Vec<OverlayElement>> {
            Ok(vec![
                OverlayElement::Color(SolidColorRenderElement::new(
                    Id::new(),
                    Rectangle::new((560, 830).into(), (320, 56).into()),
                    0,
                    [0.12, 0.12, 0.13, 0.85],
                    Kind::Unspecified,
                )),
                OverlayElement::Color(SolidColorRenderElement::new(
                    Id::new(),
                    Rectangle::from_size((ancho, 30).into()),
                    0,
                    [0.08, 0.08, 0.09, 0.7],
                    Kind::Unspecified,
                )),
                OverlayElement::Memory(MemoryRenderBufferRenderElement::from_buffer(
                    renderer,
                    (0.0, 0.0),
                    &nitido,
                    None,
                    Some(Rectangle::new(
                        (i.x * ow, i.y * oh).into(),
                        (i.w * ow, i.h * oh).into(),
                    )),
                    Some((ancho, alto).into()),
                    Kind::Unspecified,
                )?),
            ])
        };
        let mut destino: GlesTexture =
            renderer.create_buffer(Fourcc::Abgr8888, (ancho, alto).into())?;
        let t0 = Instant::now();
        carga.marcar_listo_en(t0);
        let total = RETRASO_ENFOQUE + DURACION_ENFOQUE;
        for k in 0..=(total.as_millis() / 40 + 1) as u32 {
            let ahora = t0 + Duration::from_millis(u64::from(k) * 40);
            let mut elementos =
                carga.elementos(&mut renderer, (0, 0).into(), (ancho, alto), 1.0, ahora);
            elementos.extend(escritorio(&mut renderer)?);
            {
                let mut fb = renderer.bind(&mut destino)?;
                let mut frame =
                    renderer.render(&mut fb, (ancho, alto).into(), Transform::Normal)?;
                let todo = Rectangle::from_size((ancho, alto).into());
                frame.clear([0.0, 0.0, 0.0, 1.0].into(), &[todo])?;
                for e in elementos.iter().rev() {
                    let dst = e.geometry(1.0.into());
                    e.draw(
                        &mut frame,
                        e.src(),
                        dst,
                        &[Rectangle::from_size(dst.size)],
                        &[],
                    )?;
                }
                frame.finish()?.wait()?;
            }
            let copia = renderer.copy_texture(
                &destino,
                Rectangle::from_size((ancho, alto).into()),
                Fourcc::Abgr8888,
            )?;
            let mut ppm = format!("P6\n{ancho} {alto}\n255\n").into_bytes();
            ppm.extend(
                renderer
                    .map_texture(&copia)?
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| [p[0], p[1], p[2]]),
            );
            std::fs::write(carpeta.join(format!("arranque-{:04}.ppm", k * 40)), ppm)?;
        }
        Ok(())
    }

    #[test]
    fn efectos_reducidos_cierra_al_terminar_sin_fundido() {
        let mut carga = PantallaCarga::nuevo(1.0).unwrap();
        let t = carga.inicio + Duration::from_millis(120);
        assert!(!carga.estado_en(t, true).terminado);
        carga.marcar_listo_en(t);
        assert!(carga.estado_en(t, true).terminado);
    }

    #[test]
    fn la_salida_funde_a_negro_y_solo_dispara_una_vez() {
        let mut salida = PantallaSalida::nueva(MotivoSalida::CerrarSesion, 1.0);
        let t0 = salida.inicio;
        let (f0, l0) = salida.opacidades_en(t0, false);
        assert_eq!(f0, 0.0);
        assert_eq!(l0, 0.0);
        assert!(salida.tomar_accion_en(t0 + Duration::from_millis(100)).is_none());

        let t_fin = t0 + DURACION_SALIDA_PANTALLA + PAUSA_SALIDA_PANTALLA;
        let (f1, l1) = salida.opacidades_en(t_fin, false);
        assert_eq!(f1, 1.0);
        assert_eq!(l1, 1.0);
        assert_eq!(salida.tomar_accion_en(t_fin), Some(MotivoSalida::CerrarSesion));
        assert_eq!(salida.tomar_accion_en(t_fin + Duration::from_millis(20)), None);
    }

    #[test]
    fn escala_no_finita_y_efectos_reducidos_en_salida_no_animan() {
        let carga = PantallaCarga::nuevo(f64::NAN).expect("escala no finita normalizada");
        assert_eq!(carga.escala, 1.0);

        let salida = PantallaSalida::nueva(MotivoSalida::Apagar, f64::NAN);
        assert_eq!(salida.escala, 1.0);
        let t0 = salida.inicio;
        assert!(salida.animando_en(t0, false));
        assert!(!salida.animando_en(t0, true));
    }
}

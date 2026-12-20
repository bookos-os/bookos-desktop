//! Lo que el compositor guarda de cada pantalla o ventana que se está compartiendo.
//!
//! El vídeo y el aislamiento de audio salen por [`crate::pw`], que vive en otro
//! hilo. Aquí solo está la parte que el bucle de frames necesita saber: qué
//! fuente va a qué sesión, a qué ritmo como mucho, cuándo necesita un nuevo
//! fotograma y de dónde salen los `Vec` en los que se copia.
//!
//! El puntero **siempre** sale en la imagen cuando pasa por encima: en pantallas
//! porque `escena()` lo pinta como un elemento más, y en ventanas individuales
//! cuando el cursor está sobre su superficie. Por eso el portal anuncia solo el
//! modo de cursor «incrustado».
//!
//! ## El ritmo lo marca el escritorio, no un temporizador
//!
//! No hay ningún reloj que pida fotogramas. Se emite en `servir_capturas`, o
//! sea justo después del ciclo de dibujo, y solo si ha pasado el periodo del
//! ritmo negociado. En ventanas sueltas solo se compone un fotograma nuevo si la
//! ventana hizo `commit` o si el cursor entró, salió o se movió sobre ella: con
//! la app quieta no hay gasto de GPU ni copias a PipeWire.
//!
//! ## Los buffers dan la vuelta
//!
//! Un fotograma de 1080p son 8,3 MB. Asignarlo y tirarlo treinta veces por
//! segundo es medio gigabyte por segundo de trabajo del asignador para nada,
//! así que el hilo de PipeWire devuelve el `Vec` vacío cuando termina con él y
//! aquí se reutiliza.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use smithay::desktop::{Space, Window};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Buffer as BufferCoord, IsAlive, Logical, Point, Rectangle, Size};
use smithay::wayland::seat::WaylandFocus;

use crate::pw::{Emisor, Orden};

/// Qué se está compartiendo en una sesión de PipeWire.
#[derive(Clone)]
pub enum ObjetivoEmision {
    Pantalla(Output),
    Ventana { window: Window, output: Output },
}

/// Una pantalla o ventana compartida.
pub struct Emision {
    /// El identificador de la sesión del portal. Es el que conoce el hilo.
    pub sesion: u32,
    pub ruta: zbus::zvariant::OwnedObjectPath,
    pub app: String,
    pub app_id: String,
    pub objetivo: ObjetivoEmision,
    /// El último tamaño negociado con PipeWire. En pantallas si cambia de modo
    /// se corta; en ventanas se actualiza al vuelo mediante `Orden::Marco`.
    pub tamano: Size<i32, BufferCoord>,
    pub periodo: Duration,
    pub ultimo: Instant,
    /// En ventanas individuales: si hubo un commit o cambio de cursor desde la
    /// última captura.
    pub sucia: bool,
    pub ultimo_cursor_rel: Option<Point<i32, Logical>>,
}

/// Todas las emisiones vivas más el hilo que las sirve.
pub struct Emisiones {
    emisor: Option<Emisor>,
    /// Por donde vuelven los `Vec` que el hilo ya ha vaciado.
    reciclado: Option<mpsc::Receiver<(u32, Vec<u8>)>>,
    libres: Vec<Vec<u8>>,
    /// Sesiones que ya tienen un marco viajando hacia PipeWire. Esta barrera
    /// evita llenar un canal ilimitado si el consumidor se atasca.
    pendientes: HashSet<u32>,
    activas: Vec<Emision>,
    pub(crate) concesiones: HashMap<String, crate::portal::ConcesionCaptura>,
}

impl std::fmt::Debug for Emisiones {
    // 0.1.0
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Emisiones")
            .field("activas", &self.activas.len())
            .field("libres", &self.libres.len())
            .finish()
    }
}

impl Default for Emisiones {
    // 0.1.0
    fn default() -> Self {
        Self::new()
    }
}

impl Emisiones {
    /// No arranca el hilo de PipeWire: eso se hace en [`Self::hilo`] la primera
    /// vez que alguien quiere compartir. Una sesión que nunca comparte pantalla
    /// no paga una conexión a PipeWire ni un hilo.
    // 0.1.0
    pub fn new() -> Self {
        Self {
            emisor: None,
            reciclado: None,
            libres: Vec::new(),
            pendientes: HashSet::new(),
            activas: Vec::new(),
            concesiones: HashMap::new(),
        }
    }

    /// El emisor, arrancando el hilo si hacía falta.
    // 0.1.0
    pub fn hilo(&mut self) -> Option<&Emisor> {
        if self.emisor.is_none()
            && let Some((emisor, reciclado)) = crate::pw::arrancar()
        {
            self.emisor = Some(emisor);
            self.reciclado = Some(reciclado);
        }
        self.emisor.as_ref()
    }

    // 0.1.0
    pub fn anadir(&mut self, emision: Emision) {
        self.activas.push(emision);
    }

    /// Para una sesión y le dice al hilo que suelte el nodo.
    // 0.1.0
    pub fn quitar(&mut self, sesion: u32) {
        self.concesiones.retain(|_, c| c.sesion != sesion);
        self.cerrar_cliente(sesion);
    }

    pub fn cerrar_cliente(&mut self, sesion: u32) {
        self.activas.retain(|e| e.sesion != sesion);
        self.pendientes.remove(&sesion);
        if let Some(emisor) = self.emisor.as_ref() {
            emisor.enviar(Orden::Cerrar { sesion });
        }
    }

    // 0.1.0
    pub fn hay(&self) -> bool {
        !self.activas.is_empty()
    }

    pub fn activas(&self) -> &[Emision] {
        &self.activas
    }

    pub fn quitar_con_ruta(&mut self, sesion: u32) -> Option<zbus::zvariant::OwnedObjectPath> {
        let ruta = self
            .activas
            .iter()
            .find(|e| e.sesion == sesion)
            .map(|e| e.ruta.clone())?;
        self.quitar(sesion);
        Some(ruta)
    }

    /// Las emisiones de pantalla completa de esta salida a las que ya les toca fotograma.
    // 0.1.0
    pub fn tocan(&mut self, output: &Output, ahora: Instant) -> Vec<usize> {
        self.recoger();
        self.activas
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                matches!(&e.objetivo, ObjetivoEmision::Pantalla(o) if *o == *output)
                    && !self.pendientes.contains(&e.sesion)
                    && emision_lista(ahora, e.ultimo, e.periodo)
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Las emisiones de ventana individual a las que toca capturar en esta salida.
    ///
    /// Si la ventana está mapeada, se atiende en su salida actual (por si cambió de
    /// monitor). Si está minimizada o en otro escritorio, se atiende en `es_principal`.
    pub fn tocan_ventanas(
        &mut self,
        output: &Output,
        es_principal: bool,
        space: &Space<Window>,
        puntero: Point<f64, Logical>,
        ahora: Instant,
    ) -> Vec<usize> {
        self.recoger();
        let mut indices = Vec::new();
        for (i, e) in self.activas.iter_mut().enumerate() {
            let ObjetivoEmision::Ventana {
                window,
                output: salida_win,
            } = &mut e.objetivo
            else {
                continue;
            };
            if !window.alive() {
                continue;
            }
            let geo_mapeada = space.element_geometry(window);
            let pertenece_a_esta_salida = if geo_mapeada.is_some() {
                let salidas = space.outputs_for_element(window);
                if let Some(primera) = salidas.first() {
                    if !salidas.contains(&salida_win) {
                        *salida_win = (*primera).clone();
                    }
                    *salida_win == *output
                } else {
                    es_principal
                }
            } else {
                es_principal
            };
            if !pertenece_a_esta_salida
                || self.pendientes.contains(&e.sesion)
                || !emision_lista(ahora, e.ultimo, e.periodo)
            {
                continue;
            }

            let cursor_rel = cursor_relativo_a_ventana(geo_mapeada, puntero);
            if actualizar_sucia_cursor(&mut e.sucia, &mut e.ultimo_cursor_rel, cursor_rel)
                || e.sucia
            {
                indices.push(i);
            }
        }
        indices
    }

    /// Devuelve un clone de la ventana asociada a `indice`, si es una emisión de ventana.
    pub fn ventana_en(&self, indice: usize) -> Option<Window> {
        match &self.activas.get(indice)?.objetivo {
            ObjetivoEmision::Ventana { window, .. } => Some(window.clone()),
            ObjetivoEmision::Pantalla(_) => None,
        }
    }

    /// Todas las ventanas actualmente compartidas que siguen vivas.
    pub fn ventanas_activas(&self) -> Vec<Window> {
        self.activas
            .iter()
            .filter_map(|e| match &e.objetivo {
                ObjetivoEmision::Ventana { window, .. } if window.alive() => Some(window.clone()),
                _ => None,
            })
            .collect()
    }

    /// Busca si `surface` corresponde a la raíz de una ventana compartida.
    pub fn ventana_para_superficie(&self, surface: &WlSurface) -> Option<Window> {
        self.activas.iter().find_map(|e| match &e.objetivo {
            ObjetivoEmision::Ventana { window, .. }
                if window.alive() && window.wl_surface().is_some_and(|s| s.as_ref() == surface) =>
            {
                Some(window.clone())
            }
            _ => None,
        })
    }

    /// Marca como sucias las emisiones de la ventana con raíz `surface`.
    pub fn marcar_ventana_sucia(&mut self, surface: &WlSurface) {
        for e in &mut self.activas {
            if let ObjetivoEmision::Ventana { window, .. } = &e.objetivo
                && window.wl_surface().is_some_and(|s| s.as_ref() == surface)
            {
                e.sucia = true;
            }
        }
    }

    /// Marca sucias todas las emisiones de ventana (p. ej. tras commit de un popup).
    pub fn marcar_todas_ventanas_sucias(&mut self) {
        for e in &mut self.activas {
            if matches!(e.objetivo, ObjetivoEmision::Ventana { .. }) {
                e.sucia = true;
            }
        }
    }

    /// Elimina emisiones cuya ventana objetivo haya muerto y devuelve sus rutas de sesión.
    pub fn purgar_muertas(&mut self) -> Vec<zbus::zvariant::OwnedObjectPath> {
        let mut cerradas = Vec::new();
        let mut muertas = Vec::new();
        for e in &self.activas {
            if let ObjetivoEmision::Ventana { window, .. } = &e.objetivo
                && !window.alive()
            {
                muertas.push((e.sesion, e.ruta.clone()));
            }
        }
        for (sesion, ruta) in muertas {
            tracing::info!(sesion, "la ventana compartida se cerró; se detiene la emisión");
            self.quitar(sesion);
            cerradas.push(ruta);
        }
        cerradas
    }

    /// Manda un fotograma de pantalla completa ya en BGRx. `indice` sale de [`Self::tocan`].
    // 0.1.0
    pub fn emitir(
        &mut self,
        indice: usize,
        pixeles: &[u8],
        tamano: Size<i32, BufferCoord>,
        invertida: bool,
        ahora: Instant,
    ) -> Option<zbus::zvariant::OwnedObjectPath> {
        let emision = self.activas.get(indice)?;
        let sesion = emision.sesion;
        if tamano != emision.tamano {
            // La salida ha cambiado de modo por debajo. Se para en vez de
            // mandar píxeles que no cuadran con el formato negociado.
            tracing::info!(sesion, "la salida cambió de tamaño; se corta la emisión");
            let ruta = emision.ruta.clone();
            self.quitar(sesion);
            return Some(ruta);
        }

        self.enviar_pixeles(indice, pixeles, tamano, invertida, ahora);
        None
    }

    /// Manda un fotograma de ventana individual ya compuesto con `Transform::Normal`.
    /// Si cambió de tamaño, actualiza `emision.tamano` para que [`crate::pw`] renegocie.
    pub fn emitir_ventana(
        &mut self,
        indice: usize,
        pixeles: &[u8],
        tamano: Size<i32, BufferCoord>,
        ahora: Instant,
    ) {
        let Some(emision) = self.activas.get_mut(indice) else {
            return;
        };
        emision.tamano = tamano;
        emision.sucia = false;
        self.enviar_pixeles(indice, pixeles, tamano, false, ahora);
    }

    fn enviar_pixeles(
        &mut self,
        indice: usize,
        pixeles: &[u8],
        tamano: Size<i32, BufferCoord>,
        invertida: bool,
        ahora: Instant,
    ) {
        let Some(emision) = self.activas.get_mut(indice) else {
            return;
        };
        let sesion = emision.sesion;
        let Some((stride, alto, necesarios)) = marco_necesario(tamano, pixeles.len()) else {
            tracing::warn!(
                sesion,
                ?tamano,
                pixeles = pixeles.len(),
                "el readback tiene tamaño inválido o insuficientes píxeles"
            );
            return;
        };
        emision.ultimo = ahora;

        self.recoger();
        let mut datos = self.libres.pop().unwrap_or_default();
        datos.clear();
        datos.reserve(necesarios);
        if invertida {
            for fila in (0..alto).rev() {
                datos.extend_from_slice(&pixeles[fila * stride..(fila + 1) * stride]);
            }
        } else {
            datos.extend_from_slice(&pixeles[..necesarios]);
        }

        if let Some(emisor) = self.emisor.as_ref() {
            self.pendientes.insert(sesion);
            emisor.enviar(Orden::Marco {
                sesion,
                ancho: tamano.w as u32,
                alto: tamano.h as u32,
                datos,
            });
        }
    }

    /// Recupera los `Vec` que el hilo ya ha soltado.
    // 0.1.0
    fn recoger(&mut self) {
        let Some(reciclado) = self.reciclado.as_ref() else {
            return;
        };
        // Tres son los buffers que PipeWire tiene; más de eso en la reserva
        // sería memoria parada.
        while let Ok((sesion, v)) = reciclado.try_recv() {
            self.pendientes.remove(&sesion);
            if self.libres.len() < 3 {
                self.libres.push(v);
            }
        }
    }
}

pub fn escala_ventana(tamano: Size<i32, Logical>, escala: f64) -> f64 {
    // Limitar la lectura GPU a 1080p mantiene legible el contenido y deja
    // margen al codificador incluso si el escritorio usa resolución HiDPI.
    escala.min((1920.0 / f64::from(tamano.w)).min(1080.0 / f64::from(tamano.h)))
}

fn cursor_relativo_a_ventana(
    geo: Option<Rectangle<i32, Logical>>,
    puntero: Point<f64, Logical>,
) -> Option<Point<i32, Logical>> {
    let g = geo?;
    let dentro = puntero.x >= g.loc.x as f64
        && puntero.y >= g.loc.y as f64
        && puntero.x < (g.loc.x + g.size.w) as f64
        && puntero.y < (g.loc.y + g.size.h) as f64;
    dentro.then(|| {
        (
            (puntero.x - g.loc.x as f64).round() as i32,
            (puntero.y - g.loc.y as f64).round() as i32,
        )
            .into()
    })
}

fn actualizar_sucia_cursor(
    sucia: &mut bool,
    ultimo: &mut Option<Point<i32, Logical>>,
    nuevo: Option<Point<i32, Logical>>,
) -> bool {
    if *ultimo != nuevo {
        *ultimo = nuevo;
        *sucia = true;
        true
    } else {
        false
    }
}

fn emision_lista(ahora: Instant, ultimo: Instant, periodo: Duration) -> bool {
    ahora.saturating_duration_since(ultimo) >= periodo
}

fn marco_necesario(
    tamano: Size<i32, BufferCoord>,
    pixeles_len: usize,
) -> Option<(usize, usize, usize)> {
    let w = usize::try_from(tamano.w).ok().filter(|&w| w > 0)?;
    let h = usize::try_from(tamano.h).ok().filter(|&h| h > 0)?;
    let stride = w.checked_mul(4)?;
    let necesarios = stride.checked_mul(h)?;
    (pixeles_len >= necesarios).then_some((stride, h, necesarios))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_ventana_hidpi_se_compone_a_1080p_sin_deformarla() {
        assert_eq!(escala_ventana((1440, 900).into(), 2.0), 1.2);
        assert_eq!(escala_ventana((800, 600).into(), 1.0), 1.0);
    }

    #[test]
    fn marco_necesario_rechaza_dimensiones_invalidas_desbordamiento_y_bufer_corto() {
        assert_eq!(marco_necesario((0, 10).into(), 64), None);
        let mut alto_negativo: Size<i32, BufferCoord> = (10, 1).into();
        alto_negativo.h = -1;
        assert_eq!(marco_necesario(alto_negativo, 1024), None);
        assert_eq!(marco_necesario((i32::MAX, i32::MAX).into(), 1024), None);
        assert_eq!(marco_necesario((4, 4).into(), 63), None);
        assert_eq!(marco_necesario((4, 4).into(), 64), Some((16, 4, 64)));
    }

    #[test]
    fn emision_lista_resiste_reloj_no_monotono() {
        let ahora = Instant::now();
        let futuro = ahora + Duration::from_secs(5);
        assert!(!emision_lista(ahora, futuro, Duration::from_millis(16)));
        assert!(emision_lista(futuro, ahora, Duration::from_millis(16)));
    }

    #[test]
    fn cursor_relativo_marca_sucia_solo_al_entrar_mover_o_salir() {
        let geo = Some(Rectangle::new((100, 50).into(), (400, 300).into()));
        let mut sucia = false;
        let mut ultimo = None;

        // Fuera sigue fuera: no ensucia.
        assert!(!actualizar_sucia_cursor(
            &mut sucia,
            &mut ultimo,
            cursor_relativo_a_ventana(geo, (10.0, 10.0).into()),
        ));
        assert!(!sucia);

        // Entra en la ventana: ensucia.
        assert!(actualizar_sucia_cursor(
            &mut sucia,
            &mut ultimo,
            cursor_relativo_a_ventana(geo, (150.0, 80.0).into()),
        ));
        assert!(sucia);
        assert_eq!(ultimo, Some((50, 30).into()));

        sucia = false;
        // Mismo punto redondeado: no ensucia.
        assert!(!actualizar_sucia_cursor(
            &mut sucia,
            &mut ultimo,
            cursor_relativo_a_ventana(geo, (150.2, 80.1).into()),
        ));
        assert!(!sucia);

        // Se mueve dentro: ensucia.
        assert!(actualizar_sucia_cursor(
            &mut sucia,
            &mut ultimo,
            cursor_relativo_a_ventana(geo, (165.0, 90.0).into()),
        ));
        assert!(sucia);

        sucia = false;
        // Sale de la ventana: ensucia una última vez para quitar el cursor.
        assert!(actualizar_sucia_cursor(
            &mut sucia,
            &mut ultimo,
            cursor_relativo_a_ventana(geo, (50.0, 50.0).into()),
        ));
        assert!(sucia);
        assert_eq!(ultimo, None);
    }
}

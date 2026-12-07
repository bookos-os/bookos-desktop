//! El borde experimental se pinta entre el velo del contenedor y sus hijos.
//! Así no necesita leer ni modificar los píxeles de texto ya rasterizados.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use iced_core::svg::Renderer as _;
use iced_core::widget::{Operation, Tree, tree};
use iced_core::{
    Clipboard, Color, Event, Layout, Length, Padding, Rectangle, Shell, Size, Theme, Vector,
    Widget, layout, mouse, overlay, renderer,
};
use iced_tiny_skia::Renderer;

use crate::tema::{self, ComposicionCristal};
use crate::view::PanelElement;

fn activo() -> bool {
    tema::cristal()
        && matches!(
            tema::composicion_cristal(),
            ComposicionCristal::B | ComposicionCristal::C
        )
}

pub(crate) fn borde(original: Color) -> Color {
    if activo() {
        Color::TRANSPARENT
    } else {
        original
    }
}

pub(crate) fn envolver<'a>(
    contenido: PanelElement<'a>,
    padding: Padding,
    radio: iced_core::border::Radius,
    ancho: Option<f32>,
) -> PanelElement<'a> {
    if !activo() {
        return contenido;
    }
    iced_core::Element::new(Contorno {
        contenido,
        padding,
        radio,
        ancho,
        ancho_disponible: Cell::new(0.0),
    })
}

struct Contorno<'a> {
    contenido: PanelElement<'a>,
    padding: Padding,
    radio: iced_core::border::Radius,
    ancho: Option<f32>,
    ancho_disponible: Cell<f32>,
}

impl Widget<(), Theme, Renderer> for Contorno<'_> {
    fn size(&self) -> Size<Length> {
        self.contenido.as_widget().size()
    }
    fn size_hint(&self) -> Size<Length> {
        self.contenido.as_widget().size_hint()
    }
    fn tag(&self) -> tree::Tag {
        self.contenido.as_widget().tag()
    }
    fn state(&self) -> tree::State {
        self.contenido.as_widget().state()
    }
    fn children(&self) -> Vec<Tree> {
        self.contenido.as_widget().children()
    }
    fn diff(&self, tree: &mut Tree) {
        self.contenido.as_widget().diff(tree);
    }
    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.ancho_disponible
            .set(limits.max().width + self.padding.left + self.padding.right);
        self.contenido
            .as_widget_mut()
            .layout(tree, renderer, limits)
    }
    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.contenido
            .as_widget_mut()
            .operate(tree, layout, renderer, operation);
    }
    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, ()>,
        viewport: &Rectangle,
    ) {
        self.contenido.as_widget_mut().update(
            tree, event, layout, cursor, renderer, clipboard, shell, viewport,
        );
    }
    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.contenido
            .as_widget()
            .mouse_interaction(tree, layout, cursor, viewport, renderer)
    }
    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'a, (), Theme, Renderer>> {
        self.contenido
            .as_widget_mut()
            .overlay(tree, layout, renderer, viewport, translation)
    }
    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let hijo = layout.bounds();
        let ancho = self.ancho.map_or(
            hijo.width + self.padding.left + self.padding.right,
            |ancho| ancho.min(self.ancho_disponible.get()),
        );
        let bounds = Rectangle {
            x: hijo.x - self.padding.left,
            y: hijo.y - self.padding.top,
            width: ancho,
            height: hijo.height + self.padding.top + self.padding.bottom,
        };
        // El padre ya ha pintado el velo. Los hijos se dibujan después, incluso
        // cuando un control llega al canto: la óptica nunca lo sobreimprime.
        for (trozo, handle) in imagen(
            bounds.size(),
            self.radio,
            tema::cristal_borde(),
            tema::composicion_cristal(),
        )
        .iter()
        {
            let destino = Rectangle {
                x: bounds.x + trozo.x,
                y: bounds.y + trozo.y,
                ..*trozo
            };
            renderer.draw_svg(iced_core::Svg::new(handle.clone()), destino, destino);
        }
        self.contenido
            .as_widget()
            .draw(tree, renderer, theme, style, layout, cursor, viewport);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Clave {
    tam: Size,
    radio: iced_core::border::Radius,
    base: Color,
    modo: ComposicionCristal,
}

type Tiras = Rc<[(Rectangle, iced_core::svg::Handle)]>;

thread_local! {
    // Los SVG tienen identidad estable por contenido y el renderer cachea su
    // rasterización a la escala efectiva. El límite evita retener cada tamaño
    // intermedio de una superficie redimensionada.
    static CACHE: RefCell<VecDeque<(Clave, Tiras)>> = const { RefCell::new(VecDeque::new()) };
}

fn imagen(
    tam: Size,
    radio: iced_core::border::Radius,
    base: Color,
    modo: ComposicionCristal,
) -> Tiras {
    let clave = Clave {
        tam,
        radio,
        base,
        modo,
    };
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((_, tiras)) = cache.iter().find(|(k, _)| *k == clave) {
            return tiras.clone();
        }
        // Una imagen transparente del tamaño de la tarjeta obligaría a mezclar
        // también todo su centro en CPU. Las tiras incluyen los arcos completos
        // y dejan fuera ese centro; no son pasadas nuevas del compositor GLES.
        let tiras: Tiras = regiones(tam, radio)
            .into_iter()
            .filter(|r| r.width > 0.0 && r.height > 0.0)
            .map(|r| {
                (
                    r,
                    iced_core::svg::Handle::from_memory(
                        svg(tam, radio, base, modo, r).into_bytes(),
                    ),
                )
            })
            .collect();
        if cache.len() == 16 {
            cache.pop_front();
        }
        cache.push_back((clave, tiras.clone()));
        tiras
    })
}

fn regiones(tam: Size, radio: iced_core::border::Radius) -> [Rectangle; 4] {
    let arco = radio
        .top_left
        .max(radio.top_right)
        .max(radio.bottom_right)
        .max(radio.bottom_left);
    let f = (arco + 4.0).min(tam.width * 0.5).min(tam.height * 0.5);
    [
        Rectangle {
            x: 0.0,
            y: 0.0,
            width: tam.width,
            height: f,
        },
        Rectangle {
            x: 0.0,
            y: tam.height - f,
            width: tam.width,
            height: f,
        },
        Rectangle {
            x: 0.0,
            y: f,
            width: f,
            height: tam.height - 2.0 * f,
        },
        Rectangle {
            x: tam.width - f,
            y: f,
            width: f,
            height: tam.height - 2.0 * f,
        },
    ]
}

fn camino(tam: Size, radio: iced_core::border::Radius, inset: f32) -> String {
    let (w, h) = (tam.width - inset, tam.height - inset);
    let limite = ((tam.width.min(tam.height) - inset * 2.0) * 0.5).max(0.0);
    let r = |v: f32| (v - inset).clamp(0.0, limite);
    let (a, b, c, d) = (
        r(radio.top_left),
        r(radio.top_right),
        r(radio.bottom_right),
        r(radio.bottom_left),
    );
    format!(
        "M {} {inset} H {} A {b} {b} 0 0 1 {w} {} V {} A {c} {c} 0 0 1 {} {h} H {} A {d} {d} 0 0 1 {inset} {} V {} A {a} {a} 0 0 1 {} {inset} Z",
        inset + a,
        w - b,
        inset + b,
        h - c,
        w - c,
        inset + d,
        h - d,
        inset + a,
        inset + a
    )
}

fn svg(
    tam: Size,
    radio: iced_core::border::Radius,
    base: Color,
    modo: ComposicionCristal,
    recorte: Rectangle,
) -> String {
    let rgb = format!(
        "rgb({},{},{})",
        (base.r * 255.0).round(),
        (base.g * 255.0).round(),
        (base.b * 255.0).round()
    );
    let mut trazos = format!(
        "<path d=\"{}\" fill=\"none\" stroke=\"url(#luz)\" stroke-width=\"1\" opacity=\"{}\"/>",
        camino(tam, radio, 0.5),
        base.a
    );
    if modo == ComposicionCristal::C {
        // La transición interior deriva de la misma opacidad del filo. Seis
        // tiras contiguas suavizan el espesor sin un filtro de blur adicional.
        for i in 0..6 {
            let profundidad = 1.25 + i as f32 * 0.5;
            let t = i as f32 / 6.0;
            let opacidad = base.a * 0.5 * (1.0 - t).powi(2);
            trazos.push_str(&format!("<path d=\"{}\" fill=\"none\" stroke=\"url(#luz)\" stroke-width=\"0.5\" opacity=\"{opacidad}\"/>", camino(tam,radio,profundidad)));
        }
    }
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"{} {} {} {}\"><defs><linearGradient id=\"luz\" x1=\"0\" y1=\"0\" x2=\"0.333\" y2=\"1\" gradientUnits=\"objectBoundingBox\"><stop offset=\"0\" stop-color=\"white\"/><stop offset=\"0.5\" stop-color=\"{rgb}\"/><stop offset=\"1\" stop-color=\"black\"/></linearGradient></defs>{trazos}</svg>",
        recorte.width, recorte.height, recorte.x, recorte.y, recorte.width, recorte.height
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;
    fn raster(
        tam: Size,
        radio: iced_core::border::Radius,
        modo: ComposicionCristal,
        recorte: Rectangle,
    ) -> tiny_skia::Pixmap {
        let datos = svg(
            tam,
            radio,
            Color::from_rgba(1.0, 1.0, 1.0, 0.23),
            modo,
            recorte,
        );
        let arbol =
            resvg::usvg::Tree::from_data(datos.as_bytes(), &resvg::usvg::Options::default())
                .expect("SVG del contorno válido");
        let mut pixmap =
            tiny_skia::Pixmap::new((recorte.width * 2.0) as u32, (recorte.height * 2.0) as u32)
                .expect("región de prueba no vacía");
        resvg::render(
            &arbol,
            tiny_skia::Transform::from_scale(2.0, 2.0),
            &mut pixmap.as_mut(),
        );
        pixmap
    }

    #[test]
    fn espesor_no_duplica_filo_ni_cubre_centro_y_las_tiras_no_dejan_costuras() {
        let tam = Size::new(120.0, 80.0);
        let radio = 18.0.into();
        let rect = Rectangle::new(iced_core::Point::ORIGIN, tam);
        let b = raster(tam, radio, ComposicionCristal::B, rect);
        let c = raster(tam, radio, ComposicionCristal::C, rect);
        assert_eq!(
            b.pixel(120, 0),
            c.pixel(120, 0),
            "B y C comparten un solo filo exterior"
        );
        assert_eq!(
            c.pixel(120, 80).expect("centro dentro del pixmap").alpha(),
            0
        );
        assert_eq!(c.pixel(0, 0).expect("esquina dentro del pixmap").alpha(), 0);
        assert!(
            c.pixel(120, 4).expect("banda interior").alpha()
                > b.pixel(120, 4).expect("misma banda en B").alpha()
        );
        let mut unido = tiny_skia::Pixmap::new(240, 160).expect("lienzo de prueba");
        for region in regiones(tam, radio) {
            let tira = raster(tam, radio, ComposicionCristal::C, region);
            unido.draw_pixmap(
                (region.x * 2.0) as i32,
                (region.y * 2.0) as i32,
                tira.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                None,
            );
        }
        assert_eq!(
            unido.data(),
            c.data(),
            "recortar las tiras conserva el raster completo"
        );
    }

    #[test]
    fn selector_interno_no_anade_materiales_y_permanece_apagado() {
        for valor in [None, Some(""), Some("D")] {
            assert_eq!(
                ComposicionCristal::desde_valor(valor),
                ComposicionCristal::Original
            );
        }
        for (valor, modo) in [
            ("A", ComposicionCristal::A),
            ("B", ComposicionCristal::B),
            ("C", ComposicionCristal::C),
        ] {
            assert_eq!(ComposicionCristal::desde_valor(Some(valor)), modo);
        }
    }
    #[test]
    fn imagen_cacheada_conserva_identidad_y_distingue_espesor() {
        let tam = Size::new(360.0, 220.0);
        let radio = 18.0.into();
        let base = Color::from_rgba(1.0, 1.0, 1.0, 0.23);
        let b = imagen(tam, radio, base, ComposicionCristal::B);
        assert_eq!(
            b[0].1.id(),
            imagen(tam, radio, base, ComposicionCristal::B)[0].1.id()
        );
        assert_ne!(
            b[0].1.id(),
            imagen(tam, radio, base, ComposicionCristal::C)[0].1.id()
        );
    }
}

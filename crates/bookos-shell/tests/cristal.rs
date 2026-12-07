//! El material `cristal` (frosted) en panel superior, dock y overlays del sistema.

use bookos_shell::conmutador::{Entrada, Modo};
use bookos_shell::tema::{self, Acento, Tema};
use bookos_shell::{Config, Efectos, Emergente, Shell, Superficies, dock_fondo};
use iced_core::Color;

static TEMA_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

mod comun;
use comun::ANCHO;

#[test]
fn sin_shader_usa_opaco_y_recupera_cristal_sin_perder_la_preferencia() {
    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");
    for t in [Tema::Claro, Tema::Oscuro] {
        tema::aplicar(t);
        tema::aplicar_alto_contraste(false);
        tema::aplicar_efectos_reducidos(false);
        for porcentaje in [0, 25, 50, 75, 100] {
            tema::aplicar_transparencia_cristal(porcentaje);
            tema::aplicar_cristal(false);
            tema::aplicar_disponibilidad_cristal(true);
            let opacos = (
                tema::panel(),
                dock_fondo(),
                tema::material_fondo(tema::card()),
            );
            tema::aplicar_cristal(true);
            let originales = (
                tema::panel(),
                dock_fondo(),
                tema::material_fondo(tema::card()),
            );
            tema::aplicar_disponibilidad_cristal(false);
            assert!(!tema::cristal());
            assert_eq!(
                (
                    tema::panel(),
                    dock_fondo(),
                    tema::material_fondo(tema::card())
                ),
                opacos,
                "rellenos opacos existentes en {t:?}, {porcentaje} %"
            );
            assert_eq!(tema::transparencia_cristal(), porcentaje);
            tema::aplicar_disponibilidad_cristal(true);
            assert!(
                tema::cristal(),
                "se conserva la elección aunque faltase renderer"
            );
            assert_eq!(
                (
                    tema::panel(),
                    dock_fondo(),
                    tema::material_fondo(tema::card())
                ),
                originales
            );
            for restringido in [true, false] {
                tema::aplicar_alto_contraste(restringido);
                assert_eq!(tema::cristal(), !restringido);
            }
            tema::aplicar_efectos_reducidos(true);
            assert!(!tema::cristal());
            tema::aplicar_efectos_reducidos(false);
            tema::aplicar_cristal(false);
            tema::aplicar_disponibilidad_cristal(false);
            assert_eq!(
                (
                    tema::panel(),
                    dock_fondo(),
                    tema::material_fondo(tema::card())
                ),
                opacos
            );
            tema::aplicar_disponibilidad_cristal(true);
        }
    }
    tema::aplicar_cristal(false);
    tema::aplicar_transparencia_cristal(tema::TRANSPARENCIA_CRISTAL_PREDETERMINADA);
}

#[test]
fn el_material_cambia_en_caliente_en_tarjetas_menus_avisos_y_captura() {
    use bookos_shell::PiezaCaptura;
    use bookos_shell::notificaciones::Notificacion;

    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");
    for t in [Tema::Claro, Tema::Oscuro] {
        let mut shell = Shell::con_config(ANCHO, 2.0, config_de(t, Superficies::Opaco));
        for (nombre, tarjeta) in [
            ("calendario", Emergente::calendario()),
            ("centro de control", Emergente::centro()),
            ("menú del logo", Emergente::menu()),
            ("notificaciones", Emergente::notificaciones()),
        ] {
            shell.abrir(tarjeta);
            let tam = shell
                .emergente_buffer_size()
                .expect("la tarjeta tiene lienzo");
            comprobar_material(nombre, tam, &mut shell, |s, buf| {
                s.draw_emergente(buf);
            });
        }
        shell.cerrar_emergente();
        shell.notificar(
            Notificacion::nueva(
                1,
                "BookOS".into(),
                "Descarga lista".into(),
                "Archivo guardado".into(),
                "",
                false,
            ),
            -1,
        );
        let tam = shell.toast_buffer_size(1).expect("el aviso tiene lienzo");
        comprobar_material("aviso", tam, &mut shell, |s, buf| {
            s.draw_toast(1, buf);
        });

        shell.abrir_captura((1280.0, 800.0));
        shell.captura_pulsar(240.0, 180.0);
        shell.captura_puntero(880.0, 560.0);
        shell.captura_soltar();
        let (bx, by) = shell
            .captura_origen(PiezaCaptura::Barra)
            .expect("hay barra");
        let (bw, bh) = shell
            .captura_buffer_size(PiezaCaptura::Barra)
            .expect("la barra tiene lienzo");
        // Desde la derecha quedan los márgenes, el botón de acción y medio
        // botón de Opciones. El lienzo físico se pinta a escala 2.
        shell.captura_pulsar(bx + (bw as f32 / 2.0) - 168.0, by + bh as f32 / 4.0);
        assert!(shell.captura_origen(PiezaCaptura::Opciones).is_some());
        for (nombre, pieza) in [
            ("barra de captura", PiezaCaptura::Barra),
            ("medidas de selección", PiezaCaptura::Pastilla),
            ("opciones de captura", PiezaCaptura::Opciones),
        ] {
            let tam = shell
                .captura_buffer_size(pieza)
                .expect("la pieza tiene lienzo");
            comprobar_material(nombre, tam, &mut shell, |s, buf| {
                s.draw_captura(pieza, buf);
            });
        }
    }
    tema::aplicar_cristal(false);
}

fn comprobar_material(
    nombre: &str,
    (w, h): (u32, u32),
    shell: &mut Shell,
    mut pintar: impl FnMut(&mut Shell, &mut [u8]),
) {
    tema::aplicar_cristal(false);
    shell.invalidar_material();
    let mut opaco = vec![0; (w * h * 4) as usize];
    pintar(shell, &mut opaco);
    tema::aplicar_cristal(true);
    shell.invalidar_material();
    let mut cristal = vec![0; opaco.len()];
    pintar(shell, &mut cristal);
    let cambio = opaco
        .as_chunks::<4>()
        .0
        .iter()
        .zip(cristal.as_chunks::<4>().0)
        .filter(|(antes, despues)| antes[3] == 255 && (165..=239).contains(&despues[3]))
        .count();
    assert!(
        cambio > (w * h / 50) as usize,
        "{nombre}: solo {cambio} píxeles de cristal"
    );
}

fn srgb_a_lineal(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn luminancia(c: Color) -> f32 {
    0.2126 * srgb_a_lineal(c.r) + 0.7152 * srgb_a_lineal(c.g) + 0.0722 * srgb_a_lineal(c.b)
}

fn contraste(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminancia(a), luminancia(b));
    let (clara, oscura) = if la > lb { (la, lb) } else { (lb, la) };
    (clara + 0.05) / (oscura + 0.05)
}

fn sobre(velo: Color, fondo: Color) -> Color {
    let a = velo.a.clamp(0.0, 1.0);
    Color::from_rgb(
        velo.r * a + fondo.r * (1.0 - a),
        velo.g * a + fondo.g * (1.0 - a),
        velo.b * a + fondo.b * (1.0 - a),
    )
}

fn config_de(tema: Tema, superficies: Superficies) -> Config {
    Config {
        tema,
        superficies,
        ..Default::default()
    }
}

fn pintar_barras(shell: &mut Shell) -> (Vec<u8>, u32, u32, Vec<u8>, u32, u32) {
    let (pw, ph) = shell.panel_buffer_size();
    let mut panel_buf = vec![0u8; (pw * ph * 4) as usize];
    shell.draw_panel(&mut panel_buf);

    let (dw, dh) = shell.dock_buffer_size();
    let mut dock_buf = vec![0u8; (dw * dh * 4) as usize];
    shell.draw_dock(&mut dock_buf);

    (panel_buf, pw, ph, dock_buf, dw, dh)
}

fn alfa_en(buf: &[u8], w: u32, x: u32, y: u32) -> u8 {
    buf[((y * w + x) * 4 + 3) as usize]
}

#[test]
fn el_dock_y_las_tarjetas_comparten_el_matiz_del_acento() {
    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");
    tema::aplicar_alto_contraste(false);
    tema::aplicar_efectos_reducidos(false);
    tema::aplicar_cristal(true);
    for t in [Tema::Claro, Tema::Oscuro] {
        tema::aplicar(t);
        let muestras = [Acento::Azul, Acento::Amarillo].map(|acento| {
            tema::aplicar_acento(acento);
            (dock_fondo(), tema::material_fondo(tema::card()))
        });
        let [(dock_azul, tarjeta_azul), (dock_amarillo, tarjeta_amarilla)] = muestras;
        for (azul, amarillo) in [(dock_azul, dock_amarillo), (tarjeta_azul, tarjeta_amarilla)] {
            assert!(azul.b - azul.r > amarillo.b - amarillo.r, "{t:?}");
            assert_eq!(azul.a, amarillo.a);
        }

        let extremo = if t == Tema::Claro {
            Color::BLACK
        } else {
            Color::WHITE
        };
        for acento in Acento::TODOS {
            tema::aplicar_acento(acento);
            let tarjeta = sobre(tema::material_fondo(tema::card()), extremo);
            assert!(
                contraste(tema::texto2(), tarjeta) >= 4.5,
                "texto secundario con {acento:?} en {t:?}"
            );
            let fondo_barras = if t == Tema::Claro {
                extremo
            } else {
                Color::from_rgb(0.85, 0.85, 0.85)
            };
            for (nombre, color) in [("panel", tema::panel()), ("dock", dock_fondo())] {
                assert!(
                    contraste(tema::texto(), sobre(color, fondo_barras)) >= 4.5,
                    "{nombre} con {acento:?} en {t:?}"
                );
            }
        }
    }
    tema::aplicar_acento(Acento::default());
    tema::aplicar_cristal(false);
}

#[test]
fn cristal_cambia_tokens_y_cumple_contraste_wcag_en_claro_y_oscuro() {
    let _guard = TEMA_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tema::aplicar_alto_contraste(false);
    tema::aplicar_efectos_reducidos(false);

    for t in [Tema::Oscuro, Tema::Claro] {
        tema::aplicar(t);
        tema::aplicar_cristal(false);
        assert_eq!(tema::panel().a, 1.0, "panel opaco en {t:?}");
        assert_eq!(dock_fondo().a, 1.0, "dock opaco en {t:?}");

        tema::aplicar_cristal(true);
        let p = tema::panel();
        let d = dock_fondo();
        let s = tema::cristal_superficie();
        assert!(p.a < 0.8 && p.a > 0.3, "panel translúcido en {t:?}: {}", p.a);
        assert!(d.a < 0.8 && d.a > 0.3, "dock translúcido en {t:?}: {}", d.a);
        assert!(
            s.a < 0.8 && s.a > 0.3,
            "superficie cristal translúcida en {t:?}: {}",
            s.a
        );

        // Peor caso tras el desenfoque del compositor: blanco*0.85 en oscuro,
        // negro puro en claro.
        let peor_fondo = if t == Tema::Oscuro {
            Color::from_rgb(0.85, 0.85, 0.85)
        } else {
            Color::BLACK
        };
        let cr_panel = contraste(tema::texto(), sobre(p, peor_fondo));
        let cr_dock = contraste(tema::texto(), sobre(d, peor_fondo));
        let cr_sup = contraste(tema::texto(), sobre(s, peor_fondo));
        assert!(
            cr_panel >= 4.5,
            "contraste insuficiente en panel {t:?}: {cr_panel:.2}"
        );
        assert!(
            cr_dock >= 4.5,
            "contraste insuficiente en dock {t:?}: {cr_dock:.2}"
        );
        assert!(
            cr_sup >= 4.5,
            "contraste insuficiente en superficie {t:?}: {cr_sup:.2}"
        );

        let extremo = if t == Tema::Claro {
            Color::BLACK
        } else {
            Color::WHITE
        };
        let aviso_extremo = tema::mezclar(
            tema::card(),
            extremo,
            if t == Tema::Claro { 0.28 } else { 0.22 },
        );
        for (fondo, texto) in [
            (tema::card(), tema::texto2()),
            (aviso_extremo, tema::aviso_texto2()),
        ] {
            let compuesto = sobre(tema::material_fondo(fondo), extremo);
            let contraste = contraste(texto, compuesto);
            assert!(contraste >= 4.5, "texto secundario en {t:?}: {contraste:.2}");
        }

        // Alto contraste y efectos reducidos devuelven todos a opaco.
        tema::aplicar_alto_contraste(true);
        assert_eq!(tema::panel().a, 1.0);
        assert_eq!(dock_fondo().a, 1.0);
        assert_eq!(tema::cristal_superficie().a, 1.0);
        tema::aplicar_alto_contraste(false);

        tema::aplicar_efectos_reducidos(true);
        assert_eq!(tema::panel().a, 1.0);
        assert_eq!(dock_fondo().a, 1.0);
        assert_eq!(tema::cristal_superficie().a, 1.0);
        tema::aplicar_efectos_reducidos(false);
    }
}

#[test]
fn transparencia_de_tarjetas_sigue_aumentando_hasta_el_maximo() {
    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");
    tema::aplicar_alto_contraste(false);
    tema::aplicar_efectos_reducidos(false);
    tema::aplicar_disponibilidad_cristal(true);
    tema::aplicar_cristal(true);
    for t in [Tema::Claro, Tema::Oscuro] {
        tema::aplicar(t);
        let mut anterior = 1.0;
        for porcentaje in [50, 60, 70, 80, 90, 100] {
            tema::aplicar_transparencia_cristal(porcentaje);
            let fondo = tema::material_fondo(tema::card());
            assert!(
                anterior - fondo.a > 0.03,
                "tramo visible en {t:?}, {porcentaje} %"
            );
            let a = tema::adaptacion_cristal();
            let extremo = if t == Tema::Claro { a } else { 0.85 * (1.0 - a) };
            assert!(
                contraste(
                    tema::texto(),
                    sobre(fondo, Color::from_rgb(extremo, extremo, extremo))
                ) >= 4.5,
                "texto principal legible en {t:?}, {porcentaje} %"
            );
            anterior = fondo.a;
        }
    }
    tema::aplicar_cristal(false);
    tema::aplicar_transparencia_cristal(50);
}

#[test]
fn transparencia_ajusta_las_barras_y_conserva_la_legibilidad() {
    let _guard = TEMA_LOCK.lock().expect("un solo test cambia el material");

    for t in [Tema::Claro, Tema::Oscuro] {
        let mut shell = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Cristal));
        shell.dock_usar_capas();
        let mut anterior = (256, 256);
        for porcentaje in [0, 50, 100] {
            tema::aplicar_transparencia_cristal(porcentaje);
            shell.invalidar_material();
            let (panel, pw, _, dock, dw, dh) = pintar_barras(&mut shell);
            let alfas = (
                u16::from(alfa_en(&panel, pw, 1, 1)),
                u16::from(alfa_en(&dock, dw, 6, dh / 2)),
            );
            assert!(
                alfas.0 < anterior.0 && alfas.1 < anterior.1,
                "{t:?}, {porcentaje} %"
            );
            if porcentaje == 0 {
                assert_eq!(alfas, (255, 255), "{t:?}");
            }
            anterior = alfas;
        }

        // Extremos tras la adaptación del fondo en el shader de cristal.
        let a = tema::adaptacion_cristal();
        let gris = if t == Tema::Claro { a } else { 0.85 * (1.0 - a) };
        let fondo = Color::from_rgb(gris, gris, gris);
        // También el secundario: con la transparencia al 100 % bajaba a 3,5:1.
        for (nombre, color) in [
            ("panel", tema::panel()),
            ("dock", dock_fondo()),
            ("superficie", tema::cristal_superficie()),
        ] {
            for texto in [tema::texto(), tema::texto2()] {
                assert!(
                    contraste(texto, sobre(color, fondo)) >= 4.5,
                    "{nombre} en {t:?}"
                );
            }
        }
        tema::aplicar_cristal(false);
        assert_eq!(tema::panel().a, 1.0);
        assert_eq!(dock_fondo().a, 1.0);
    }
    tema::aplicar_transparencia_cristal(50);
}

#[test]
fn draw_panel_y_draw_dock_cambian_de_opaco_a_cristal_en_ambos_temas() {
    let _guard = TEMA_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tema::aplicar_alto_contraste(false);

    for t in [Tema::Oscuro, Tema::Claro] {
        let mut opaco = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Opaco));
        opaco.dock_usar_capas();
        let (p_opaco, pw, _ph, d_opaco, dw, dh) = pintar_barras(&mut opaco);

        let mut cristal = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Cristal));
        cristal.dock_usar_capas();
        let (p_cristal, _, _, d_cristal, _, _) = pintar_barras(&mut cristal);

        // En el margen izquierdo del panel (x=1, y=1) no hay widgets.
        assert_eq!(alfa_en(&p_opaco, pw, 1, 1), 255, "panel opaco en {t:?}");
        let a_panel = alfa_en(&p_cristal, pw, 1, 1);
        assert!(
            a_panel > 80 && a_panel < 200,
            "panel cristal debe quedar translúcido en {t:?}, alfa={a_panel}"
        );

        // En el padding izquierdo del dock a media altura (x=6, y=dh/2) solo hay fondo.
        assert_eq!(alfa_en(&d_opaco, dw, 6, dh / 2), 255, "dock opaco en {t:?}");
        let a_dock = alfa_en(&d_cristal, dw, 6, dh / 2);
        assert!(
            a_dock > 80 && a_dock < 200,
            "dock cristal debe quedar translúcido en {t:?}, alfa={a_dock}"
        );

        // Cambiar efectos a reducidos e invalidar vuelve ambos buffers opacos.
        assert!(cristal.aplicar_efectos_config(Efectos::Reducidos));
        cristal.invalidar_barras();
        let (p_red, _, _, d_red, _, _) = pintar_barras(&mut cristal);
        assert_eq!(alfa_en(&p_red, pw, 1, 1), 255);
        assert_eq!(alfa_en(&d_red, dw, 6, dh / 2), 255);
    }
}

fn dibujar_conmutador(shell: &mut Shell, modo: Modo) -> (Vec<u8>, u32, u32) {
    let entradas = vec![
        Entrada {
            nombre: "Terminal".into(),
            app: "Terminal".into(),
            icono: None,
        },
        Entrada {
            nombre: "Archivos".into(),
            app: "Archivos".into(),
            icono: None,
        },
    ];
    assert!(shell.abrir_conmutador(modo, entradas, (ANCHO as f32, 900.0)));
    let (w, h) = shell.conmutador_buffer_size().unwrap();
    let mut buf = vec![0u8; (w * h * 4) as usize];
    shell.draw_conmutador(&mut buf);
    (buf, w, h)
}

#[test]
fn overlays_del_sistema_respetan_opaco_y_pasan_a_cristal_en_claro_y_oscuro() {
    let _guard = TEMA_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    tema::aplicar_alto_contraste(false);

    for t in [Tema::Oscuro, Tema::Claro] {
        // 1. Modo Opaco: cada elemento conserva su aspecto opaco exacto.
        let mut sh_op = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Opaco));
        for modo in [Modo::Aplicaciones, Modo::Ventanas] {
            let (buf, cw, _ch) = dibujar_conmutador(&mut sh_op, modo);
            assert_eq!(
                alfa_en(&buf, cw, cw / 2, 10),
                255,
                "conmutador {modo:?} opaco en {t:?}"
            );
        }

        sh_op.abrir(Emergente::escritorios((ANCHO as f32, 900.0), 0, vec!["E1".into()]));
        let (ew, eh) = sh_op.emergente_buffer_size().unwrap();
        let mut esc_op = vec![0u8; (ew * eh * 4) as usize];
        sh_op.draw_emergente(&mut esc_op);
        assert_eq!(
            alfa_en(&esc_op, ew, 4, 4),
            (0.80f32 * 255.0).round() as u8,
            "Meta+W opaco mantiene su alfa 0.80 exacto en {t:?}"
        );
        sh_op.cerrar_emergente();

        sh_op.abrir(Emergente::buscador());
        assert!(
            !sh_op.emergente_usa_cristal(),
            "buscador opaco no pide cristal en {t:?}"
        );
        sh_op.cerrar_emergente();

        sh_op.mostrar_osd("volumen-alto", Some(50), None);
        let (ow, oh) = sh_op.osd_buffer_size().unwrap();
        let mut osd_op = vec![0u8; (ow * oh * 4) as usize];
        sh_op.draw_osd(&mut osd_op);
        assert_eq!(
            alfa_en(&osd_op, ow, 26, oh / 2),
            255,
            "OSD opaco mantiene alfa 255 en {t:?}"
        );

        let etiq = [Entrada {
            nombre: "Ventana".into(),
            app: "App".into(),
            icono: None,
        }];
        let mut et_op = vec![0u8; (160 * 44 * 4) as usize];
        sh_op.dibujar_etiqueta_tactil(&mut et_op, (160.0, 44.0), &etiq, false, 1.0);
        assert_eq!(
            alfa_en(&et_op, 160, 80, 4),
            255,
            "píldora táctil opaca en {t:?}"
        );

        // 2. Modo Cristal: todos pasan a translúcido.
        let mut sh_cr = Shell::con_config(ANCHO, 1.0, config_de(t, Superficies::Cristal));
        for modo in [Modo::Aplicaciones, Modo::Ventanas] {
            let (buf, cw, _ch) = dibujar_conmutador(&mut sh_cr, modo);
            let a = alfa_en(&buf, cw, cw / 2, 10);
            assert!(
                a > 100 && a < 210,
                "conmutador {modo:?} cristal en {t:?}, alfa={a}"
            );
        }

        sh_cr.abrir(Emergente::escritorios((ANCHO as f32, 900.0), 0, vec!["E1".into()]));
        let (ew, eh) = sh_cr.emergente_buffer_size().unwrap();
        let mut esc_cr = vec![0u8; (ew * eh * 4) as usize];
        sh_cr.draw_emergente(&mut esc_cr);
        let a_esc = alfa_en(&esc_cr, ew, 4, 4);
        assert!(
            a_esc > 100 && a_esc < 190,
            "Meta+W cristal en {t:?}, alfa={a_esc}"
        );
        sh_cr.cerrar_emergente();

        sh_cr.abrir(Emergente::buscador());
        assert!(
            sh_cr.emergente_usa_cristal(),
            "buscador cristal activa desenfoque en {t:?}"
        );
        sh_cr.cerrar_emergente();

        sh_cr.mostrar_osd("volumen-alto", Some(50), None);
        let (ow, oh) = sh_cr.osd_buffer_size().unwrap();
        let mut osd_cr = vec![0u8; (ow * oh * 4) as usize];
        sh_cr.draw_osd(&mut osd_cr);
        let a_osd = alfa_en(&osd_cr, ow, 26, oh / 2);
        assert!(
            a_osd > 100 && a_osd < 210,
            "OSD cristal en {t:?}, alfa={a_osd}"
        );

        let mut et_cr = vec![0u8; (160 * 44 * 4) as usize];
        sh_cr.dibujar_etiqueta_tactil(&mut et_cr, (160.0, 44.0), &etiq, false, 1.0);
        let a_et = alfa_en(&et_cr, 160, 80, 4);
        assert!(
            a_et > 100 && a_et < 210,
            "píldora táctil cristal en {t:?}, alfa={a_et}"
        );
    }
}

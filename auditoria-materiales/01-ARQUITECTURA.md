# Arquitectura del motor de materiales

## 1. Un solo proceso, dos mitades

`bookos-comp` (Smithay + GLES) y `bookos-shell` (iced rasterizado en CPU) viven
en el **mismo proceso**. El HIG lo fija en §13 (`HIG-IA.md:237`). Esto importa
para el material porque permite que el shell y el compositor compartan estado
global sin IPC.

La única comunicación entre ambos para el material son **atómicos de proceso** en
`bookos_shell::tema`:

- `CRISTAL: AtomicBool` (`crates/bookos-shell/src/tema.rs:248`)
- `TRANSPARENCIA_CRISTAL: AtomicU8` (`tema.rs:259`)
- `REDUCIDOS` y `ALTO_CONTRASTE` (usados por `tema::cristal()`)

`tema::cristal()` (`tema.rs:286-288`) es la función que ambos lados consultan:

```rust
pub fn cristal() -> bool {
    CRISTAL.load(Ordering::Relaxed) && !efectos_reducidos() && !alto_contraste()
}
```

Es decir: cristal **solo** si el usuario lo eligió y no hay efectos reducidos ni
alto contraste. No hay una tercera condición (por ejemplo, falta de soporte del
driver); eso se resuelve aparte con `state.cristal: None`.

## 2. Quién posee qué

| Pieza | Dónde vive | Responsabilidad |
|---|---|---|
| Elección del material | `panel.conf` → `Config.superficies` | `config.rs:111-118`, `469-473` |
| Ajuste de transparencia | `Config.cristal_transparencia` | `config.rs:473`, `925-926` |
| Estado efectivo | `tema::CRISTAL`, `tema::TRANSPARENCIA_CRISTAL` | `tema.rs:248-268` |
| Colores y alfas del shell | `tema.rs` (`panel`, `cristal_superficie`, `material_fondo`…) | `tema.rs:1209-1347` |
| Dibujo de las superficies | `bookos-shell` (iced, CPU) | p. ej. `control.rs:231-251` |
| Zonas a desenfocar | `bookos-comp/src/shell.rs` (`zonas_cristal_con`) | `shell.rs:1826-1954` |
| Shader y textura de desenfoque | `bookos-comp/src/desenfoque.rs` | todo el módulo |
| Orden de composición | `bookos-comp/src/backend/mod.rs` (`componer`) | `mod.rs:484-...` |
| Contrato D-Bus | `bookos-comp/src/ajustes.rs` | `ajustes.rs:205-210`, `1700-1710` |

## 3. Recorrido de un cambio de material

```
Settings (desktop.js)
  └─ bookos_apply_config({superficies, cristal_transparencia})
       └─ D-Bus org.bookos.Desktop.ApplyConfig(json)      ajustes.rs:1585
            └─ validar_config_json                         ajustes.rs:524-537
                 └─ if seccion in {material, desktop, escritorio}:
                      tema::aplicar_cristal(...)           ajustes.rs:1701-1703
                      tema::aplicar_transparencia_cristal  ajustes.rs:1704
                      shell.repintar_barras()              ajustes.rs:1705-1707
                      state.needs_redraw = true            ajustes.rs:1708-1710
```

En el siguiente fotograma:

1. `componer` consulta `tema::cristal()` y `zonas_cristal_con`. Si el material
   es Opaco, no se emiten zonas (salvo la de diálogo a pantalla completa, ver
   §5).
2. El shell ya se ha repintado con los colores nuevos, porque
   `repintar_barras` invalida la caché del panel/dock y `needs_redraw` fuerza
   un fotograma.

`GetConfig` devuelve el valor persistido (`ajustes.rs:205-210`), no el efectivo.
El efectivo puede ser Opaco aunque el usuario eligiera Cristal si hay efectos
reducidos o alto contraste (`tema::cristal()`).

## 4. Diagrama del pipeline de composición

Orden real de la lista de elementos, de **delante hacia atrás**
(`backend/mod.rs:480-481`, comentarios de orden en `508-1253`):

```
┌──────────────────────────────────────────────────────────────┐
│ 1. Cursor / miniatura de captura / icono de arrastre          │  mod.rs:508-558
├──────────────────────────────────────────────────────────────┤
│ 2. Anillo de foco, píldora de grabación, UI de captura, velo  │  mod.rs:823-849
├──────────────────────────────────────────────────────────────┤
│ 3. Texturas del shell (panel, dock, tarjetas, OSD, isla…)     │  mod.rs:832-837
│    + su zona de cristal asociada, justo debajo de cada una    │  mod.rs:2293-2318
├──────────────────────────────────────────────────────────────┤
│ 4. Velo de la emergente (color sólido a pantalla completa)    │  mod.rs:1159-1165
├──────────────────────────────────────────────────────────────┤
│ 5. Zonas de cristal del shell (panel, dock, OSD, launchpad,   │  mod.rs:1167-1207
│    diálogos, conmutador, exposición)                          │
├──────────────────────────────────────────────────────────────┤
│ 6. Ventanas de las apps                                      │  mod.rs:1253-…
├──────────────────────────────────────────────────────────────┤
│ 7. Iconos y capas del escritorio, fondo de pantalla           │  (más atrás)
└──────────────────────────────────────────────────────────────┘
```

Consecuencia del orden: **el cristal se dibuja por delante de las ventanas**.
El shader escribe alfa 1 (`desenfoque.rs:116`), así que la zona de cristal tapa
lo que haya debajo dentro de su rectángulo, y lo sustituye por el wallpaper
desenfocado. El velo translúcido del shell va encima. Por eso una ventana detrás
del dock no se ve a través del cristal.

## 5. Dos familias de zonas de cristal

`zonas_cristal_con` (`crates/bookos-comp/src/shell.rs:1826-1954`) emite zonas en
dos regímenes:

**Zonas de pantalla completa** (canal `Pantalla`, radio 0 o 6·escala):

- Vista de escritorios (Meta+W / 4 dedos): solo en cristal.
- Launchpad: siempre que la emergente tape la pantalla, con `FUERZA_PANTALLA`.
- Apagar / diálogo / compartir: **también en Opaco**, con fuerza 1.0 en ese caso.

**Zonas de barra y tarjetas** (canal `Panel`, `Dock`, `Osd`):

- Solo si `cristal` es verdadero.
- Panel: franja completa, radio 0, `FUERZA_CRISTAL`.
- Dock: rectángulo del dock, radio `R_TARJETA·escala`, `FUERZA_CRISTAL`.
- OSD: cápsula centrada en su superficie, radio = mitad de alto.

Las tarjetas flotantes no se enumeran a mano en `shell.rs`: cada `TexturaShell`
lleva su propio `formas_cristal` y `emitir_texturas_shell` emite la zona
correspondiente (`backend/mod.rs:2293-2318`). Es el shell quien decide la
geometría (rect + radio) y el compositor quien la convierte en desenfoque.

## 6. De dónde sale la textura que se desenfoca

```
FondoListo (hilo de carga)                       fondo.rs:872-910
  ├─ primero: Fotograma RGBA
  └─ cristal_reducido = reducir_rgba(primero)    fondo.rs:907
        ↓ canal al hilo del compositor
Fondo::desde_listo                               fondo.rs:918-…
        ↓ state.fondo_cargado
recargar_fondo / subir_reducido                  backend/mod.rs:3367-3393
        ↓
Cristal::subir_reducido(renderer, reducido, …)   desenfoque.rs:256-282
        ↓ crear_textura (1/8) + suavizar_para_pantalla (1/16)
state.fondo.rgba() al cambiar de fotograma       backend/mod.rs:489-495
```

El `Cristal` guarda dos `GlesTexture`: `fondo` (1/8) y `fondo_suave` (1/16,
dos pasadas `[1,2,1]/4` en CPU). `textura_para(fuerza)` elige una u otra
(`desenfoque.rs:317-325`). En ningún punto se llama a `copy_framebuffer` para
el cristal; esa ruta solo existe para capturas de pantalla
(`backend/mod.rs:2393-2402`, donde además se documenta que fallaba).

## 7. Cómo se coloca el material en una superficie

`FormaCristal` (`tema.rs:1308-1335`) describe, en píxeles **lógicos**, el
rectángulo y el radio de la textura del shell que debe llevar cristal detrás.
Se calcula al pintar la superficie (`shell.rs` del compositor, p. ej.
`cristal_con_margen`, `formas_cristal = …`) y viaja pegada a la `TexturaShell`.

- `FormaCristal::con_margen((ancho, alto), margen, radio)` recorta la sombra y
  deja solo la tarjeta.
- El compositor multiplica por la escala de salida al construir el rect físico.

La consecuencia es que **la geometría del cristal es la geometría de la
superficie**: si el radio del panel es 0, el del dock es `R_TARJETA`, el de una
tarjeta `R_POPOVER`, etc. No hay un radio propio del material; se hereda del
componente. Esto cumple la tabla cerrada de radios del HIG §4
(`HIG-IA.md:100-105`).

## 8. Dónde se apaga el material

Cuatro interruptores, todos en el mismo sentido:

| Condición | Efecto | Dónde |
|---|---|---|
| `efectos_reducidos()` | `cristal()` falso y `zonas_cristal` vacío | `tema.rs:286-288`, `backend/mod.rs:630-638`, `1175` |
| `alto_contraste()` | `cristal()` falso | `tema.rs:286-288` |
| `BOOKOS_SIN_CRISTAL` | no se compila el shader, `state.cristal = None` | `desenfoque.rs:189-192` |
| Driver sin shader | `Cristal::new` devuelve `None`, se sigue en opaco | `desenfoque.rs:232-236` |

No hay un interruptor separado para “transparencia reducida”: el HIG lo pide en
§6 y §16 (`HIG-IA.md:129`, `288`), pero en este código la preferencia que apaga
el material es `efectos_reducidos`. La transparencia 0 % no apaga el material,
solo hace opaco el velo.

## 9. Consecuencias arquitectónicas

- **Todo el material es del escritorio, no de las apps.** Una app no puede pedir
  cristal, ni cambiar su desenfoque, ni sabe qué material hay. Cumple §6.
- **El shell y el compositor pueden discrepar.** `tema::cristal()` es la única
  fuente, pero el shell decide opacidad con `opacidad_cristal` y el compositor
  decide desenfoque con `FUERZA_*`. Son dos decisiones independientes que solo
  comparten el booleano.
- **El coste del cristal es proporcional al número de zonas y a su área**, no al
  contenido de las ventanas, porque la textura es única y estática. Eso abarata
  el fotograma, pero explica por qué no refleja lo que hay detrás.

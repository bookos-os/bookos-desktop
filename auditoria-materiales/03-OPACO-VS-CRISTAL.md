# Opaco frente a Cristal

Los dos materiales comparten geometría, tipografía, espaciado, radios, iconos y
comportamiento. Cambian los colores de relleno, los alfas, los bordes y —solo en
Cristal— la existencia de una zona de desenfoque detrás. Este documento separa
lo que cambia de lo que no.

## 1. Conmutador único

```rust
pub enum Superficies { #[default] Opaco, Cristal }
```
(`crates/bookos-shell/src/config.rs:111-118`)

- Por defecto: **Opaco** (`config.rs:925`, test en `config.rs:2518`).
- En caliente: `tema::aplicar_cristal(bool)` (`tema.rs:254-256`) y
  `shell.repintar_barras()` (`ajustes.rs:1705-1707`).
- Efectivo: `tema::cristal()` exige además que no haya efectos reducidos ni alto
  contraste (`tema.rs:286-288`).

No hay un tercer material, ni un modo “automático”, ni herencia del tema del
sistema fuera de `es_claro()`.

## 2. Qué no cambia nunca

| Dimensión | Fuente | Por qué |
|---|---|---|
| Geometría del panel y del dock | `panel_buffer_size`, `dock_buffer_size` | El material no toca tamaños |
| Radios | Tabla cerrada HIG §4, `R_TARJETA`, `R_POPOVER`… | `FormaCristal` hereda el radio del componente |
| Tipografía y tintas | `tema::texto`, `texto2` | El texto no cambia con el material |
| Contenido y jerarquía | Shell y apps | El material es solo fondo |
| Zonas activas y foco | HIG §11 | No dependen del material |
| Animaciones y muelles | HIG §8 | Iguales en ambos |
| Material de las apps | Ninguno | Las apps no ven el material |

**Implementado:** no existe ninguna función que las apps consulten para saber el
material. `GetConfig` expone `superficies` (`ajustes.rs:205`), pero es
información del escritorio, no una instrucción de pintado para la app. El HIG
§6 lo exige: “El cristal del panel/dock/emergentes lo pone el compositor; una app
no desenfoca el escritorio” (`HIG-IA.md:127`).

## 3. Panel superior

| | Opaco | Cristal |
|---|---|---|
| Claro | `#ffffff`, alfa 1 | `#f7f6f2`, alfa `opacidad_cristal(0.64, 0.48)` |
| Oscuro | `#000000`, alfa 1 | `#181918`, alfa `opacidad_cristal(0.64, 0.48)` |
| Acento | No | 15 % del matiz del acento (`tinte_cristal_barras`) |
| Borde | El del tema | 1 px `cristal_borde` |
| Desenfoque detrás | No | Zona `Panel`, radio 0, `FUERZA_CRISTAL` |

Código: `tema.rs:1209-1228`, `shell.rs:1908-1926`.

El panel en cristal no lleva radio porque llega a los bordes de la pantalla: el
shader ahorra el SDF con `radio = 0` (`desenfoque.rs:89-98`).

## 4. Dock

| | Opaco | Cristal |
|---|---|---|
| Claro | `card()` + 14 % de acento | `#f7f6f2`, alfa `(0.74, 0.50)` + 15 % de acento |
| Oscuro | `mezclar(card, negro, 0.40)` + 7 % de acento | `#191b1a`, alfa `(0.72, 0.50)` + 15 % de acento |
| Borde | 1 px del tema | 1 px translúcido (`cristal_borde`) |
| Radio | `R_TARJETA`, solo arriba si está pegado | Igual |
| Desenfoque detrás | No | Zona `Dock`, radio `R_TARJETA·escala` |

Código: `dock.rs:64-78`, `shell.rs:1932-1952`.

En opaco el dock no es ni blanco ni negro puro: se mezcla con el acento para no
ser una placa muerta sobre el fondo. En cristal el acento baja al 15 % porque el
wallpaper ya aporta el matiz (comentario en `tema.rs:1225-1227`).

## 5. Tarjetas flotantes del sistema

Afecta a centro de control, Wi-Fi, Bluetooth, sonido, energía, brillo,
apariencia, notificaciones, calendario, menú del logo, acerca, atajos, elegir
app, polkit, compartir, proyección, color de carpeta, buscador y diálogos.

Todas usan `control::tarjeta` (`emergente/control.rs:231-251`) o la misma pareja
`material_fondo` + `material_borde` directamente.

| | Opaco | Cristal |
|---|---|---|
| Relleno | `card()` (o el color propio de la tarjeta) | `mezclar(cristal_superficie, opaco, 0.5)` con alfa `opacidad_cristal(0.76, 0.75)` |
| Borde | `borde()` del tema | `cristal_borde()` |
| Sombra | Nivel del HIG §6 | Igual (salvo isla) |
| Desenfoque | No | Zona con el rect y radio de la tarjeta |

`material_fondo` (`tema.rs:1271-1279`) conserva el color propio de cada
superficie: el tinte de un aviso, el fondo de una tarjeta de música, etc. Mezcla
al 50 % con `cristal_superficie` para que el color no desaparezca bajo el
cristal, y fija un alfa alto (0.76) para garantizar contraste.

**Deducido:** el alfa de las tarjetas casi no cambia con la transparencia
(0.76→0.75 de 0 a 100 %). La transparencia visible está concentrada en panel y
dock. Las tarjetas son deliberadamente más opacas para que el texto cumpla
4,5:1.

## 6. Avisos (toasts)

- Fondo: `material_relleno(aviso_fondo())` (`toast.rs:1122`), es decir, relieve
  + `material_fondo`.
- Borde: `material_fondo(aviso_fondo_atras())` en la capa de atrás
  (`toast.rs:1235`).
- El aviso tiene zona de desenfoque propia: `cristal_con_margen(MARGEN_SOMBRA,
  R_TARJETA)` (`shell.rs:4657-4660`). En cristal va sobre wallpaper esmerilado,
  igual que una tarjeta.
- El alfa efectivo es el mismo `opacidad_cristal(0.76, 0.75)`.
- `material_relleno` añade el reflejo superior del velo (`tema.rs:1289-1306`).

## 7. Launchpad y vista de escritorios

- En Opaco: `zonas_cristal_con` devuelve vacío para la vista de escritorios
  (`shell.rs:1836-1839`). El launchpad tampoco tiene zona porque `cristal` es
  falso salvo en la rama de diálogo.
- En Cristal: zona a pantalla completa, radio 0, `FUERZA_PANTALLA = 3.0`
  (`shell.rs:1840-1865`).
- El launchpad además pinta un velo (`emergente::velo`, `emergente/mod.rs:710-712`)
  y su rejilla usa `material_fondo` (`launchpad.rs:2376`, `2564`).

**Deducido:** el launchpad es la única superficie donde el desenfoque pretende
“que el fondo desaparezca de verdad” (comentario en `desenfoque.rs:566-568`).
Usa la textura 1/16 con paso 1.0 para evitar doble imagen
(`desenfoque.rs:313-322`).

## 8. Diálogos de apagar, diálogo y compartir

- La zona se emite **en los dos materiales** (`shell.rs:1870-1885`).
- En Cristal: `FUERZA_CRISTAL`.
- En Opaco: fuerza 1.0.
- Radio: `6.0 * escala`.

**Deducido:** en Opaco, abrir el diálogo de apagado desenfoca el wallpaper a
pantalla completa con `tinte` (1.0 en claro, 0.85 en oscuro) y `adaptacion = 0`
porque `tema::cristal()` es falso (`desenfoque.rs:802-809`). Es el único caso
donde el compositor dibuja desenfoque con el material apagado.

## 9. Conmutador (Alt+Tab / Meta+Tab)

- Tarjeta propia con `conmutador_cristal_rect` (`shell.rs:1956-1980`).
- Zona emitida solo si `cristal_activo` (`backend/mod.rs:790-813`), radio
  `R_TARJETA·escala`, `FUERZA_CRISTAL`.
- Su relleno usa `material_fondo` en el shell.

## 10. OSD (volumen, brillo, cambio de escritorio)

- Opaco: sin zona; la cápsula se pinta opaca con alfa 255 (test
  `tests/cristal.rs:417-421`).
- Cristal: zona `Osd`, radio = mitad del alto, `FUERZA_CRISTAL`, alfa animada
  (`shell.rs:1886-1907`).
- Relleno: `cristal_superficie` / `material_fondo` según la pieza.

## 11. Píldoras táctiles

- Opaco: alfa 255.
- Cristal: alfa entre 100 y 210 en el test (`tests/cristal.rs:452-458`).
- Fondo con `cristal_superficie`.
- **Sin zona de desenfoque**: no están en `zonas_cristal_con`.

## 12. Pantalla de bloqueo

- `zonas_cristal_con` devuelve vacío si `self.bloqueo.is_some()`
  (`shell.rs:1828-1830`). **No hay desenfoque de bloqueo.**
- El campo y la tarjeta usan `fondo_campo()`: en cristal devuelve
  `material_fondo(card())` (`bloqueo.rs:159-170`).
- El fondo de bloqueo es una imagen o un color propio; no se desenfoca.

**Deducido:** en cristal, la pantalla de bloqueo tiene superficies translúcidas
sobre el fondo de bloqueo, pero sin blur del escritorio. Es coherente con que el
escritorio esté oculto: no hay nada que desenfocar que el usuario deba ver.

## 13. Isla dinámica

- Superficie: `material_fondo(isla())` (`actividad.rs:1721`, `1794`, `3079`).
- Borde: `cristal_borde` con 1 px solo en cristal (`actividad.rs:3091-3097`).
- Sombra: anulada en cristal (`actividad.rs:3099-3107`).
- **Zona propia.** `actividad_forma_cristal()` (`lib.rs:1885-1887`) devuelve
  `None` solo para el asistente; en el resto, `forma_cristal()` construye un
  `FormaCristal` con `MARGEN_SOMBRA` y `radio_visible()`
  (`actividad.rs:765-776`), y la textura la recibe con `con_cristal`
  (`shell.rs:556-588`).
- El comentario de `shell.rs:1927-1931` describe la etapa anterior, cuando la
  isla se enumeraba en la lista global de zonas y un rectángulo sin máscara
  dejaba ver el wallpaper en las esquinas. La forma por textura ya lleva el
  radio exacto, que es la condición que ese comentario pedía.

**Deducido:** la isla en cristal es una tarjeta translúcida con blur recortado
por su propio contorno. El asistente (burbuja) queda sin blur a propósito.

## 14. UI de captura

- Usa `material_relleno(card())` (`captura.rs:940`, `1208`, `1397`, `1654`).
- Cada pieza tiene zona propia con su radio: `cristal_con_margen(0.0,
  pieza.radio_cristal())` (`shell.rs:5895-5897`). La píldora de grabación
  también: `cristal_con_margen(0.0, R_PILL)` (`shell.rs:5988-5990`).

## 15. Resumen comparativo

| Superficie | Relleno Opaco | Relleno Cristal | Zona de blur |
|---|---|---|---|
| Panel | blanco/negro | `#f7f6f2`/`#181918` + acento 15 % | Sí, radio 0 |
| Dock | card + acento 14/7 % | `#f7f6f2`/`#191b1a` + acento 15 % | Sí, `R_TARJETA` |
| Tarjetas | card / color propio | mezcla 50 % + alfa 0.76 | Sí, geometría de la tarjeta |
| Avisos | aviso_fondo | igual con alfa 0.76 | Sí, `R_TARJETA` con margen de sombra |
| Launchpad | rejilla sobre velo | rejilla translúcida | Sí, pantalla completa |
| Vista escritorios | sin blur | franja translúcida | Sí, pantalla completa |
| Apagar/diálogo/compartir | fondo + velo | fondo + velo | Sí (también en Opaco) |
| Conmutador | tarjeta opaca | tarjeta translúcida | Sí |
| OSD | cápsula opaca | cápsula translúcida | Sí |
| Píldoras táctiles | opacas | translúcidas | **No** |
| Bloqueo | tarjeta opaca | translúcida | **No** |
| Isla | `card()` | `material_fondo(card())` | Sí, `radio_visible()` |
| Asistente (burbuja) | `isla()` opaca | `isla()` opaca | **No** |
| Captura | `card()` | translúcida | Sí, radio de la pieza |
| Píldora de grabación | `card()` | translúcida | Sí, `R_PILL` |
| Teclado en pantalla | opaco | translúcido | **No** |

## 16. Lo que el material no toca en las apps

El HIG §2 exige que el texto sobre cristal mantenga contraste “sobre el fondo
real, no sobre un fondo supuesto” (`HIG-IA.md:128`), y §6 que si un fondo lo
rompe lo corrija el compositor “nunca la app ni el color semántico del
componente”. El código lo respeta: no hay ninguna ruta de `bookos-shell` que
modifique la paleta publicada a las apps en función del material. `palette.css`
se genera en Settings a partir del fondo y del acento, no del material.

**Deducido:** una app con fondo blanco puro sobre un escritorio en cristal no
cambia. El contraste de su texto es responsabilidad de su propio tema, no del
material del escritorio.

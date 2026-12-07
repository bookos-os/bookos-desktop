# Análisis por superficie

Todas las superficies del escritorio se clasifican en tres grupos:

- **Motor común**: usan `material_fondo`/`material_relleno` y, si son emergentes,
  reciben una `FormaCristal` automática de `Emergente::formas_cristal()`.
- **Con zona propia**: panel, dock, OSD y pantalla completa, enumerados a mano en
  `shell.rs`.
- **Sin desenfoque**: superficies translúcidas que no tienen zona de cristal.

## 1. Tabla general

| Superficie | Relleno | Zona de cristal | Radio de la zona | Fuente |
|---|---|---|---|---|
| Panel superior | `tema::panel()` | Sí, canal `Panel` | 0 | `shell.rs:1908-1926` |
| Dock | `dock::fondo()` | Sí, canal `Dock` | `R_TARJETA` | `shell.rs:1932-1952` |
| Centro de control | `control::tarjeta` | Sí | `R_POPOVER` | `emergente/mod.rs:762-768` |
| Wi-Fi | `control::tarjeta` | Sí | `R_POPOVER` | idem |
| Bluetooth | `control::tarjeta` | Sí | `R_POPOVER` | idem |
| Sonido | `control::tarjeta` | Sí | `R_POPOVER` | `sonido.rs:429-478` |
| Energía / batería | `control::tarjeta` | Sí | `R_POPOVER` | `energia.rs:881-908` |
| Brillo | `control::tarjeta` | Sí | `R_POPOVER` | `brillo.rs:770-…` |
| Apariencia | `control::tarjeta` | Sí | `R_POPOVER` | `apariencia.rs` |
| Notificaciones | `material_relleno` | Sí | `R_POPOVER` | `notificaciones.rs:1452` |
| Calendario | `control::tarjeta` | Sí | `R_POPOVER` | `calendario.rs:336` |
| Menú del logo | `material_fondo` | Sí | `R_POPOVER` | `menu.rs:413` |
| Menú del dock | propio | Sí | propio | `emergente/mod.rs:745` |
| Acerca de | `material_fondo` | Sí | `R_DIALOGO` | `acerca.rs:620` |
| Atajos | `material_fondo` | Sí | `R_TARJETA` | `atajos.rs:233` |
| Elegir app | `material_fondo` | Sí | `R_DIALOGO` | `elegir_app.rs:861` |
| Polkit | `material_fondo` | Sí | `R_DIALOGO` | `polkit.rs:893` |
| Compartir | `material_fondo` | Sí | `R_TARJETA` | `compartir.rs:1272` |
| Proyección | `material_fondo` | Sí | `R_TARJETA` | `emergente/mod.rs:749` |
| Color de carpeta | `material_fondo` | Sí | `R_DIALOGO` | `color_carpeta.rs:745` |
| Diálogo genérico | `material_fondo` | Sí | `R_DIALOGO` | `dialogo.rs:1088` |
| Acceso / contraseña | `material_fondo` | Sí | `R_DIALOGO` | `acceso.rs:567` |
| Buscador | `material_relleno` | Sí | `R_DIALOGO` | `emergente/mod.rs:755` |
| Emojis | `material_fondo` | Sí | `R_POPOVER` | `emergente/mod.rs:766` |
| Portapapeles | `material_fondo` | Sí | `R_POPOVER` | `emergente/mod.rs:767` |
| Usuarios | `material_fondo` | Sí | `R_POPOVER` | `emergente/mod.rs:768` |
| Respuesta | `material_fondo` | Sí | `R_DIALOGO` | `emergente/mod.rs:755` |
| Apagar | `material_fondo` | Sí, pantalla completa | `R_DIALOGO_CIRCULAR` / 6·escala | `apagar.rs:452`, `shell.rs:1874-1884` |
| Launchpad | rejilla | Sí, pantalla completa | 0 | `shell.rs:1853-1865` |
| Vista de escritorios | franja | Sí, pantalla completa | 0 | `shell.rs:1836-1847` |
| Conmutador | tarjeta | Sí, zona propia | `R_TARJETA` | `shell.rs:1956-1980` |
| OSD | `cristal_superficie` | Sí, canal `Osd` | alto/2 | `shell.rs:1886-1907` |
| Píldoras táctiles | `cristal_superficie` | **No** | — | `tests/cristal.rs:452-458` |
| Aviso (toast) | `material_relleno` | Sí, `R_TARJETA` con margen de sombra | `MARGEN_SOMBRA` | `shell.rs:4657-4660` |
| Isla dinámica | `material_fondo(isla())` | Sí, `radio_visible()` | `MARGEN_SOMBRA` | `lib.rs:1885-1887`, `actividad.rs:765-776` |
| Asistente (burbuja) | `isla()` | **No** | — | `actividad.rs:767` |
| Bloqueo | `fondo_campo()` | **No** | — | `bloqueo.rs:159-170` |
| UI de captura | `material_relleno` | Sí, radio de la pieza | 0 | `shell.rs:5895-5897` |
| Píldora de grabación | — | Sí, `R_PILL` | 0 | `shell.rs:5988-5990` |
| Píldoras táctiles | `cristal_superficie` | **No** | — | `tests/cristal.rs:452-458` |
| Teclado en pantalla | — | **No** | — | `shell.rs:7309-7314` |

## 2. Panel superior

- Geometría: franja de ancho completo en `y=0`, alto según `TamanoPanel` y la
  pantalla.
- Relleno: `tema::panel()` (`tema.rs:1209-1222`).
- Cristal: zona con rect `(0, y0)` de ancho `pw` y alto recortado a la pantalla
  (`shell.rs:1908-1926`). El `y` sigue al panel cuando se aparta con
  `desplazamiento(Barra::Panel)`, así que el blur viaja con la barra.
- Radio 0: llega a los bordes. El shader no calcula SDF.
- Alfa 1.0 en reposo.
- Se omite si hay una captura en curso (`self.captura.is_none()`), para que la
  barra de captura no salga con blur bajo ella.
- En pantalla completa solo se emite si `panel_barra.tactil_hasta.is_some()`
  (`shell.rs:1911`), porque el panel no se dibuja.

**Tratamiento especial:** ninguno más allá del desplazamiento. Es el caso
canónico del motor.

## 3. Dock

- Relleno: `dock::fondo()` (`dock.rs:64-78`), reexportado como `dock_fondo`.
- Cristal: zona con el rect del dock, `radio = R_TARJETA·escala`
  (`shell.rs:1948`).
- `dock_y` suma `desplazamiento(Barra::Dock)`, para que el blur acompañe al dock
  cuando se oculta o vuelve. Sin eso, el comentario dice que quedaba “flotando
  el rectángulo esmerilado en su sitio” (`shell.rs:1932-1934`).
- Se omite durante una captura y en pantalla completa salvo que
  `dibujar_dock_en_completa()`.
- Radio condicional del componente: si está pegado al borde inferior, solo se
  redondean las esquinas superiores (`dock.rs:750-759`). La zona de blur, en
  cambio, usa `R_TARJETA` en las cuatro esquinas. **Deducido:** con el dock
  pegado, la zona desenfoca también las esquinas inferiores, que quedan fuera
  del dock visible; no se nota porque están al borde de la pantalla.

## 4. Tarjetas del sistema (familia `Emergente`)

Todas comparten:

1. `Emergente::formas_cristal()` calcula `(margen, radio)` según la variante
   (`emergente/mod.rs:741-773`).
2. `FormaCristal::con_margen(size, margen, radio)` produce el rect lógico.
3. `emitir_texturas_shell` emite la zona con `FUERZA_CRISTAL` al pintar la
   textura (`backend/mod.rs:2293-2318`).
4. El relleno es `material_fondo` o `material_relleno`.

Márgenes y radios por familia (`emergente/mod.rs:743-769`):

| Familia | Margen | Radio |
|---|---|---|
| Apagar | 0 | `R_DIALOGO_CIRCULAR` |
| Atajos, Compartir, Proyección | 0 / `MARGEN_SOMBRA` | `R_TARJETA` |
| Diálogos (ColorCarpeta, Dialogo, Polkit, Acceso, ElegirApp) | `SOMBRA` | `R_DIALOGO` |
| Acerca, Respuesta, Buscador | 0 | `R_DIALOGO` |
| Popovers (Menú, Apariencia, Calendario, Sonido, Brillo, Energía, Centro, Notificaciones, Red, Bluetooth, Emojis, Portapapeles, Usuarios) | 0 | `R_POPOVER` |

**Deducido:** las tarjetas con margen 0 usan todo el canvas, que puede incluir
la sombra. El shader recorta con el radio, así que la sombra queda fuera del
relleno pero dentro del rect de blur; como el blur es opaco, la sombra se dibuja
encima de una zona esmerilada. No se ha medido si eso produce un halo visible.

**Caso particular: Apagar.** Su forma es un círculo
(`R_DIALOGO_CIRCULAR`), pero la zona de pantalla completa se emite aparte con
radio `6·escala` (`shell.rs:1874-1884`). La tarjeta circular no tiene zona
propia de tarjeta porque su variante está en la lista de pantalla completa.

## 5. Notificaciones

- La tarjeta de notificaciones usa `material_relleno(fondo)` y sus filas
  `material_fondo(color)` (`notificaciones.rs:1452`, `1471`).
- Tiene `FormaCristal` de popover, así que lleva blur detrás.
- El aviso emergente (toast) usa `material_relleno(aviso_fondo())`
  (`toast.rs:1122`) pero **no** tiene zona. Es la diferencia entre la bandeja
  (con blur) y el aviso (sin blur).

## 6. Centro de control y sus tarjetas

`Emergente::Centro` tiene una `FormaCristal` de popover, pero internamente pinta
varias piezas. Algunas usan `material_fondo(p.medio)` (`centro.rs:2743`). La zona
de blur es una sola para todo el popover, no una por tarjeta interna. El motor no
soporta varias zonas por textura: `formas_cristal` devuelve un array de 2 pero
solo se llena el índice 0 (`emergente/mod.rs:772`).

**Deducido:** si una tarjeta interna sobresale del rect del popover, no tiene
blur propio. No ocurre en el diseño actual.

## 7. Launchpad y vista de escritorios

- Ambas devuelven `[None; 2]` en `formas_cristal` (`emergente/mod.rs:744`), así
  que no llevan zona de tarjeta.
- La zona la pone `zonas_cristal_con` a pantalla completa.
- El launchpad además pinta un velo sólido (`emergente/mod.rs:710-712`) y la
  vista de escritorios no (`emergente/mod.rs:713-716`: es una franja, apagar lo
  de debajo la convertiría en otra cosa).
- El launchpad desenfoca con `FUERZA_PANTALLA = 3.0`; la vista de escritorios,
  igual.
- El alfa de la zona sigue `avance_emergente()`, así que el blur entra y sale
  con la animación (`shell.rs:1845`, `1863`).

## 8. Conmutador

- Zona propia calculada por `conmutador_cristal_rect` (`shell.rs:1956-1980`):
  rect de la superficie y `R_TARJETA·escala`.
- Se emite solo con `cristal_activo` y `alfa_tarjeta > 0.001`
  (`backend/mod.rs:790-813`).
- El alfa sigue la entrada de la animación (`alfa_tarjeta`).

## 9. OSD

- Rect calculado desde la superficie del OSD, su tamaño lógico, la escala y el
  zoom (`shell.rs:1888-1899`).
- Radio = mitad del alto: cápsula.
- `alfa = osd_alfa()`, animada.
- Se emite incluso sobre ventanas a pantalla completa (comentario en
  `shell.rs:1886-1887`).

## 10. Superficies sin desenfoque

### Avisos (toasts)

Translúcidos sobre lo que haya, sin blur. En cristal el alfa es 0.76; en opaco
es el color pleno del aviso.

### Píldoras táctiles

Usan `cristal_superficie`, pero no están en `zonas_cristal_con`. El test exige
que en cristal su alfa esté entre 100 y 210 (`tests/cristal.rs:452-458`).

### Isla dinámica

Translúcida con `material_fondo(isla())`, borde de cristal y sin sombra en
cristal. El comentario de `shell.rs:1927-1931` registra la razón: una zona
rectangular mostraba el wallpaper en las esquinas transparentes. La isla es el
caso donde el material se queda “a medias”: tiene el color y el borde del
cristal, pero no el desenfoque.

### Bloqueo

`fondo_campo()` devuelve `material_fondo(card())` en cristal
(`bloqueo.rs:159-170`). `zonas_cristal_con` corta con `self.bloqueo.is_some()`
(`shell.rs:1828-1830`), así que no hay ninguna zona de blur, ni siquiera a
pantalla completa.

**Deducido:** es intencionado: el escritorio está oculto y el fondo de bloqueo
es una imagen propia. Desenfocar “lo de detrás” no tendría sentido.

### UI de captura

`material_relleno` en barra, pastilla y opciones (`captura.rs:940`, `1208`,
`1397`, `1654`). Va delante de todo y no tiene blur. La zona del panel se omite
mientras hay captura (`shell.rs:1910`), para no esmerilar debajo de la barra de
captura.

### Píldora de grabación y anillo de foco

Son elementos de color/textura sin material. La píldora se emite con
`emitir_texturas_shell` (`backend/mod.rs:827-831`), pero su `TexturaShell` no
lleva `cristal` (no se asigna `formas_cristal`).

## 11. Resumen de tratamientos especiales

| Superficie | Tratamiento | Motivo documentado |
|---|---|---|
| Panel | rect desplazado, radio 0 | Llega a los bordes |
| Dock | rect desplazado, radio de tarjeta | Flota y se redondea |
| Apagar/Diálogo/Compartir | pantalla completa, también en Opaco | El velo modal necesita fondo |
| Launchpad | pantalla completa, 1/16, fuerza 3 | Tapar el escritorio de verdad |
| Vista escritorios | pantalla completa solo en cristal | En opaco no hay franja que cortar |
| Isla | sin zona | El rect dejaba ver esquinas |
| Bloqueo | sin zona | El escritorio está oculto |
| OSD | cápsula centrada y escalada | Sigue al zoom y al alfa |
| Conmutador | rect propio | No es una `Emergente` normal |

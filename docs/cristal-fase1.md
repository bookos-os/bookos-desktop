# Refinamiento del cristal en la fase 1

El fallback es una corrección activa. La adaptación tonal y la iluminación del
contorno son prototipos independientes, desactivados de serie. El motor conserva
el wallpaper como fuente, las dos texturas reducidas, cuatro muestras bilineales,
la geometría y el velo actuales. No incorpora refracción ni movimiento nuevo.

## Activación y comparación

Las variables se leen una sola vez al crear `Cristal`. Hace falta reiniciar el
compositor de prueba; cambiar el entorno de una terminal con el compositor ya
abierto no cambia el material.

| Comparación | `BOOKOS_CRISTAL_TONAL` | `BOOKOS_CRISTAL_CONTORNO` |
|---|---|---|
| Esmerilado original | 0 | 0 |
| Solo adaptación tonal | 1 | 0 |
| Solo iluminación del contorno | 0 | 1 |
| Ambos | 1 | 1 |

La adaptación tonal acepta `1`; cualquier otro valor la desactiva. Desde la
fase 1.1, `BOOKOS_CRISTAL_CONTORNO` acepta `1`, `2`, `3` o `4`, que corresponden
a 1×, 2×, 3× y 4× la amplitud inicial. Ausencia, `0` o un valor no admitido
desactivan el contorno. La tabla anterior conserva las comparaciones de la fase 1.
Por ejemplo,
sobre una configuración aislada que ya seleccione Cristal:

```sh
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=1 \
    dbus-run-session -- ./target/debug/bookos-comp
```

En pruebas anidadas deben aislarse también `XDG_RUNTIME_DIR`, `XDG_CONFIG_HOME`,
`XDG_DATA_HOME`, `XDG_PICTURES_DIR` y `BOOKOS_ESCRITORIO`; utilizar un runtime
privado de modo 0700 y el socket absoluto del compositor anfitrión como
`WAYLAND_DISPLAY`. `PIPEWIRE_RUNTIME_DIR=/nonexistent` evita conectar la prueba
con el PipeWire de la sesión. No ejecutar esta orden como sesión DRM para una
comparación visual rápida.

`BOOKOS_SIN_CRISTAL=1` fuerza la ausencia del shader y permite probar el fallback.
Ahora aplica los rellenos opacos existentes, sin guardar `superficies = opaco`.
No es la referencia del esmerilado original: para esa referencia se dejan ambos
prototipos a cero y se mantiene el shader disponible.

El ajuste visible 0–100 conserva íntegra su interpolación, incluido el punto 50.
La paleta, el HIG, las aplicaciones y las animaciones no cambian. El contorno
permanece debajo del velo: su contribución disminuye con el aumento de opacidad
y desaparece donde lo cubre un relleno completamente opaco.

## Archivos y funciones

| Archivo | Cambios |
|---|---|
| `crates/bookos-shell/src/tema.rs` | `aplicar_disponibilidad_cristal` y `cristal`: capacidad efectiva separada de la preferencia |
| `crates/bookos-comp/src/backend/winit.rs` | `run`: comunica el resultado de `Cristal::new` e invalida el material si cambia la disponibilidad |
| `crates/bookos-comp/src/backend/udev.rs` | `run`: mismo contrato de disponibilidad que winit |
| `crates/bookos-comp/src/desenfoque.rs` | `FRAGMENTO`, `Cristal::new`, `PerfilCristal::parametros`, `Desenfoque::new/draw`: óptica, controles internos y uniforms explícitos |
| `crates/bookos-comp/src/shell.rs` | `Surface::new/con_cristal`, `CambiosCristal::actualizar` y `pintar_actividad`: escala óptica, invalidación local y exclusión de la isla |
| `crates/bookos-comp/src/backend/mod.rs` | `componer`, `emitir_texturas_shell`, `combinar_commits_cristal`, `emitir_desenfoque`: perfiles y propagación del daño |
| `crates/bookos-comp/src/multitarea_tactil.rs` | `dibujar`: emisión del fondo de multitarea con perfil sin contorno |
| `crates/bookos-shell/tests/cristal.rs` | Regresión de fallback, recuperación y conservación del ajuste |
| `FUNCIONES.md` | Registro de la corrección y los prototipos |

La disponibilidad comienza habilitada para los consumidores del shell que no
crean un renderer GLES, como ejemplos y greeter. Los dos backends del compositor
la fijan antes de presentar la escena. No se escribe configuración al hacerlo.
La disponibilidad del shader no garantiza la disponibilidad de una textura de
wallpaper; tratar fallos posteriores de subida es un alcance distinto.

La isla conserva su máscara y su apariencia actual: ambos prototipos están
excluidos de su perfil. El asistente mantiene su excepción existente. El fondo
de pantalla completa admite adaptación tonal, pero no contorno: iluminar el
perímetro del monitor introduciría una decoración ajena al material.

## Adaptación tonal

Se usa el promedio RGB `c` de las mismas cuatro muestras. La señal
`Y = dot(c.rgb, (0.2126, 0.7152, 0.0722))` se calcula en el espacio actual del
shader. No es una medición de luminancia relativa ni de contraste WCAG.

Con `S(a,b,x) = smoothstep(a,b,x)`, la adaptación es:

```text
E oscuro = S(0.80, 1.00, Y)
E claro  = 1 - S(0.00, 0.20, Y)
C        = max(c.rgb) - min(c.rgb)
s        = mix(1.32, 1.00, S(0.65, 1.00, C))
vivo     = clamp(mix(vec3(Y), c.rgb, s), 0, 1)
A        = 0.14 + 0.06 * E
fondo    = mix(vivo * tinte, vec3(tema_claro), A)
```

`tinte` sigue siendo 1 en claro y 0.85 en oscuro. `tema_claro` es un uniform
independiente; no se deduce del tinte. Sin prototipo se conservan `s = 1.32` y
`A = 0.14` en Cristal; la ruta de Opaco mantiene su adaptación original nula.

El incremento de mezcla está limitado a seis puntos porcentuales y solo comprime
el extremo contrario al tema. La saturación vuelve gradualmente al color
muestreado cuando el croma es muy alto, para no amplificar tanto canales que
acabarían recortados. Los umbrales y amplitudes son parámetros experimentales,
no valores calibrados mediante mediciones perceptivas. `smoothstep` evita saltos
en sus umbrales; no hay historia temporal, sondeo ni lecturas GPU→CPU.

## Contorno direccional

El SDF y su máscara permanecen iguales. Su normal exterior se obtiene de forma
analítica a partir del rectángulo redondeado. La dirección fija de iluminación es
`normalize((-1,-3))`, hacia arriba y ligeramente a la izquierda.

Con `z = -distancia_sdf / escala`, medido hacia dentro en unidades lógicas:

```text
banda  = S(1.00, 1.75, z) * (1 - S(1.75, 4.00, z))
L      = dot(normal, normalize((-1,-3)))
realce = banda * max( L, 0) * (0.035 claro / 0.045 oscuro)
sombra = banda * max(-L, 0) * (0.030 claro / 0.020 oscuro)
color  = mix(fondo, blanco, realce) * (1 - sombra)
```

La banda empieza después del primer lógico, reservado al borde uniforme del
shell (`tema::cristal_borde`). No se sustituye ese token ni se añade otro trazo
coincidente. El color óptico se calcula antes de la mezcla con el velo, sin
modificar el alfa de cobertura, las regiones opacas o el tamaño del elemento.
El refuerzo es deliberadamente pequeño porque el borde existente ya separa la
superficie; todavía necesita valoración visual para su posible activación habitual.

## Invalidación y coste

Los prototipos son inmutables durante la vida del renderer. El tema sigue entrando
en la firma global; se añaden radio y fuerza de las zonas comunes. Para formas asociadas a texturas, un
contador local cambia al variar el radio lógico. Se suma al contador global del wallpaper/material antes
de emitir el elemento. Una geometría idéntica con iguales propiedades conserva
el commit. Posición, tamaño, escala de la geometría y alfa siguen bajo el seguimiento de
Smithay por salida. El contador local no almacena escala física: alternar dos
salidas con distinta escala no debe simular cambios del material.

Los cálculos usan las texturas, identificadores y cuatro lecturas existentes. No
se añaden render targets, pasadas, resolución, temporizadores ni realimentación
del estado óptico. El contorno añade aritmética SDF/normal y la adaptación añade
aritmética RGB. No se deduce de esto un ahorro ni un coste despreciable: hace
falta comparar tiempo GPU y potencia con la misma carga.

Los tests de contraste existentes siguen comprobando el shell sobre fondos
teóricos. No validan automáticamente todos los píxeles del shader, todos los
acentos ni todo contenido posible bajo la superficie.

## Verificación realizada

Pruebas del 29 de noviembre de 2026, en debug con dependencias optimizadas según
el perfil existente, sin instalar dependencias:

```sh
cargo build --offline -p bookos-comp
XDG_RUNTIME_DIR=/tmp/bookos-cristal-fase1/runtime-tests \
    cargo test --offline -p bookos-comp --bin bookos-comp -- --test-threads=1
cargo test --offline -p bookos-shell --lib -- --test-threads=1
cargo test --offline -p bookos-shell --test cristal --test panel
cargo clippy --offline -p bookos-comp -p bookos-shell --all-targets
cargo fmt --all -- --check
```

- Compositor: 390 tests pasados, incluidos perfiles independientes, exclusión de
  Opaco/isla, invalidación por radio y combinación de commits de fondo/forma.
- Biblioteca del shell: 568 tests pasados.
- Integración de cristal: 7 tests pasados. Panel: 59 tests pasados.
- Build y Clippy terminan correctamente; quedan advertencias preexistentes.
- El chequeo global de formato falla por diferencias existentes. Se ha aplicado
  formato a las adiciones sin reformatear los cambios locales ajenos.
- Un primer intento necesitó un runtime temporal con escritura para el test del
  lanzador de terminal. Otro intento paralelo falló intermitentemente en
  `ajustes::pruebas::con_python_cuenta_el_script` al identificar el proceso
  Python; la ejecución final completa en serie pasa. No se modificó ese código
  ni su test.

La ejecución visual se hizo con GLES real en el backend anidado sobre la sesión
Wayland anfitriona, con configuraciones, datos y buses aislados en `/tmp`. Las
capturas son de la salida del compositor, no de ejemplos del shell ni de una
reconstrucción de su apariencia.

| Escenario | Evidencia |
|---|---|
| Original, tonal, contorno y ambos | 160 capturas: 4 combinaciones × 2 temas × 4 fondos × 5 niveles de transparencia |
| Fondos difíciles | Blanco casi puro, negro casi puro, verde saturado y patrón con franjas RGB, gradiente y detalle fino |
| Escala fraccionaria | Matriz anterior a escala 1.75, con panel, dock y centro de control abierto |
| Fallback, ahorro y Opaco | 6 capturas adicionales, claro y oscuro, con ambos prototipos solicitados |
| Wallpaper de BookOS | 8 capturas adicionales a escala 2: referencia y ambos prototipos, temas claro/oscuro, escritorio y centro de control; aviso real de prueba visible en oscuro |
| Cambio de tema y wallpaper | Realizados en caliente durante los recorridos, conservando abierta la tarjeta del centro de control |
| Reposo | Espera final de 11 segundos en los recorridos con prototipos; hay intervalos de métricas sin dibujos continuos, incluidos intervalos de `fps=0.2` y `fps=0.4` con ambos; la referencia natural registra `fps=0.0` |

Se inspeccionaron hojas de contacto, las capturas con wallpaper de BookOS y
ampliaciones de las esquinas. El contorno resulta muy discreto; no se observan
halos exteriores en esas ampliaciones. Esto no certifica todos los radios,
controladores, monitores ni estados de animación.

Una muestra del panel oscuro sobre fondo casi blanco, a transparencia 100,
pasa de RGB `(106,107,108)` a `(100,101,102)` al activar adaptación tonal. En las
muestras comprobadas se conserva el wallpaper exterior, el panel a transparencia
0 y el tono medio del patrón. Con ausencia de shader y con ahorro, las muestras
de panel y tarjeta coinciden con Opaco, y el fichero aislado conserva
`superficies = cristal`. Son comprobaciones puntuales de píxeles, no pruebas
exhaustivas de contraste.

Las capturas y sus manifiestos están en
`/tmp/bookos-cristal-fase1/matriz/`. Cada subcarpeta incluye `manifest.json`,
configuración, guion y `sesion.log`. Las comparaciones preparadas son:

- `comparacion-bookos.jpg`: referencia frente a ambos prototipos, escala 2.
- `contornos-ampliados.png`: esquina de la tarjeta, ampliación sin interpolar.
- `original-contacto.jpg`, `tonal-contacto.jpg`, `contorno-contacto.jpg` y
  `ambos-contacto.jpg`: matriz de fondos y transparencias.
- `comprobaciones.txt`: resultado de las comprobaciones puntuales de píxeles.

Los scripts de esta ejecución están en `/tmp/bookos-cristal-fase1/visual.sh`,
`natural.sh` y `cambiar_visual.py`. No forman parte de la sesión instalada.
El brillo del panel era 160 al inicio; al terminar se leyó 100 y se restauró
a 160 mediante `logind`, usando la misma API que el escritorio. Los logs anidados
registran advertencias del agente Polkit ya existente y salida `BrokenPipe` al
cerrar el backend; los recorridos alcanzaron `fin` y generaron sus capturas.

## Pendientes y límites

No hay comparación calibrada de tiempo GPU, potencia, autonomía o presentación a
60/120 Hz en DRM/KMS. Los tiempos de estos recorridos incluyen recarga de
configuración, capturas y otras tareas de desarrollo; no sirven para atribuir
una mejora de rendimiento al material. El pump ocioso de winit sigue existiendo;
no se ha cambiado su temporizador ni se ha demostrado reposo sin despertares.

Se han abierto/cerrado emergentes y cambiado tema/fondo, pero las capturas
estáticas no certifican estabilidad en cada fotograma del movimiento. Falta una
revisión temporal específica de gestos, relevo de isla y varias salidas con
escalas diferentes. La isla queda excluida de los prototipos también en el test
de perfiles. Los tests de notificaciones cubren claro/oscuro; la captura real
adicional del aviso corresponde al tema oscuro.

La evaluación perceptiva final y la medición de contraste sobre el resultado
GLES compuesto siguen pendientes. Ambos prototipos permanecen desactivados de
serie hasta decidir si su contribución justifica su coste medido. No se han
modificado HIG, aplicaciones, paleta, radios, distribución, animaciones ni
preferencias persistentes de la sesión del usuario. No se han hecho commits.


## Calibración perceptiva de la fase 1.1

La variable interna `BOOKOS_CRISTAL_CONTORNO` permite comparar cuatro amplitudes
sin cambiar el material guardado. El valor `1` conserva la implementación de la
fase 1; `2`, `3` y `4` multiplican sus coeficientes de realce y sombra por el
factor indicado. No se modifica la dirección de luz, la banda de 1–4 lógicos,
el SDF, la cobertura, el borde del shell, la adaptación tonal ni el fallback.
Los prototipos siguen desactivados por defecto y la isla queda excluida.

```sh
# Referencia tonal sin iluminación del contorno
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=0
# Cuatro variantes, manteniendo idéntica adaptación tonal
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=1
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=2
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=3
BOOKOS_CRISTAL_TONAL=1 BOOKOS_CRISTAL_CONTORNO=4
```

Estas asignaciones describen el entorno que debe acompañar al lanzamiento del
compositor aislado, según el procedimiento anterior. No modifican un compositor
que ya esté ejecutándose.

### Atenuación y orden de composición

Para el RGB premultiplicado del shell `S`, su alfa `a` y el fondo óptico `B`,
la composición actual es `C = S + (1-a)·B`. Con el mismo contenido y alfa,
`ΔC = (1-a)·ΔB`. Los porcentajes siguientes proceden de los tokens del shell;
no son mediciones de contraste ni de energía.

| Superficie | Transparencia 0 | 25 | 50 | 75 | 100 |
|---|---|---|---|---|---|
| Tarjeta, contribución del shader | 0 % | 12 % | 24 % | 24,5 % | 25 % |
| Panel, contribución del shader | 0 % | 18 % | 36 % | 44 % | 52 % |
| Dock claro, contribución del shader | 0 % | 13 % | 26 % | 38 % | 50 % |
| Dock oscuro, contribución del shader | 0 % | 14 % | 28 % | 39 % | 50 % |

El patrón de realce no produce un incremento RGB fijo: mezcla hacia blanco y
por tanto dispone de menos margen sobre un fondo ya claro. La sombra multiplica
el color y dispone de menos margen sobre uno ya oscuro. El incremento final es lineal en la intensidad antes de cuantizar: realce y
sombra ocupan orientaciones opuestas y no actúan simultáneamente en un píxel.
El resultado se cuantiza al capturar en RGBA8; las diferencias medidas entre
imágenes no tienen por qué ser múltiplos enteros exactos de 1×.

Se conserva el orden de composición. La textura CPU del shell contiene relleno,
borde y controles ya rasterizados juntos. Colocar una iluminación por encima de
toda esa textura podría alterar los controles que queden cerca de su perímetro.
Intercalarla después del relleno y antes del contenido requeriría separar esas
capas o disponer de una máscara fiable del contenido. Ese cambio excede una
calibración de amplitud y no se introduce sin demostrar que es necesario.

El contorno empieza después del primer lógico, reservado al borde existente. No se dibuja otra línea
en `tema::cristal_borde()`. A transparencia 0, un relleno totalmente opaco sigue
ocultando el prototipo; no se fuerza una iluminación artificial por encima.

### Archivos y parámetros de la calibración

En `crates/bookos-comp/src/desenfoque.rs`:

- `IntensidadContorno::desde_valor/factor` limita la experimentación a apagado y
  cuatro amplitudes explícitas, conservando el significado de `=1`.
- `Cristal::new` lee la intensidad una vez al crear el renderer.
- `Desenfoque::draw` envía `intensidad_contorno` como uniform constante.
- `FRAGMENTO` multiplica realce y sombra por ese uniform. El máximo coeficiente
  de realce es 0,18 en oscuro y 0,14 en claro; el de sombra, 0,08 y 0,12.
- Los tests cubren parseo, compatibilidad de 1× y exclusión de isla, fondo y
  Opaco para todas las intensidades, además de la adaptación tonal independiente.

La intensidad es inmutable durante la vida del renderer. No necesita un nuevo
contador de daño, temporizador, pasada ni textura. Comparar intensidades exige
reiniciar el compositor de prueba. No hay ajustes visibles nuevos.

### Medición de la fase 1.1

La comparación utiliza la adaptación tonal activa en todas las variantes. La
referencia `0` solo desactiva el contorno. Se han generado 50 capturas del patrón
de detalle a escala 1.75: 5 intensidades (incluido apagado), 2 temas y los niveles
de transparencia 0, 25, 50, 75 y 100.

Se mide la diferencia absoluta máxima por canal RGB respecto a esa referencia
en el perímetro completo de la tarjeta del centro de control. La región física
es `(2250,70)–(2866,984)`, con una banda de evaluación de 20 píxeles hacia dentro,
libre de texto y controles. No se incluyen reloj, cursor ni valores vivos.

| Intensidad | Oscuro al 50 % | Claro al 50 % | Oscuro al 100 % | Claro al 100 % |
|---|---|---|---|---|
| 1× | 2 | 2 | 2 | 2 |
| 2× | 4 | 3 | 4 | 3 |
| 3× | 6 | 4 | 6 | 4 |
| 4× | 8 | 5 | 8 | 6 |

Las unidades son niveles de código RGB de 0 a 255, no contraste perceptivo ni
WCAG. La medición abarca el perímetro y la sombra inferior; no es la misma región
que la esquina superior de `contornos-ampliados.png`, donde se observaron 2/1.

En los diez casos de 1×, el perímetro coincide exactamente con las capturas de
la fase 1 que ya tenían adaptación tonal y contorno: diferencia máxima 0. En los
40 pares de 1×–4× se conservan las muestras comprobadas de wallpaper, contenido,
filo existente y relleno interior fuera de la banda. Tampoco aparecen cambios en
el margen exterior rectangular de la tarjeta. A transparencia 0, la diferencia
en todo el perímetro evaluado es 0 en las cuatro intensidades.

Los scripts, capturas completas y datos quedan en `/tmp/bookos-cristal-fase11/`:

- `escala-1.75/x0` a `x4`: manifiestos, configuración, logs y capturas del patrón.
- `escala-2.0/x0` a `x4`: comparación con los wallpapers de BookOS al nivel 50.
- `mediciones.json` y `mediciones.txt`: resultados por tema, transparencia e
  intensidad, incluido p95 entre píxeles cambiados y compatibilidad con fase 1.
- `analizar.py`: región evaluada y comprobaciones reproducibles de píxeles.
- `contornos-50-ampliacion-1.png` y `contornos-100-ampliacion-1.png`: recortes con
  un píxel de imagen por píxel del archivo, sin realzar el contraste.
- Las versiones `ampliacion-4.png` utilizan vecino más próximo para inspección.

La compilación termina correctamente. Pasan 391 tests del compositor, los 7 de
cristal y los 59 del panel (457 en total). Clippy termina con advertencias
preexistentes y `cargo fmt --all -- --check` sigue detectando diferencias de
formato existentes fuera de las adiciones. `git diff --check` no señala errores.
No se han instalado dependencias ni se han hecho commits. Estas pruebas no
establecen un coste GPU ni una mejora energética; no se han medido 60/120 Hz en
DRM/KMS.

Además se han capturado diez escenas con los wallpapers claro y oscuro de
BookOS a escala 2 y transparencia 50: referencia tonal y los cuatro contornos.
Las capturas completas se conservan como `bookos-oscuro-1x.png` a
`bookos-claro-4x.png` en el mismo directorio temporal. El montaje
`bookos-contornos-nativos.png` muestra las esquinas sin redimensionar;
`bookos-contexto-1x-4x.jpg` muestra su relación con el escritorio completo,
reducido para comparación. Los campos vivos del centro de control pueden variar
entre sesiones y quedan fuera de las mediciones del contorno.

La valoración visual de estos recortes favorece 4× como candidato de evaluación:
2× sigue muy próximo a la referencia y 3× aporta menos separación en claro. A 4×
el cambio se distingue mejor en la banda interior sin perder el centro plano y
esmerilado; en las escenas revisadas no se aprecia una línea exterior nueva ni
aspecto de neón. Es una elección provisional, no una certificación perceptiva ni
un nuevo valor por defecto. Conviene valorar los PNG completos al 100 % en el
panel de referencia antes de decidir su activación habitual.

Se recomienda mantener el orden actual en esta calibración. En las tarjetas al
50, la ganancia 4 compensa aproximadamente la pérdida de amplitud del velo
(`4·0.24 = 0.96`) sin reorganizar la textura del shell. Esto no equivale en todos
los colores a componer por encima del velo: el color de partida y el margen
hacia blanco/negro serían diferentes. No se introduce una compensación dinámica
`1/(1-a)`: cerca de opacidad total crecería sin límite y alteraría el significado
del ajuste de transparencia.

El brillo leído antes y después de los recorridos es 100. Los casos finales se
ejecutaron individualmente después de que dos lanzadores de varios casos
terminasen con señal 143; cada sesión utilizada llegó a `fin` y generó su
manifiesto completo. Los logs conservan el `BrokenPipe` de cierre del backend
anidado ya observado en fase 1. La revisión cubre estas superficies y fondos;
queda pendiente la evaluación subjetiva en el equipo de referencia y una
medición independiente de coste GPU/energía en la sesión DRM.

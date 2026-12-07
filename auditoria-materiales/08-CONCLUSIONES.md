# Conclusiones

## 1. Qué funciona bien

### 1.1. Dos materiales, un solo interruptor y ningún estado intermedio

`Superficies::{Opaco, Cristal}` (`config.rs:111-118`) con `tema::cristal()` como
única fuente (`tema.rs:286-288`). El cambio es en caliente, sin reiniciar, y las
apps no se enteran. Es exactamente la separación que pide el HIG §6
(`HIG-IA.md:127-128`).

### 1.2. El material es del escritorio, no de las apps

No hay ninguna ruta por la que una app pueda leer o imponer el material. El
cristal vive en `bookos-shell` (relleno) y `bookos-comp` (desenfoque). Las apps
solo reciben la paleta, que no depende del material. Esto evita el error clásico
de que cada app reinvente su propio “glass”.

### 1.3. El coste por fotograma es bajo y predecible

La textura que se desenfoca es el wallpaper, no el framebuffer. Eso hace que el
cristal no se recalcule al mover ventanas, reproducir vídeo o hacer scroll. El
shader son cuatro lecturas bilineales sobre una textura de 1/8 o 1/16. Las
texturas retenidas son ~395 KiB a 2880×1800 frente a ~19,8 MiB del fondo
original. Es una decisión de arquitectura acertada para un escritorio que quiere
ser fluido sin GPU dedicada.

### 1.4. Hay mecanismos reales de ahorro

- `opaque_regions` permite a Smithay saltarse lo tapado
  (`desenfoque.rs:676-719`).
- La firma del cristal evita commits innecesarios (`backend/mod.rs:640-673`).
- Efectos reducidos y alto contraste apagan el material por completo.
- La textura se reutiliza si el tamaño no cambia
  (`desenfoque.rs:267-279`).
- El fondo se reduce y suaviza en un hilo aparte
  (`fondo.rs:866-910`).

### 1.5. La geometría se hereda del componente

El material no inventa radios ni tamaños: `FormaCristal` toma el rect y el radio
de la superficie (`tema.rs:1308-1335`, `emergente/mod.rs:741-773`). Eso mantiene
la tabla cerrada de radios del HIG §4 y evita que el cristal “flote” fuera de la
tarjeta.

### 1.6. Hay tests de contraste y de opacidad

`tests/cristal.rs` comprueba:

- que el material cambia en caliente en tarjetas, menús, avisos y captura;
- que el alfa del panel/dock/superficie es translúcido en cristal y 1 en opaco;
- que el texto cumple 4,5:1 en peores casos teóricos;
- que alto contraste y efectos reducidos devuelven todo a opaco;
- que la transparencia 0–100 es monótona y a 0 % da 255.

No es una suite visual, pero cubre las invariantes que se pueden comprobar sin
pantalla.

### 1.7. El ajuste de transparencia conserva el punto medio

La fórmula `opacidad_cristal` está diseñada para que 50 % sea el aspecto
histórico y los extremos respeten cada superficie (`tema.rs:270-279`). Es una
buena decisión de compatibilidad: los usuarios existentes no ven cambiar nada al
actualizar.

### 1.8. La estética se mantiene

No hay refracción, ni brillos especulares, ni ruido, ni bordes luminosos. El
cristal es un esmerilado sobrio con un filo de 1 px y un tinte de acento al
14 %. Es coherente con el acabado tipo Sonoma que se pide conservar.

## 2. Limitaciones

### 2.1. No desenfoca lo que hay detrás

Es la limitación principal. El shader muestrea el wallpaper
(`backend/mod.rs:489-495`, `1179-1190`), no el framebuffer. Una ventana detrás
del dock, del panel o de una tarjeta no aporta color al cristal. Los comentarios
de `desenfoque.rs:1-27` y `541-544` describen una copia del framebuffer que no
existe.

**Efecto visible:** el cristal se lee como “wallpaper esmerilado”, no como
“cristal sobre la ventana”. En un escritorio con ventanas grandes, el panel y el
dock no reaccionan a lo que tapan.

**Por qué puede ser aceptable:** el HIG solo exige que el texto mantenga
contraste “sobre el fondo real” (`HIG-IA.md:128`) y que el desenfoque nunca sea
necesario para leer (`HIG-IA.md:129`). No exige *backdrop blur* real. Un
wallpaper esmerilado cumple el contrato visual si el diseño acepta que el cristal
no sea reactivo.

### 2.2. El tinte no se adapta a la luminancia

`TINTE = 0.85` en oscuro, `1.0` en claro, `adaptacion = 0.14` constante
(`desenfoque.rs:147-153`, `793-809`). Sobre un wallpaper casi blanco en tema
oscuro, el 15 % de oscurecimiento más el 14 % hacia negro puede no bastar; sobre
uno casi negro en tema claro, el 14 % hacia blanco puede lavar. El HIG ya lo
registra como pendiente y pide medición antes de declarar fallo
(`HIG-IA.md:318`).

### 2.3. La transparencia no cambia el desenfoque

El ajuste 0–100 solo reescala el alfa del velo (`tema.rs:270-279`). No toca
`PASO`, `NIVEL`, `TINTE` ni `adaptacion`. A 100 % se ve más wallpaper borroso,
no más contenido nítido. A 0 % se paga el blur completo bajo un velo opaco
porque no hay *early-out*.

**Efecto de producto:** el usuario que sube la transparencia esperando “ver a
través” verá más fondo, no más ventanas. Puede ser una sorpresa; el nombre
“Transparencia del cristal” no distingue entre transparencia del velo y del
desenfoque.

### 2.4. Hay superficies translúcidas sin desenfoque

Avisos, píldoras táctiles, isla, bloqueo y UI de captura usan los colores del
cristal pero no tienen zona de blur:

- Avisos: `toast.rs:1122`.
- Píldoras: `tests/cristal.rs:452-458`.
- Isla: `actividad.rs:1721`, con el motivo documentado en
  `shell.rs:1927-1931` (el rect dejaba ver esquinas).
- Bloqueo: `bloqueo.rs:159-170` y corte en `shell.rs:1828-1830`.
- Captura: `captura.rs:940`.

**Consecuencia:** el material no es uniforme. La misma tarjeta puede tener blur
en el centro de control y no tenerlo en un aviso. El usuario no ve una regla
clara de cuándo hay esmerilado.

### 2.5. La documentación interna está desfasada

| Documento | Dice | Código |
|---|---|---|
| `desenfoque.rs:12-16` | “se copia la franja del framebuffer”, “nueve muestras” | Copia el wallpaper; 4 muestras |
| `desenfoque.rs:541-544` | “se dibuja después de las ventanas —de ahí saca lo que desenfoca—” | Se dibuja delante de las ventanas y muestrea el wallpaper |
| `desenfoque.rs:564-568` | “El panel y el dock van a 1” | Pasan `FUERZA_CRISTAL = 2.0` |
| `shell.rs:206-211` | “Tres veces el paso del panel. Con 1 —el mismo cristal que la barra—” | El panel es 2, no 1 |
| `shell.rs:1866-1868` | “En `opaco`, el desenfoque queda tapado entero y no se calcula” | La zona de diálogo se emite también en opaco |

Ninguna de estas discrepancias rompe el contrato del HIG, pero engañan a quien
lea el código para entender el material. Deben corregirse antes de que alguien
construya encima.

### 2.6. Duplicación de la fórmula de opacidad

Rust (`tema.rs:270-279`) y JavaScript (`desktop.js:264-273`) implementan la
misma interpolación por separado. Un cambio en los pares `(normal, minima)` o en
la forma de la curva deja la vista previa mintiendo. No hay test cruzado.

### 2.7. La vista previa no cubre todas las superficies

Solo pinta `--material-barra`, `--material-dock` y `--material-aviso`. No cubre
`cristal_superficie` (OSD, launchpad, píldoras, conmutador) ni `material_fondo`
en tarjetas. El usuario ajusta a ciegas para esas superficies.

### 2.8. No hay presupuesto de rendimiento verificado

No se puede afirmar que el material cumpla 16,7 ms a 60 Hz. Los únicos datos son
comentarios (23 ms en Apariencia, 32 ms en la isla) que, si son ciertos, indican
que el cuello de botella está en la rasterización CPU del shell, no en el shader.

### 2.9. El radio del dock pegado no coincide con la zona

El dock pegado redondea solo arriba (`dock.rs:750-759`), pero la zona usa
`R_TARJETA` en las cuatro esquinas (`shell.rs:1948`). No se ha medido si el blur
asoma por las esquinas inferiores; en el borde de la pantalla probablemente no se
ve.

### 2.10. El material Opaco no es del todo opaco en los diálogos

Abrir apagar/diálogo/compartir con material Opaco emite una zona de desenfoque a
pantalla completa con fuerza 1.0 (`shell.rs:1870-1885`). Es una excepción
deliberada para el velo modal, pero contradice el comentario de que en Opaco “no
se calcula”.

## 3. Vías de investigación

No son propuestas de implementación; son preguntas que la auditoría deja
abiertas y que requerirían decisión de producto y medición.

### 3.1. Backdrop blur real con damage

Investigar si se puede copiar solo la región dañada del framebuffer y
desenfocarla, en lugar del wallpaper. El compositor ya tiene *damage tracking*
por salida (`backend/udev.rs:93-112`). El reto es el orden: el cristal se dibuja
delante de las ventanas, así que para leerlas habría que componerlas primero en
un render target intermedio, o mover el cristal detrás y usar una máscara.

**Pregunta:** ¿el diseño quiere cristal reactivo o wallpaper esmerilado? Si la
respuesta es lo segundo, este punto se cierra y se corrige la documentación.

### 3.2. Tinte adaptativo por luminancia

Calcular la luminancia media del trozo de wallpaper detrás de cada zona (ya se
conoce `detras_de`) y ajustar `tinte`/`adaptacion`. El coste sería una lectura
de la textura reducida o un promedio por zona al cambiar el fondo. Permitiría
cerrar el pendiente del HIG (`HIG-IA.md:318`).

**Pregunta:** ¿se corrige en el shader con un uniform por zona o se precalcula
por superficie al cambiar el fondo?

### 3.3. Separar “transparencia del velo” de “intensidad del desenfoque”

Hoy un solo slider controla el alfa. Se podría añadir un segundo eje (fuerza o
radio) o renombrar el actual para que el usuario sepa qué cambia. Requiere
decisión de producto y revisar el HIG §6.

### 3.4. *Early-out* a opacidad total

Si `opacidad_cristal(...) == 1.0`, no emitir la zona. Ahorra el blur a 0 % sin
cambio visual. Es la optimización más simple y segura de todas.

### 3.5. Máscara de blur para la isla y las píldoras

El shader ya tiene SDF de rectángulo redondeado. La isla necesita una máscara con
su geometría exacta (squircle, radio 10 cerrada / 26 abierta). Se podría pasar
una textura de máscara o una lista de rectángulos. El comentario de
`shell.rs:1927-1931` ya deja la puerta abierta.

### 3.6. Unificar la lista de zonas

Hoy hay tres fuentes: `zonas_cristal_con` (panel, dock, OSD, pantalla completa),
`formas_cristal` de cada emergente, y `conmutador_cristal_rect`. Unificarlas en
una sola descripción por superficie reduciría el riesgo de que una superficie
nueva se olvide del blur (como les pasa a avisos, isla y píldoras).

### 3.7. Fuente única para la fórmula de opacidad

Generar el CSS de vista previa desde Rust (por ejemplo, publicando los pares en
`GetConfig`) o comparar ambos en un test. Elimina la deriva.

### 3.8. Medir de verdad

Instrumentar:

- tiempo de GPU por zona con `GL_EXT_disjoint_timer_query` si está disponible;
- fotogramas perdidos durante la apertura del launchpad y el conmutador;
- consumo en reposo con y sin cristal;
- coste de `reducir_rgba` y `suavizar_para_pantalla` con un 4K.

Con equipo, GPU, resolución, escala, Hz, tema y alimentación anotados, como pide
`HIG-IA.md:299`.

## 4. Información que falta

| Dato | Por qué hace falta |
|---|---|
| Decisión de producto: wallpaper vs backdrop | Determina si 2.1 es una limitación o el diseño correcto |
| Capturas reales del cristal sobre fondos difíciles | El HIG exige medir antes de declarar fallo de contraste |
| Perfil de hardware mínimo admitido | Sin él no se puede juzgar el presupuesto de 16,7 ms |
| Tiempos de GPU del shader | No existen en el repo |
| Consumo con y sin cristal | No existe en el repo |
| Pruebas con lector de pantalla sobre superficies de cristal | El HIG §11 lo pide; no hay evidencia |
| Pruebas de texto al 200 % sobre panel y tarjetas | El HIG §16.2 lo pide; no hay evidencia |
| Comportamiento con escala fraccionaria en todas las superficies | Solo hay comentarios sobre 1,75 en el panel/dock |
| Si `TINTE = 0.85` se eligió por medición o por prueba visual | El comentario dice que 0,55 era “casi negro”, pero no hay datos |
| Si la isla debe llevar blur | El comentario deja la decisión “para cuando el blur admita máscara” |
| Si la transparencia debe afectar al desenfoque | El nombre del ajuste es ambiguo |

## 5. Veredicto

El motor de materiales está **bien construido para lo que hace**: dos materiales
conmutables, coste bajo, aislamiento de las apps, geometría heredada y
mecanismos de ahorro reales. La deuda principal no es de implementación sino de
**honestidad documental y de alcance**:

1. El cristal no desenfoca el contenido; desenfoca el wallpaper. Los comentarios
   dicen otra cosa.
2. El tinte es constante y el HIG ya lo sabe.
3. La transparencia solo mueve el velo, no el blur.
4. Cinco familias de superficies tienen color de cristal pero no blur.
5. No hay medición de rendimiento ni de contraste real.

Ninguno de estos puntos impide que el escritorio se vea coherente y cumpla el
contrato de accesibilidad que se ha podido comprobar. Todos afectan a lo que se
puede prometer sobre el material. La auditoría no propone sustituciones
estéticas: el acabado actual se mantiene. Propone, como mucho, cerrar las
discrepancias entre lo que el código hace, lo que los comentarios dicen y lo que
el HIG espera.

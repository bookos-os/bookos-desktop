# Composición del borde de Cristal y viabilidad del desenfoque de ventanas

## Prototipos de composición

Los tres prototipos están desactivados por defecto. El selector interno
`BOOKOS_CRISTAL_COMPOSICION` se lee una vez por proceso. No es un material nuevo,
no se guarda en `panel.conf` y no cambia el HIG ni la paleta.

| Valor | Tratamiento |
|---|---|
| `A` | Contorno GLES anterior a 3×, por debajo del velo |
| `B` | Sustituye el filo uniforme por un borde direccional, después del velo y antes de los controles |
| `C` | El mismo borde de B, más una transición interior de espesor aparente |
| Sin selector | Conserva el comportamiento previo y el selector de intensidad de fase 1.1 |

Para comparar con idéntica adaptación tonal, iniciar el compositor aislado con
`BOOKOS_CRISTAL_TONAL=1`, `BOOKOS_CRISTAL_CONTORNO=0` y el selector A, B o C.
Los tres requieren una configuración que seleccione Cristal. A fuerza 3× aunque
quede otra intensidad anterior en el entorno. B y C desactivan explícitamente
el contorno GLES antiguo: no se suman ambos efectos. Para desactivar todos los
contornos, quitar el selector de composición y dejar la intensidad antigua a 0.

La integración B/C de este prototipo se aplica al contenedor común
`control::tarjeta` y al dock. Las superficies con contenedores personalizados
no se han migrado. El panel sin ese borde flotante y la isla conservan su
tratamiento propio; la isla tampoco recibe el contorno GLES de A. Este alcance
permite evaluar el cambio de composición antes de extenderlo a todos los
contenedores particulares del escritorio.

## Orden de pintado y borde único

Iced rasteriza el fondo y el borde del contenedor antes de dibujar a sus hijos
(`iced_widget::container::draw`). El nuevo widget decorador se sitúa como hijo
inmediato y delega layout, estado, entrada, foco y overlays al contenido original.
El orden CPU es:

```text
relleno/velo del contenedor
  → borde óptico y transición interior (solo B/C)
  → contenido y controles originales
```

La composición GLES sigue mezclando la textura RGBA del shell sobre el wallpaper
esmerilado, como antes. La óptica B/C ya está incluida en esa textura, por encima
del velo: no sufre su factor de atenuación del 76 %. Aún conserva su propia
opacidad y el alfa global de la animación. No se añade una pasada GLES, FBO,
captura del fondo ni lectura GPU→CPU para B/C.

El borde uniforme anterior se hace transparente únicamente en los contenedores
que reciben el nuevo decorador. Se conserva su anchura de 1 lógico y su radio;
no se dibuja debajo otro filo visible. `tema::cristal_borde()` permanece intacto:
aporta el color y el alfa originales al nuevo tratamiento y sigue disponible
sin cambios para las superficies no migradas.

B usa un único trazo de 1 lógico, desplazado medio lógico hacia dentro como el
borde de iced. Los arcos SVG heredan los cuatro radios existentes, incluidos los
radios inferiores nulos del dock pegado. Un gradiente axial estático va de blanco
arriba/izquierda, pasa por el color del token y llega a negro abajo/derecha.
El alfa es el del token original: 0,14 en claro y 0,23 en oscuro. No se ha vuelto
a multiplicar arbitrariamente la intensidad del shader. El gradiente axial es
una aproximación de iluminación, no una simulación óptica física.

C conserva ese mismo filo y añade seis bandas interiores contiguas de medio
lógico, desde profundidad 1 hasta 4. Sus centros son `1,25 + 0,5·i` y su opacidad
`alfa_del_borde · 0,5 · (1 - i/6)²`, para `i = 0..5`. La transición se debilita
hacia el centro, no genera una línea exterior y no utiliza un filtro de blur.
Los hijos se pintan después de toda la decoración: incluso un control que llegue
al canto no recibe una iluminación superpuesta.

## Implementación y coste de los prototipos

- `crates/bookos-shell/src/tema.rs`: selector de composición de desarrollo.
- `crates/bookos-shell/src/contorno.rs`: decorador de pintado, arcos, gradiente,
  transición y caché acotada de 16 geometrías/temas.
- `crates/bookos-shell/src/emergente/control.rs`: integración en la tarjeta común.
- `crates/bookos-shell/src/dock.rs`: integración con sus radios y padding originales.
- `crates/bookos-shell/src/lib.rs`: registro del módulo privado.
- `crates/bookos-comp/src/desenfoque.rs`: selección excluyente entre A y B/C.

La caché conserva referencias a SVG por tamaño, cuatro radios, color/alfa y modo.
El renderer ya rasteriza y cachea SVG a la escala efectiva. Se utilizan cuatro
tiras no solapadas que incluyen los arcos y dejan fuera el centro de la tarjeta;
así no se mezcla una imagen transparente de toda su área. En C son varios trazos
dentro de esas imágenes cacheadas, no varias pasadas del compositor GLES.

El coste añadido es CPU al crear/rasterizar la decoración y mezclar las tiras
cuando el shell necesita repintarse. La textura resultante sigue moviéndose y
fundiendo por los mecanismos GLES existentes. No hay temporizador nuevo, trabajo
en reposo provocado por el contorno ni cambios en el algoritmo de esmerilado.
La reducción del área de las imágenes no demuestra un ahorro energético: falta
medir el coste de esta ruta en condiciones comparables, sobre todo durante
repintados de contenido y cambios de tamaño.

## Estudio de viabilidad del desenfoque de ventanas

Este apartado es un estudio. No se ha implementado captura ni desenfoque del
contenido de las ventanas. La fuente actual de Cristal sigue siendo el wallpaper.

### Soporte disponible y límites de la API

Smithay local ya ofrece destinos GPU reutilizables:

- `Offscreen<GlesTexture>::create_buffer` y `Bind<GlesTexture>` en
  `vendor/smithay/src/backend/renderer/gles/mod.rs`.
- `Renderer::render`, dibujo de elementos y `Frame::finish`. BookOS los usa en
  `crates/bookos-comp/src/fundido.rs` para componer la foto del cambio de tema.
- `OutputDamageTracker::render_output` y `damage_output`, en el módulo
  `vendor/smithay/src/backend/renderer/damage/mod.rs`.

`ExportMem::copy_framebuffer` no es la primitiva apropiada para esta función:
llama a `glReadPixels` hacia un PBO y devuelve un mapping de exportación. Además,
la ruta de capturas de BookOS documenta pérdida de la superficie EGL al usarla
sobre el framebuffer de presentación. El desenfoque debe permanecer en GPU, con
un destino explícito y sin reutilizar esa ruta de exportación.

`GlesRenderer::blit` existe, pero la implementación local rechaza GLES inferior
a 3.0. No basta con que el shader sea GLSL ES 1.00 para suponer disponible ese
blit. Una ruta compatible con el renderer actual puede dibujar una textura hacia
otro destino con un quad; debe probarse con las capacidades reales del contexto.
No se debe muestrear la misma textura que se está escribiendo.

### Fuente y orden de composición

El framebuffer final contiene cristal, shell, cursor y otras capas; copiarlo
produciría realimentación y un contenido de fondo incorrecto. Hace falta componer
el prefijo de escena situado detrás de la superficie que va a desenfocar.

Para una primera investigación acotada recomendaría una fuente compartida de
wallpaper y ventanas por salida, excluyendo shell, cursor y capas de seguridad.
Permite estudiar panel/dock sin calcular una escena por tarjeta. Tiene una
limitación de producto explícita: una tarjeta superior no reflejaría en su
cristal otra tarjeta nativa inferior. Un backdrop estricto por nivel requeriría
capturas/prefijos adicionales y mayor coste para superficies superpuestas.

La secuencia de referencia sería: elementos de fondo/ventanas → destino GPU →
reducción/blur GPU → muestras de cada zona → velo/borde/contenido. Se compararía
primero con un render de referencia completo para comprobar orden y coordenadas;
después se limitaría a las regiones realmente necesarias. No recomiendo activar
un composite completo adicional por fotograma como solución de producción.

El preprocesado actual reduce y suaviza el wallpaper en CPU. No puede trasladarse
sin más a un fondo de ventanas que cambia cada fotograma: eso exigiría readback.
Habría que llevar reducción y filtrado a GPU. Mantener exactamente el filtro
actual supone reproducir también sus pasos previos y dos iteraciones separables,
no solo cambiar el sampler de `FRAGMENTO`. Elegir menos pasadas o un filtro
alternativo exigiría otra comparación visual y de coste.

### Damage, dependencia y caché

La región que necesita cada superficie es su rectángulo físico ampliado por el
soporte completo de reducción y filtrado. Un cambio dentro de ese halo también
puede cambiar el cristal visible. El halo debe derivarse del filtro definitivo,
no inventarse como un margen fijo ni confundirse con el radio de esquina.

El tracker final no basta: `opaque_regions` del cristal actual declara opaco su
interior y permite omitir las ventanas de debajo. Esas ventanas pueden cambiar
sin que su daño llegue visible al resultado final. Se necesita seguimiento de
la escena fuente sin la oclusión del cristal; la oclusión entre ventanas opacas
sí puede seguir aprovechándose.

La caché debería ser por salida y contexto GPU, con destinos persistentes y
versiones separadas para fuente y resultado filtrado. No debe tomar la edad de
los buffers KMS como edad de su propia textura. `render_output` puede actualizar
el destino y entregar el damage de esa actualización; no se deben consumir y
confirmar cambios dos veces suponiendo que `damage_output` es una consulta pura.

| Cambio | Invalidación necesaria |
|---|---|
| Commit de un cliente dentro de fuente/halo | Actualizar las regiones afectadas y su resultado filtrado |
| Movimiento, escala o animación de una ventana | Geometrías anterior y nueva, aunque no cambie su buffer |
| Orden Z, aparición o cierre | El prefijo de escena cambia; no basta la identidad de las texturas |
| Mover el cristal | Incorporar la nueva región de fondo y su halo |
| Tema, tinte o transparencia | Actualizar el resultado dependiente; no implica necesariamente rehacer la fuente |
| Salida, escala fraccionaria, transformación o contexto nuevo | Reconstruir destinos y transformar correctamente las regiones |
| Desaparición/oclusión de una superficie de cristal | Suspender su trabajo y conservar la invalidación para su reaparición |

El soporte de filtro expande el daño en coordenadas de la fuente y del resultado;
las regiones modificadas de una pasada deben propagarse a las siguientes.
Hacer scissor solo al daño original deja bordes o muestras antiguas. También hay
que validar la orientación de texturas/FBO y `Transform::Flipped180` del anidado,
así como los redondeos de escala fraccionaria.

Los commits se reciben en `handlers.rs::commit`, con
`on_commit_buffer_handler`. No basta añadir `needs_redraw = true`: la relación
fuente → blur → elemento de cristal debe incrementar los commits correctos, con
identificadores estables. El cambio del cursor o del reloj no debería recalcular
un fondo de ventanas que sigue intacto.

### Memoria, ancho de banda y presentación

A 2880×1800, un destino RGBA8 completo son 20.736.000 bytes (19,78 MiB).
A 1/8 de lado son 360×225, 316 KiB; a 1/16 son 180×112, 78,75 KiB. La memoria
final depende de cuántos niveles, temporales, prefijos y salidas se retengan.
No hacen falta dos buffers completos para aplicar todas las pasadas pequeñas.
Un atlas/región por zona puede evitar retener el destino completo, a costa de
más gestión de geometría y bordes de filtro.

Una escritura lógica completa RGBA8 por fotograma representa 1,244 GB/s a 60 Hz
y 2,488 GB/s a 120 Hz. Un paso de lectura y escritura completas duplica esos
bytes lógicos. Son cuentas de tamaño y frecuencia, no tráfico DRAM medido: caché,
compresión, overdraw y las rutas reales del driver cambian el resultado.
El coste de volver a dibujar ventanas, gestionar FBO y sincronizar puede dominar
sobre los pequeños shaders de filtrado. No se asignan tiempos de GPU ficticios.

La ruta KMS actual usa `DrmCompositor::render_frame`, sus estados de elementos y
feedback de presentación (`backend/udev.rs::dibujar_salida`). Sustituir ventanas
por una textura compuesta no es transparente para esa integración: hay que
conservar frame callbacks, feedback, vida de buffers y fences de los clientes
que realmente se han muestreado. También puede impedir scanout directo o la
asignación a planos de hardware. Cuando no hay cristal visible, debe mantenerse
la ruta de presentación actual, especialmente en pantalla completa.

### Reposo y decisión de viabilidad

Es técnicamente viable con la pila local, pero es una ampliación importante del
pipeline, no un retoque del shader existente. La arquitectura que merece probar
es una caché GPU por salida, limitada a regiones fuente con halo y actualizada
por dependencias de damage. Un vídeo o scroll bajo el dock invalida esa parte
continuamente: ninguna caché elimina el coste del contenido que de verdad cambia.

Con ventanas y cristal quietos, deben reutilizarse fuente y blur sin ejecutar
pasadas ni pedir fotogramas nuevos. Un evento ajeno a esas regiones puede pedir
un composite normal sin recalcular el blur. Con cristal oculto, bloqueo, DPMS,
alto contraste o ahorro, debe suspenderse la ruta experimental y conservarse la
alternativa opaca. La reaparición debe consumir el daño pendiente, sin un timer
que vigile cambios ni un blur perpetuo para mantener caliente la caché.

Antes de implementarlo habría que acordar si la fuente incluirá solo ventanas
o cada prefijo nativo, y medir una prueba acotada por regiones. La aceptación
requiere comparar A/B intercalados en el portátil: GPU por pasada, CPU total,
p95/p99 de presentación, plazos perdidos a 60/120 Hz, memoria y potencia en
reposo, vídeo y scroll. Sin esas medidas no se promete autonomía equivalente.

## Verificación de los prototipos

Se han generado 24 capturas reales de la salida GLES anidada: A/B/C, temas claro
y oscuro, transparencias 50/100 y escalas 1.75/2. A escala 1.75 se usa el patrón
de detalle de la fase anterior; a escala 2, los wallpapers claro y oscuro de
BookOS. Cada recorrido utiliza bus, runtime y directorios XDG privados. Las
capturas y las comparaciones están en `/tmp/bookos-cristal-fase12/`.

- `comparacion-2.0-50-zoom-1.png` y `comparacion-2.0-100-zoom-1.png`: esquinas
  nativas de los tres prototipos, sin redimensionar los recortes.
- Sus versiones `zoom-4.png`: ampliación mediante vecino más próximo.
- Las versiones `comparacion-1.75-...`: el mismo análisis sobre el patrón.
- `borde-inferior-50.png` y `borde-inferior-100.png`: separación en el borde opuesto.
- `escritorio-50.jpg` y `escritorio-100.jpg`: contexto del escritorio completo,
  reducido para presentación. Los PNG originales conservan la resolución nativa.
- `compatibilidad-A.json`: cuatro comparaciones del perímetro contra las capturas
  anteriores a 3×, con diferencia máxima RGB de 0.

Los tres modos conservan el cuerpo esmerilado y los controles. B sustituye el
filo uniforme y hace más evidente la diferencia entre el canto iluminado y el
opuesto; C amplía la lectura de profundidad hacia dentro sin sumar otro filo
exterior. La diferencia debe valorarse también en los bordes inferiores, no solo
en la esquina superior clara, que tiene poco margen hacia blanco. La elección
perceptiva sigue siendo experimental; no se activa ningún modo por defecto.

La geometría, los radios y los datos de las superficies no se cambian. Algunos
campos vivos, como brillo o reloj, pueden variar entre capturas de sesiones
distintas; no constituyen cambios de contenido causados por el prototipo. Un
montaje preliminar se corrigió porque había estirado horizontalmente el recorte;
las comparaciones finales conservan su relación de aspecto.

Comprobaciones ejecutadas:

```sh
cargo build --offline -p bookos-comp
XDG_RUNTIME_DIR=/tmp/bookos-cristal-fase1/runtime-tests \
  cargo test --offline -p bookos-comp --bin bookos-comp -- --test-threads=1
cargo test --offline -p bookos-shell --lib --test cristal --test panel -- --test-threads=1
BOOKOS_CRISTAL_COMPOSICION=B cargo test --offline -p bookos-shell --test cristal -- --test-threads=1
BOOKOS_CRISTAL_COMPOSICION=C cargo test --offline -p bookos-shell --test cristal -- --test-threads=1
cargo clippy --offline -p bookos-comp -p bookos-shell --all-targets
cargo fmt --all -- --check
git diff --check
```

Pasan 392 tests del compositor, 571 de la biblioteca del shell, 7 de cristal y 59
del panel. Los 7 tests de cristal pasan además con B y con C. La cobertura nueva
incluye selector apagado, exclusión del contorno GLES para B/C, caché estable,
centro transparente de la decoración, un solo filo compartido por B/C y la
igualdad del raster completo frente al ensamblado de las cuatro tiras a escala 2.
Build y Clippy terminan correctamente; permanecen advertencias preexistentes.
El chequeo global de formato sigue detectando diferencias existentes fuera de
las adiciones. No se han hecho commits ni instalado dependencias.

Se inspeccionaron recortes nativos, ampliados, bordes opuestos y contexto claro/
oscuro al 50/100. Quedan fuera la migración de cada contenedor personalizado,
una evaluación exhaustiva del dock pegado, accesibilidad combinada en todas las
superficies y pruebas temporales de todos los gestos. El coste CPU de repintado,
GPU, presentación a 60/120 Hz y energía exige una medición controlada en DRM;
los logs anidados no demuestran una mejora de autonomía. El brillo se registró
a 100 antes de la prueba; tras leer 32 al final, se restauró y verificó a 100.
El backend anidado conserva el `BrokenPipe` de cierre observado anteriormente;
los recorridos utilizados alcanzaron `fin` y produjeron sus manifiestos completos.

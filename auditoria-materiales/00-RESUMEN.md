# Auditoría del motor de materiales de BookOS

Documentación de solo lectura del sistema de materiales `Opaco` y `Cristal` del
escritorio BookOS. No se ha modificado ninguna fuente, configuración, dependencia
ni el HIG. Todo lo que sigue sale de leer el código de este repositorio
(`bookos-desktop`) y de `../BookOS-Settings` y `../BookOS-HIG`.

## Alcance

- Materiales existentes: exactamente dos, `Superficies::Opaco` y
  `Superficies::Cristal` (`crates/bookos-shell/src/config.rs:111-118`).
- El material decide el aspecto de las superficies del **shell** (panel, dock,
  tarjetas, avisos, launchpad, bloqueo, isla, captura…) y de las **zonas de
  desenfoque** que emite el compositor.
- El ajuste de transparencia (`cristal_transparencia`, 0–100) solo existe para
  Cristal.
- El escritorio que se audita es el actual, con acabado tipo Sonoma. No se
  propone sustituirlo por Liquid Glass.

## Método

1. Lectura completa de `desenfoque.rs`, `tema.rs`, `config.rs`, `ajustes.rs`,
   `backend/mod.rs`, `backend/*.rs`, `shell.rs` (compositor) y de las
   superficies del shell que pintan material.
2. Lectura de los tests `crates/bookos-shell/tests/cristal.rs`.
3. Contraste con el HIG (§2, §4, §6, §8, §13, §16, §17).
4. Cada afirmación se etiqueta como:
   - **Implementado**: se ve en el código y se puede citar línea.
   - **Deducido**: consecuencia del código, sin medición directa.
   - **No implementado**: no existe la ruta de código.
   - **No verificado**: requiere medir en hardware.

No hay mediciones de GPU, CPU ni latencia hechas para esta auditoría. Los únicos
números de rendimiento que aparecen son los que ya están escritos como
comentarios en el código, y se marcan como tales.

## Archivos de esta auditoría

| Archivo | Contenido |
|---|---|
| `01-ARQUITECTURA.md` | Procesos, capas, recorrido de datos y diagrama del pipeline |
| `02-PROPIEDADES-OPTICAS.md` | Propiedad por propiedad: desenfoque, tinte, saturación, adaptación, bordes, sombras |
| `03-OPACO-VS-CRISTAL.md` | Qué cambia y qué no entre los dos materiales, por superficie |
| `04-TRANSPARENCIA.md` | Fórmula exacta del ajuste 0–100, tabla de valores y qué afecta |
| `05-SUPERFICIES.md` | Análisis superficie por superficie: motor común y tratamientos especiales |
| `06-RENDIMIENTO.md` | Coste estático, trabajo por fotograma, cachés y lo que no está medido |
| `07-CODIGO-RELEVANTE.md` | Código completo de las piezas que definen el material |
| `08-CONCLUSIONES.md` | Qué funciona, limitaciones, vías de investigación y datos que faltan |

## Hallazgos principales

1. **El cristal no desenfoca lo que hay detrás: desenfoca el fondo de pantalla.**
   La textura que muestrea el shader sale de `state.fondo` (el wallpaper), no de
   una copia del framebuffer. `componer` llama a
   `cristal.preparar(renderer, fondo.rgba(), tam)`
   (`crates/bookos-comp/src/backend/mod.rs:489-495`) y `emitir_desenfoque`
   recibe `state.fondo.as_ref()` (`backend/mod.rs:1179-1190`, `2283-2367`). No
   existe ninguna copia del framebuffer para el cristal. Consecuencia: una
   ventana detrás del dock o del panel no tiñe el cristal; solo lo hace la
   imagen de fondo. Los comentarios de cabecera de `desenfoque.rs:1-27` y
   `Desenfoque` (`desenfoque.rs:541-544`) describen una copia del framebuffer
   que el código no hace.

2. **El desenfoque es estático respecto al contenido de las ventanas.** Como la
   fuente es el wallpaper, mover o cambiar una ventana no obliga a recalcular
   nada del cristal. Solo se recalcula al cambiar el fondo (`fondo_cristal_pendiente`)
   o al animarse el fondo (`backend/mod.rs:69-78`).

3. **La transparencia 0–100 no toca el desenfoque.** Solo reescala el alfa del
   velo que pinta el shell (`tema.rs:270-279`). `paso`, `tinte`, `adaptacion`,
   `NIVEL` y `TINTE` no cambian con el ajuste. A 0 % el velo es opaco y el
   desenfoque sigue calculándose debajo, invisible: trabajo tirado.

4. **El tinte del shader es constante**, como ya registra el HIG
   (`HIG-IA.md:318`). `TINTE = 0.85` en oscuro y `1.0` en claro
   (`desenfoque.rs:793-800`); `adaptacion = 0.14` siempre que el material sea
   cristal (`desenfoque.rs:802-809`). No hay lectura de la luminancia del fondo
   para corregir el contraste.

5. **Hay dos niveles de reducción y en la práctica se usa el segundo.** El
   shader selecciona `fondo_suave` (1/16, pre-suavizado en CPU) cuando
   `fuerza > 1.5` (`desenfoque.rs:317-325`). Todas las zonas de cristal usan
   `FUERZA_CRISTAL = 2.0` o `FUERZA_PANTALLA = 3.0`, así que la textura de 1/8
   solo se usa en la zona de diálogo a pantalla completa cuando el material es
   Opaco (`shell.rs:1878-1882`, fuerza 1.0).

6. **La documentación interna está desfasada en varios puntos**: dice “nueve
   muestras” donde hay cuatro muestras bilineales; dice que panel y dock van a
   fuerza 1 cuando el código pasa 2.0; dice que copia el framebuffer cuando
   copia el wallpaper.

7. **La coherencia de contraste está cubierta por tests** de shell (no de
   compositor): `crates/bookos-shell/tests/cristal.rs` comprueba alfa
   translúcido, contraste ≥ 4,5:1 con texto, y que 0 % devuelve opacidad total.

8. **La app no cambia con el material.** El material vive en `bookos-shell` y en
   el compositor; las apps solo reciben `palette.css`/`GetConfig`. El HIG lo
   exige en §6 (`HIG-IA.md:127-128`) y el código lo cumple por construcción: no
   hay ninguna ruta por la que el material del escritorio entre en una app.

## Estado global

| Dimensión | Estado |
|---|---|
| Dos materiales conmutables en caliente | Implementado |
| Transparencia 0–100 con efecto visible | Implementado (solo sobre el velo) |
| Desenfoque real del contenido de detrás | **No implementado** (usa wallpaper) |
| Adaptación del tinte a la luminancia | **No implementado** (HIG lo registra como pendiente) |
| Contraste de texto sobre cristal | Cubierto por tests del shell, en peores casos teóricos |
| Reducción de efectos / alto contraste → opaco | Implementado |
| Material aislado de las apps | Implementado |
| Medición de coste en hardware | **No disponible** en el repositorio |

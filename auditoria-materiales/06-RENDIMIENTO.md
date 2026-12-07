# Rendimiento

## 0. Aviso sobre los datos

En este repositorio **no hay ninguna medición** de FPS, tiempo de GPU, consumo ni
latencia del motor de materiales. Los números que aparecen aquí son de tres
tipos y se etiquetan siempre:

- **Constante de código**: se puede leer tal cual.
- **Deducido**: aritmética sobre esos valores, sin ejecutar.
- **Comentario del autor**: cifras que el código afirma haber medido en su
  momento, sin instrumentación reproducible en el repo.

El HIG §16.3 lo exige explícitamente: los objetivos son “para verificar en
hardware identificado; no describen rendimiento ya medido”
(`HIG-IA.md:290-292`).

## 1. Reparto CPU / GPU

| Trabajo | Dónde | Cuándo |
|---|---|---|
| Pintar panel, dock, tarjetas, texto | CPU (iced) | Al cambiar la superficie o el material |
| Reducir el fondo a 1/8 | CPU, hilo aparte | Al cargar o cambiar el wallpaper |
| Reducir a 1/16 y suavizar `[1,2,1]` | CPU, hilo del compositor al subir | Al cargar o cambiar el wallpaper |
| Subir texturas | GPU (GL) | Al cargar o cambiar el wallpaper |
| Shader de cristal | GPU | Cada fotograma, por zona |
| Composición de capas | GPU | Cada fotograma |

El coste de CPU del material es **esporádico**: solo cuando cambia el fondo o se
repinta una superficie. El coste de GPU es **continuo** mientras haya zonas
visibles, porque el compositor redibuja en cada fotograma dañado.

## 2. Memoria de texturas

Con una pantalla de referencia de 2880×1800 (la que usan los comentarios del
código):

| Textura | Tamaño | Píxeles | Bytes RGBA |
|---|---|---|---|
| Fondo original | 2880×1800 | 5.184.000 | 20.736.000 (~19,8 MiB) |
| `fondo` (1/8) | 360×225 | 81.000 | 324.000 (~316 KiB) |
| `fondo_suave` (1/16) | 180×112 | 20.160 | 80.640 (~79 KiB) |

**Deducido:** el cristal retiene ~395 KiB en vez de ~19,8 MiB. El comentario de
`desenfoque.rs:124-131` afirma que subir el fondo entero y fijar
`GL_TEXTURE_BASE_LEVEL = 3` ocupaba 27 MB de GTT en los niveles 0–2 “que nadie
podía leer”; no se puede verificar aquí, pero la decisión de reducir en CPU antes
de subir explica el ahorro.

Durante el fundido de wallpaper (`D_PAGINA`, 280 ms) conviven la textura saliente
y la entrante, cada una con sus dos niveles (`desenfoque.rs:284-298`). El
comentario de `state.rs:683-686` cifra el fondo saliente en “otros veinte megas”,
refiriéndose al `Fondo` completo, no a la textura reducida del cristal.

## 3. Coste del shader por fotograma

Por cada zona visible:

- 4 lecturas de textura (`texture2D`) por píxel fragmentado
  (`desenfoque.rs:104-107`).
- 1 `dot` para la luminancia, 1 `mix`, 1 `clamp`, 1 `step`, 1 `mix`
  (`desenfoque.rs:110-115`).
- SDF solo si `radio > 0` (`desenfoque.rs:91-98`).
- `discard` en las esquinas fuera del radio.

**Deducido** para una zona a pantalla completa en 2880×1800:

- 5.184.000 fragmentos.
- 20.736.000 lecturas de textura por fotograma.
- A 60 Hz: 1.244 millones de lecturas/s.

Es el peor caso (launchpad, vista de escritorios, exposición, diálogo modal). El
panel y el dock son franjas mucho más pequeñas: el panel mide el ancho completo
por ~32 px lógicos (×1,75 ≈ 56 px físicos), unas 161.000 px; el dock, unos
pocos cientos de miles.

**Overdraw:** cuando hay panel + dock + una tarjeta + OSD abiertos, se dibujan
varias zonas en el mismo fotograma, cada una con su shader. No hay fusión de
zonas ni scissor común.

## 4. La gran optimización estructural

Como la textura es el **wallpaper** y no el framebuffer:

- Mover una ventana no recalcula el cristal.
- Reproducir vídeo detrás del panel no recalcula el cristal.
- Hacer scroll en una app no recalcula el cristal.
- El coste por fotograma es independiente del contenido de las ventanas.

**Deducido:** frente a un *backdrop blur* real, esto ahorra una copia del
framebuffer y un desenfoque por fotograma cada vez que algo se mueve debajo. Es
la razón principal de que el material sea barato. El precio es que el cristal no
refleja lo que hay detrás (ver `02-PROPIEDADES-OPTICAS.md` §1).

## 5. Trabajo que se evita

| Mecanismo | Qué evita | Ref |
|---|---|---|
| `fondo_suave` a 1/16 | Mitad de ancho de banda en zonas grandes | `desenfoque.rs:141-145`, `313-322` |
| Textura sin mipmaps | ~33 % de VRAM/GTT de una cadena que no se lee | `desenfoque.rs:490-495` |
| `actualizar_textura` si el tamaño no cambia | Recrear la textura al cambiar de fotograma | `desenfoque.rs:267-279` |
| `opaque_regions` | Pintar fondo y ventanas tapadas por panel/dock/launchpad | `desenfoque.rs:676-719` |
| `cristal_commit` con firma | Reenviar la escena si nada del cristal cambió | `backend/mod.rs:640-673` |
| `zonas_cristal` vacío en efectos reducidos | Todo el desenfoque | `backend/mod.rs:630-638` |
| Omisión de la zona del panel durante captura | Esmerilar debajo de la barra de captura | `shell.rs:1910` |
| Omisión de la zona del dock si no se dibuja | Blur flotante sin dock | `shell.rs:1937-1940` |
| Sombra anulada en la isla | SDF de sombra por píxel en cada repintado | `actividad.rs:3099-3107` |

### La firma del cristal

`componer` calcula un hash con:

- tema claro/oscuro,
- `cristal_activo`,
- alfa del cristal táctil,
- alfa de la tarjeta del conmutador,
- alfa de la exposición,
- canal y alfa de cada zona.

Solo si la firma cambia incrementa `cristal_commit` (`backend/mod.rs:640-673`).
Eso evita que Smithay considere el elemento de cristal “sucio” en cada
fotograma.

**Deducido:** la firma **no incluye** el contenido del wallpaper ni su
generación. Un cambio de fondo se cubre aparte con `fondo_cristal_pendiente`
(`backend/mod.rs:489-495`) y con `cristal_commit.increment()` al subir la
textura.

## 6. Trabajo que se paga de más

| Caso | Coste | Por qué ocurre |
|---|---|---|
| Transparencia a 0 % | Desenfoque completo bajo un velo opaco | No hay *early-out* por `opacidad == 1.0` |
| Material Opaco + diálogo de apagar | Desenfoque a pantalla completa | La zona se emite también en Opaco (`shell.rs:1870-1885`) |
| Tarjetas con alfa 0.76 | Desenfoque casi invisible bajo un relleno casi opaco | El alfa se fija por contraste, no por coste |
| Fundido de wallpaper | Dos texturas y dos draws por zona durante 280 ms | Cross-fade deliberado |
| Zonas solapadas | Overdraw | Panel + dock + tarjeta + OSD no se fusionan |

**Deducido:** los dos primeros son los únicos que se podrían eliminar sin cambio
visual. El tercero es una decisión de accesibilidad. El cuarto es una animación.
El quinto requeriría un motor de zonas con fusión.

## 7. Coste del lado shell (CPU)

El shell rasteriza en CPU. Los comentarios del código dejan tres cifras:

- Apariencia: el degradado y los rellenos translúcidos “llevaban el repintado a
  23 ms a escala 2”; por eso la tarjeta usa un relleno plano
  (`control.rs:240-242`).
- Isla con reproductor abierto: “32 ms por repintado a escala 2”; por eso se
  anula la sombra en cristal (`actividad.rs:3100-3101`).
- La isla “sin sombra mientras se mueve… la de iced es un SDF por píxel”
  (`actividad.rs:1724-1726`).

Estas cifras son **comentarios del autor**, no medidas reproducibles en el repo.
Si son ciertas, 23–32 ms por repintado superan el presupuesto de 16,7 ms a 60 Hz
y explican por qué el material evita sombras y degradados caros en las
superficies que se animan.

## 8. Lo que no se mide en el repositorio

- Tiempo de GPU del shader por zona y por resolución.
- Número de fotogramas perdidos durante la apertura del launchpad o el
  conmutador.
- Consumo (vatios) con y sin cristal.
- Latencia de entrada con el material activo.
- Coste real de `reducir_rgba` y `suavizar_para_pantalla` sobre un wallpaper 4K.
- Impacto de la escala fraccionaria (1,75) en el tamaño físico de las zonas.
- Comparación objetiva entre `fondo` (1/8) y `fondo_suave` (1/16).

El HIG §16.3 pide registrar “equipo, GPU/controlador, resolución, escala, Hz,
tema, escenario y alimentación” (`HIG-IA.md:299`). No hay ningún registro así en
el repositorio.

## 9. Presupuesto teórico

Objetivo del HIG: `1000 / Hz` por fotograma (`HIG-IA.md:296-297`).

| Hz | Presupuesto |
|---|---|
| 60 | 16,7 ms |
| 120 | 8,3 ms |
| 144 | 6,9 ms |

**Deducido:** si el repintado del shell ya consume 23 ms en Apariencia o 32 ms en
la isla con reproductor (comentarios), el material no es el cuello de botella: lo
es la rasterización CPU de la superficie. El cristal añade GPU, no CPU de
rasterizado, salvo el coste de componer las capas.

## 10. Conclusión de rendimiento

| Afirmación | Estado |
|---|---|
| El cristal no recalcula al mover ventanas | Implementado por diseño (fuente = wallpaper) |
| La textura ocupa ~395 KiB a 2880×1800 | Deducido de constantes |
| El shader hace 4 lecturas por píxel | Implementado |
| Una zona a pantalla completa son ~20,7 M lecturas/fotograma | Deducido |
| Se evita pintar lo tapado | Implementado (`opaque_regions`) |
| 0 % de transparencia no ahorra el blur | Implementado |
| El material cumple 16,7 ms a 60 Hz | **No verificado** |
| El material ahorra batería frente a blur real | **No verificado**, pero plausible por diseño |

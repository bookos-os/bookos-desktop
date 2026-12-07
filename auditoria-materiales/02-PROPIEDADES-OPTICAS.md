# Propiedades ópticas del material

Cada propiedad se describe con su implementación real y su referencia. Cuando
una propiedad no existe se dice explícitamente.

## 1. Fuente del desenfoque

**Implementado:** el shader muestrea la textura del **fondo de pantalla**
reducida, no el framebuffer compuesto.

- `Cristal::preparar(renderer, fondo.rgba(), tam)` recibe el RGBA del wallpaper
  (`backend/mod.rs:489-495`).
- `emitir_desenfoque(..., fondo: Option<&Fondo>, ...)` recibe `state.fondo`
  (`backend/mod.rs:1179-1190` y `2283-2367`).
- El shader declara `uniform sampler2D tex` (`desenfoque.rs:54`) y solo lee de
  ahí (`desenfoque.rs:104-107`).

**No implementado:** copia del framebuffer o *backdrop blur* real. El comentario
de cabecera (`desenfoque.rs:1-27`) y el de `Desenfoque`
(`desenfoque.rs:541-544`) describen una copia del framebuffer que no existe en
el código.

**Deducido:** como la fuente es el wallpaper:

- Una ventana blanca detrás del dock no aclara el dock.
- Mover una ventana no cambia el cristal.
- Un vídeo a pantalla completa detrás del panel no se refleja en el panel.
- El cristal de una zona es el mismo aunque la zona esté tapada por una ventana
  opaca (la zona se pinta delante de la ventana).

## 2. Reducción de la textura

**Implementado:** dos niveles.

| Textura | Factor | Cómo se genera | Uso |
|---|---|---|---|
| `fondo` | 1/8 de lado (`NIVEL = 3`) | `reducir_rgba` en CPU, media de bloques 8×8 | `fuerza <= 1.5` |
| `fondo_suave` | 1/16 de lado | `reducir_rgba` + `suavizar_para_pantalla` (dos pasadas `[1,2,1]/4`) | `fuerza > 1.5` |

- `NIVEL: i32 = 3` (`desenfoque.rs:136`).
- `reducir_rgba` (`desenfoque.rs:339-380`): promedia bloques con reparto
  proporcional para lados no múltiplos de 8; redondeo con `+ n/2`.
- `suavizar_para_pantalla` (`desenfoque.rs:387-457`): reduce a la mitad y aplica
  dos pasadas separables en CPU; el comentario dice que sobre ~180×112 cuesta
  “decenas de microsegundos” (no medido aquí).
- `textura_para` (`desenfoque.rs:317-325`): si `fuerza > 1.5` y existe
  `fondo_suave`, devuelve esta con paso 1.0; si no, `fondo` con `fuerza`.

**Deducido:** todas las zonas reales de cristal (panel 2.0, dock 2.0, OSD 2.0,
launchpad 3.0, diálogos 2.0, conmutador 2.0, exposición 3.0) usan `fondo_suave`.
La textura de 1/8 solo se usa en la zona de diálogo a pantalla completa cuando el
material es Opaco (`shell.rs:1878-1882`, fuerza 1.0).

## 3. Núcleo de muestreo

**Implementado:** cuatro muestras bilineales en las diagonales de un cuadrado de
lado `paso`, que aproximan un gaussiano 3×3 con pesos 4-2-1.

```glsl
vec2 medio = paso * 0.5;
vec4 c = texture2D(tex, v_coords + vec2( medio.x,  medio.y));
c +=     texture2D(tex, v_coords + vec2(-medio.x,  medio.y));
c +=     texture2D(tex, v_coords + vec2( medio.x, -medio.y));
c +=     texture2D(tex, v_coords + vec2(-medio.x, -medio.y));
c *= 0.25;
```
(`desenfoque.rs:100-108`)

**No implementado:** 9 muestras explícitas, desenfoque separable en dos pasadas,
desenfoque de radio variable por zona más allá del multiplicador `fuerza`.
El comentario del módulo dice “nueve muestras” (`desenfoque.rs:14`), pero el
código hace cuatro.

`paso` efectivo, en coordenadas normalizadas de textura:

```
paso.x = PASO * fuerza / ancho_textura_reducida
paso.y = PASO * fuerza / alto_textura_reducida
```
(`desenfoque.rs:786-792`), con `PASO = 1.5` (`desenfoque.rs:139`).

Como el shader se dibuja magnificando (la textura está reducida 8× o 16×), el
filtro `GL_LINEAR` del hardware suaviza entre texels. `crear_textura` fija
`MIN_FILTER` y `MAG_FILTER` a `LINEAR`, y `WRAP_S/T` a `CLAMP_TO_EDGE`
(`desenfoque.rs:501-519`).

## 4. Saturación

**Implementado:** refuerzo del color tras el desenfoque.

```glsl
float luma = dot(c.rgb, vec3(0.2126, 0.7152, 0.0722));
vec3 vivo = clamp(mix(vec3(luma), c.rgb, 1.32), 0.0, 1.0);
```
(`desenfoque.rs:110-111`)

`mix(luma, rgb, 1.32)` equivale a `luma + 1.32·(rgb − luma)`: satura un 32 %
respecto al gris. El `clamp` evita valores fuera de rango.

**No implementado:** control de saturación por tema o por superficie.

## 5. Tinte

**Implementado:** dos valores según el tema.

| Tema | `tinte` | Efecto |
|---|---|---|
| Claro | `1.0` | No oscurece |
| Oscuro | `0.85` (`TINTE`) | Multiplica el color por 0.85 |

(`desenfoque.rs:147-153`, `793-800`)

El shader aplica `vivo * tinte` (`desenfoque.rs:115`). No hay tinte de acento en
el shader. El acento entra solo en el velo que pinta el shell (§7).

## 6. Adaptación a los extremos

**Implementado:** una mezcla hacia blanco o negro según el tinte.

```glsl
float claro = step(1.0, tinte);
vec3 fondo = mix(vivo * tinte, vec3(claro), adaptacion);
```
(`desenfoque.rs:114-115`)

- `adaptacion = 0.14` si `tema::cristal()` (`desenfoque.rs:802-809`).
- `claro = 1.0` cuando `tinte >= 1.0` (tema claro), `0.0` en oscuro.
- Resultado: en claro se mezcla un 14 % hacia blanco; en oscuro, un 14 % hacia
  negro.

**Qué no es:** no lee la luminancia del fondo ni decide el tinte en función de
ella. `adaptacion` es una constante. El HIG registra precisamente esta carencia
(`HIG-IA.md:318`).

## 7. Máscara de esquinas

**Implementado:** SDF de rectángulo redondeado en el shader.

```glsl
float dist_caja(vec2 p, vec2 medio, float r) {
    vec2 q = abs(p) - medio + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}
```
(`desenfoque.rs:79-84`)

Aplicación (`desenfoque.rs:86-98`):

- Si `radio <= 0` no se calcula SDF: `dentro = 1.0` (panel, launchpad).
- Si hay radio, se convierte `v_coords` a píxeles de la zona con `uv0`/`uv_tam`
  y se descarta (`discard`) lo que cae fuera.
- `smoothstep(-1.0, 0.0, d)` da un borde de 1 px físico.

**Deducido:** el `radio` que llega está en píxeles físicos; el shell lo entrega
en lógicos y el compositor multiplica por la escala (`shell.rs:1877`, `1948`).

## 8. Alfa y composición

**Implementado:** el shader escribe alfa 1 y multiplica todo por `alpha` y por
`dentro`:

```glsl
gl_FragColor = vec4(fondo, 1.0) * alpha * dentro;
```
(`desenfoque.rs:116`)

`alpha` es `self.alfa * self.avance` (`desenfoque.rs:781`):

- `self.alfa`: 1.0 en reposo; menor durante el fundido del launchpad o la
  exposición.
- `self.avance`: 1.0 o la curva de entrada durante el fundido del fondo
  (`desenfoque.rs:613-638`).

**Deducido:** el cristal es una capa **opaca** del wallpaper desenfocado. El
velo translúcido del shell va encima. La transparencia percibida sale de la suma
`cristal opaco + velo alfa A`; no de que el cristal tenga alfa.

## 9. Regiones opacas y *occlusion culling*

**Implementado:** `Desenfoque::opaque_regions` (`desenfoque.rs:676-683`)
devuelve dos rectángulos que cubren el interior de la zona salvo esquinas y
borde, o el rectángulo entero si `radio == 0` (`desenfoque.rs:694-719`).

- Si `alfa < 0.999` devuelve vacío (durante fundidos no promete opacidad).
- Margen de 2 px en bordes rectos y `ceil(radio)+2` en las esquinas.
- Hay tests de las tres ramas (`desenfoque.rs:867-894`).

**Deducido:** permite a Smithay saltarse el pintado de lo que queda detrás de la
zona (fondo y ventanas tapadas por el panel, el dock o el launchpad). Es
correcto porque el shader escribe alfa 1.

## 10. Tinte de acento del velo (shell)

**Implementado:** el color del velo que va encima del cristal lleva un 14 % del
acento, medido como desviación respecto al neutro del propio acento:

```rust
let canal = |base: f32, acento: f32| (base + (acento - neutro) * 0.14).clamp(0.0, 1.0);
```
(`tema.rs:1243-1255`)

Se aplica a `cristal_superficie` (`tema.rs:1232-1241`) y, al 15 %, a las barras:

```rust
mezclar(base, tinte_cristal(base), 0.15)
```
(`tema.rs:1224-1228`)

**Por qué así:** el comentario explica que solo se usa el matiz, no el brillo,
para que un acento amarillo o verde claro no baje el contraste del cristal
oscuro (`tema.rs:1246-1248`). Hay un test que comprueba que el dock y la tarjeta
se desplazan hacia el azul con acento azul y hacia el amarillo con acento
amarillo, manteniendo el mismo alfa (`tests/cristal.rs:143-171`).

## 11. Borde

**Implementado:** un filo de 1 px, distinto en cristal.

| Tema | Color | Alfa |
|---|---|---|
| Claro | `#273047` | 0.14 |
| Oscuro | `#ffffff` | 0.23 |

(`tema.rs:1258-1267`)

En opaco devuelve `borde()` (`tema.rs:1201`: negro 10 % / blanco 9 %).

Se aplica con `material_borde(opaco)` (`tema.rs:1281-1287`) en las tarjetas y
con `cristal_borde()` en la isla (`actividad.rs:3091-3097`). El dock usa 1 px
(`dock.rs:795-806`). Las barras de cristal usan un filo translúcido limpio; el
comentario de `dock.rs` lo justifica.

## 12. Sombra

**Implementado como decisión por material:**

- En opaco, las tarjetas llevan la sombra del nivel que les toca según HIG §6.
- En cristal, la isla **anula** la sombra:

```rust
fn sombra_isla() -> Shadow {
    if tema::cristal() { Shadow::default() } else { tema::sombra_popover() }
}
```
(`actividad.rs:3099-3107`)

El comentario da el motivo: el reproductor abierto tardaba 32 ms por repintado a
escala 2, y el borde del cristal separa sin evaluar sombra por píxel.

**No implementado:** una sombra propia del material cristal. No hay elevación
distinta para cristal salvo la ausencia de sombra en la isla.

## 13. Relieve y degradado del velo

**Implementado:** un degradado lineal vertical que aclara el borde superior del
velo.

```rust
let intensidad = if es_claro() { 0.42 } else { 0.045 };
let brillo = alfa(mezclar(fondo, Color::WHITE, intensidad), fondo.a);
Linear::new(Radians(PI))
    .add_stop(0.0, brillo)
    .add_stop(0.48, fondo)
    .add_stop(1.0, fondo)
```
(`tema.rs:1289-1302`)

`material_relleno` combina `relieve_cristal(material_fondo(opaco))`
(`tema.rs:1304-1306`). Solo se usa en superficies que quieren el reflejo; las
tarjetas del sistema usan `material_fondo` sin degradado (`control.rs:242`).

**Por qué:** el comentario dice que el reflejo comparte relleno con la tarjeta
para no sumar otra capa durante la animación de entrada (`tema.rs:1295-1296`).

## 14. Hover

**Implementado:** resalte distinto en cristal.

| Tema | Opaco | Cristal |
|---|---|---|
| Claro | `hover()` | negro 9 % |
| Oscuro | `hover()` | blanco 14 % |

(`tema.rs:1338-1347`)

## 15. Fundido entre fondos

**Implementado:** al cambiar de wallpaper se guarda la textura saliente con su
encaje y se mezcla con la entrante durante `D_PAGINA` (280 ms).

- `iniciar_fundido` mueve la textura actual a `saliente`
  (`desenfoque.rs:284-298`).
- `actualizar_fundido` la suelta al acabar o si hay efectos reducidos
  (`desenfoque.rs:300-310`).
- `con_fundido` construye un `Desenfoque` “anterior” con alfa complementario
  (`desenfoque.rs:613-638`, `731-744`).

**Deducido:** durante el fundido conviven dos texturas reducidas (1/8 y 1/16
cada una), lo que duplica temporalmente la memoria de la versión saliente.

## 16. Propiedades ausentes

No hay código para:

- Desenfoque del contenido real (ventanas, vídeo, cursores).
- Tinte adaptativo por luminancia.
- Grano, ruido o *dithering* sobre el cristal.
- Refracción, aberración cromática o brillo especular.
- Desenfoque variable por proximidad al borde.
- Modo claro/oscuro automático del material independiente del tema (el tinte
  sigue a `es_claro()`).
- Desenfoque de la pantalla de bloqueo (ver `05-SUPERFICIES.md`).
- Un ajuste de “intensidad de desenfoque” separado de la transparencia.

## 17. Resumen de estado

| Propiedad | Estado | Ref |
|---|---|---|
| Desenfoque del wallpaper | Implementado | `desenfoque.rs:244-282` |
| Desenfoque del contenido de detrás | No implementado | — |
| Reducción 1/8 y 1/16 | Implementado | `desenfoque.rs:339-457` |
| 4 muestras bilineales | Implementado | `desenfoque.rs:100-108` |
| Saturación +32 % | Implementado | `desenfoque.rs:110-111` |
| Tinte 1.0 / 0.85 | Implementado | `desenfoque.rs:793-800` |
| Adaptación constante 0.14 | Implementado | `desenfoque.rs:802-809` |
| Máscara SDF | Implementado | `desenfoque.rs:79-98` |
| Alfa = velo × fundido | Implementado | `desenfoque.rs:781` |
| Regiones opacas | Implementado | `desenfoque.rs:676-719` |
| Tinte de acento 14 % | Implementado | `tema.rs:1243-1255` |
| Borde 1 px | Implementado | `tema.rs:1258-1267` |
| Sombra anulada en isla | Implementado | `actividad.rs:3099-3107` |
| Relieve superior | Implementado | `tema.rs:1289-1302` |
| Hover de cristal | Implementado | `tema.rs:1338-1347` |
| Fundido de wallpaper | Implementado | `desenfoque.rs:284-310` |
| Tinte adaptativo real | No implementado | HIG `318` |

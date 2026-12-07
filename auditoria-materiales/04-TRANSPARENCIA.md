# El ajuste de transparencia del cristal

## 1. Dónde vive

| Pieza | Tipo | Rango | Defecto |
|---|---|---|---|
| `panel.conf` / `Config.cristal_transparencia` | `u8` | 0–100 | 50 |
| `tema::TRANSPARENCIA_CRISTAL` | `AtomicU8` | 0–100 | 50 |
| Slider de Settings | `<input type=range>` | 0–100, paso 1 | valor actual |

- Constante: `TRANSPARENCIA_CRISTAL_PREDETERMINADA: u8 = 50`
  (`tema.rs:258`).
- Estado global: `static TRANSPARENCIA_CRISTAL: AtomicU8`
  (`tema.rs:259`).
- Setter: `aplicar_transparencia_cristal(valor)` con `valor.min(100)`
  (`tema.rs:261-264`).
- Getter: `transparencia_cristal()` (`tema.rs:266-268`).
- Parseo: `0..=100`, si no avisa y conserva el valor
  (`config.rs:1276-1279`).
- D-Bus: se aplica en `apply_config` para `material`/`desktop`/`escritorio`
  (`ajustes.rs:1704`, `1729`).

## 2. Fórmula exacta

```rust
pub(crate) fn opacidad_cristal(normal: f32, minima: f32) -> f32 {
    let transparencia = f32::from(transparencia_cristal()) / 50.0;
    if transparencia <= 1.0 {
        1.0 + (normal - 1.0) * transparencia
    } else {
        normal + (minima - normal) * (transparencia - 1.0)
    }
}
```
(`tema.rs:270-279`)

Es una interpolación lineal a trozos con el punto medio en 50 %:

- `v = 0` → `t = 0` → alfa `1.0` (opaco).
- `v = 50` → `t = 1` → alfa `normal` (el acabado histórico).
- `v = 100` → `t = 2` → alfa `minima`.

Cada superficie pasa su propio par `(normal, minima)`, de modo que el punto
medio conserva el aspecto que ya tenía y los extremos respetan el contraste
mínimo de esa superficie. El comentario lo dice en `tema.rs:272-273`.

## 3. Valores por superficie

| Superficie | `normal` | `minima` | 0 % | 25 % | 50 % | 75 % | 100 % |
|---|---|---|---|---|---|---|---|
| Panel (claro y oscuro) | 0.64 | 0.48 | 1.000 | 0.820 | 0.640 | 0.560 | 0.480 |
| Dock claro | 0.74 | 0.50 | 1.000 | 0.870 | 0.740 | 0.620 | 0.500 |
| Dock oscuro | 0.72 | 0.50 | 1.000 | 0.860 | 0.720 | 0.610 | 0.500 |
| `cristal_superficie` claro | 0.68 | 0.58 | 1.000 | 0.840 | 0.680 | 0.630 | 0.580 |
| `cristal_superficie` oscuro | 0.62 | 0.55 | 1.000 | 0.810 | 0.620 | 0.585 | 0.550 |
| `material_fondo` (tarjetas, avisos) | 0.76 | 0.75 | 1.000 | 0.880 | 0.760 | 0.755 | 0.750 |

Referencias: panel `tema.rs:1211-1215`; dock `dock.rs:65-71`; superficies
`tema.rs:1236-1240`; tarjetas `tema.rs:1278`.

**Deducido:** el ajuste se nota de verdad en panel y dock (±0,26 y ±0,24 de
alfa). En las tarjetas el recorrido es de 0,01: a efectos prácticos son opacas a
cualquier valor. Es una decisión de contraste, no un descuido: `material_fondo`
necesita 0,76 para que el texto secundario llegue a 4,5:1 (comentario en
`tema.rs:1276-1278`).

## 4. Qué afecta y qué no

**Afecta:**

- Alfa del velo del panel, del dock y de `cristal_superficie`.
- Alfa de `material_fondo` (tarjetas, avisos, isla, bloqueo, captura).
- Alfa de `material_borde` indirectamente (el borde no usa la función, pero el
  relleno sí).

**No afecta:**

- `tinte` del shader (`0.85` oscuro / `1.0` claro).
- `adaptacion` (`0.14`).
- `PASO`, `NIVEL`, `FUERZA_CRISTAL`, `FUERZA_PANTALLA`.
- La opacidad de la capa de cristal: `zona.alfa = 1.0` en reposo
  (`shell.rs:1923`, `1950`; `1883` para diálogos).
- El color base del wallpaper desenfocado.
- La decisión de emitir o no la zona de blur: `zonas_cristal_con` no consulta
  `transparencia_cristal()`.

## 5. Consecuencia a 0 %

A 0 %:

- `panel()`, `dock_fondo()`, `cristal_superficie()` y `material_fondo()` tienen
  alfa 1.
- `tema::cristal()` sigue siendo verdadero (el ajuste no lo apaga).
- `zonas_cristal_con` sigue emitiendo panel, dock, OSD, launchpad y tarjetas.
- El compositor calcula y dibuja el desenfoque completo debajo.

**Deducido:** a 0 % se paga el coste del cristal para un resultado visual
idéntico a una superficie opaca. No hay un *early-out* que detecte
`opacidad == 1.0` y suprima la zona. Es la ineficiencia más clara del ajuste.

## 6. Consecuencia a 100 %

A 100 %:

- Alfa mínimo por superficie (0,48–0,75).
- El cristal detrás sigue siendo opaco (alfa 1 del shader), con el wallpaper
  desenfocado y teñido.
- El velo deja pasar más wallpaper borroso, no más contenido de las ventanas.

**No implementado:** que la transparencia máxima deje ver las ventanas nítidas o
borrosas de verdad. El máximo sigue siendo “más wallpaper a través del velo”.

## 7. La vista previa de Settings

Settings duplica la fórmula en JavaScript para previsualizar el cambio antes de
guardarlo:

```js
const opacidades=(modo,nivel)=>{
    const oscuro=vistaOscura(modo), fraccion=nivel/50;
    const opacidad=(media,minima)=>fraccion<=1?1+(media-1)*fraccion:media+(minima-media)*(fraccion-1);
    return {
        '--material-barra':opacidad(0.64,0.48),
        '--material-dock':opacidad(oscuro?0.72:0.74,0.50),
        '--material-aviso':opacidad(0.76,0.75),
    };
};
```
(`../BookOS-Settings/src/modules/pages/desktop.js:264-273`)

- Reproduce exactamente los tres pares principales.
- No incluye `cristal_superficie` (OSD, píldoras, launchpad, conmutador), así
  que la previsualización no cubre todas las superficies que cambian.
- `puedeAjustar` exige que `cristal_transparencia` sea entero
  (`desktop.js:264`): con una sesión antigua que no lo exponga, el slider se
  deshabilita y muestra una nota (`desktop.js:304-310`).
- El slider se deshabilita si el material no es cristal o no hay soporte
  (`desktop.js:349`).

**Riesgo de deriva:** la fórmula está escrita dos veces (Rust y JS). Un cambio
en `opacidad_cristal` o en los pares `(normal, minima)` no actualiza el
previsualizador. No hay test que compare ambos.

## 8. Tests

`crates/bookos-shell/tests/cristal.rs`:

- `transparencia_ajusta_las_barras_y_conserva_la_legibilidad`
  (`tests/cristal.rs:276-323`):
  - Pinta panel y dock en claro y oscuro para 0, 50 y 100 %.
  - Exige que el alfa decrezca monótonamente y que a 0 % sea 255.
  - Comprueba contraste ≥ 4,5:1 del texto sobre el color compuesto en un
    “extremo tras la adaptación del fondo en el shader”, con gris 0,14 en claro
    y `0.85*0.86` en oscuro.
- `cristal_cambia_tokens_y_cumple_contraste_wcag_en_claro_y_oscuro`
  (`tests/cristal.rs:206-275`): además comprueba que alto contraste y efectos
  reducidos devuelven todos los alfas a 1.

**Qué no prueban:** el resultado real del shader sobre un wallpaper concreto.
Los fondos de los tests son constantes elegidas a mano, no capturas. El HIG ya
advierte que “sin medición sobre fondos difíciles no hay fallo demostrado”
(`HIG-IA.md:318`).

## 9. Interacción con otras preferencias

| Preferencia | Efecto sobre la transparencia |
|---|---|
| Efectos reducidos | `cristal()` falso → todo opaco, el slider deja de tener efecto |
| Alto contraste | `cristal()` falso → todo opaco |
| Tema claro/oscuro | Cambia los pares `(normal, minima)` y el `tinte` del shader |
| Acento | No cambia el alfa; cambia el matiz del velo |
| `BOOKOS_SIN_CRISTAL` | No hay `Cristal`; el material se queda en opaco |

**Deducido:** no existe una preferencia de “transparencia reducida” separada de
“efectos reducidos”, aunque el HIG las menciona como cosas que deben funcionar
juntas (`HIG-IA.md:288`). En la práctica, reducir efectos apaga el cristal por
completo, que es la alternativa opaca que pide §6 (`HIG-IA.md:129`).

## 10. Resumen

| Pregunta | Respuesta |
|---|---|
| ¿Qué controla el 0–100? | Solo el alfa del velo que pinta el shell |
| ¿Se aplica al desenfoque? | No |
| ¿Se aplica a todas las superficies? | A las que usan `opacidad_cristal`, con recorridos muy distintos |
| ¿0 % es opaco? | Sí, alfa 1, pero el blur se sigue calculando |
| ¿100 % deja ver las ventanas? | No: deja ver más wallpaper desenfocado |
| ¿Hay previsualización? | Sí, duplicada en JS, solo para barra/dock/aviso |
| ¿Hay test? | Sí, de monotonía y contraste teórico |

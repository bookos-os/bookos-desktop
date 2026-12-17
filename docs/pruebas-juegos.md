# Comprobación de Steam y pantalla completa en BookUI

Hacer la primera pasada en una sesión BookUI nativa (DRM/KMS). El modo anidado
sirve para comprobar geometría y entrada, no para medir el rendimiento del
equipo ni para comprobar sus cambios de modo físico. Anotar GPU/controlador,
versión de Steam, juego y versión de Proton, backend del juego, escala de cada
salida y versión de XWayland.

| Caso | Resultado esperado |
| --- | --- |
| Juego a pantalla completa con Wayland y dos salidas | Si el juego solicita una salida activa, se usa esa; mover el ratón a otra salida no cambia la geometría del juego. |
| Juego a pantalla completa mediante XWayland, con el puntero en la otra salida | El compositor mantiene el juego en su monitor al recibir una petición de geometría. Probar también el regreso al modo ventana. |
| Menú o tooltip X11 por encima del juego | La ventana auxiliar sigue en la posición que da el cliente y no vuelve a habilitar las barras de BookUI. |
| Ratón arriba y abajo con el juego a pantalla completa | El panel y el dock no aparecen por el borde. Comprobar también Escritorio vacío (sin animación al pasar por el borde), una ventana que los tape en modo Esquivar, y que un gesto táctil intencional siga funcionando. |
| Notificación de logro y overlay de Steam | Probar por separado el aviso durante el juego y la lista de logros con la superposición abierta, al 100 % y a la escala habitual. Comparar con el mismo juego en otro escritorio. No confundirlos con avisos D-Bus de BookUI. |
| Monitor de rendimiento | Activar primero el overlay de Steam y después su monitor de rendimiento en los ajustes de En partida. Comprobar por separado el overlay de Steam y MangoHud, sin activarlos a la vez en la primera prueba. |
| Resolución y refresco | Probar ventana, sin bordes y fullscreen con dos resoluciones en el mismo juego. Registrar por separado la resolución interna, el tamaño de la ventana y el modo de salida. Seleccionar otra resolución en el juego no implica necesariamente un cambio de modo físico. |

Para comparar rendimiento, repetir la misma escena con los mismos ajustes,
primero sin overlays y después con uno activado, a resolución y refresco
constantes. Guardar frametimes (p95 y p99), FPS y una observación al cruzar el
borde o aparecer un logro; no comparar solo FPS medios. El compositor admite
`BOOKOS_PERFIL=1` para instrumentación detallada. Si el overlay lo dibuja Steam
dentro del fotograma del juego, BookUI lo recibe ya compuesto: no puede
reescalar ese elemento por separado.

Referencias: [Gamescope](https://github.com/ValveSoftware/gamescope) para
aislar la resolución virtual del juego cuando haga falta; [MangoHud](https://github.com/flightlessmango/MangoHud)
para comparar FPS y frametimes.

Opciones de lanzamiento de Steam para una prueba aislada (solo si las
herramientas ya están instaladas; retirar la opción para volver a la prueba
normal):

- `mangohud %command%` para comparar el HUD sin Gamescope.
- `gamescope -w 1440 -h 900 -W 2880 -H 1800 -f -- %command%` como ejemplo con
  resolución del juego 1440×900 y salida de Gamescope 2880×1800. Adaptar ambas
  resoluciones a la pantalla y no interpretar la salida virtual como un cambio
  del modo físico. Para el HUD en Gamescope, usar `--mangoapp` si está instalado,
  en vez de envolver el juego con `mangohud`.

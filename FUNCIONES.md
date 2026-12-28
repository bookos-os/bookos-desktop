# Funciones de BookOS Desktop

Lo que usa quien se sienta delante, con la versión en que llegó y lo que
cambió después. Es el registro de cara al usuario; el del código son las
marcas de versión junto al código; desde 0.2.0 se usan
`// añadido en la 0.2.0` y `// modificado en la 0.2.0 -- …`.

- **0.1.0** — del primer commit (16-ago-2026) a «pre 1.0.1» (12-oct-2026).
- **0.1.1** — desde el 17-oct-2026.
- **0.2.0** — movimiento continuo y medidas de respuesta.

## 0.2.4

- «No molestar» en el centro de control, como en macOS: pulsar el círculo lo activa o lo quita, y pulsar el resto abre un menú con cuánto tiempo (1, 4 u 8 horas, o hasta desactivarlo), un interruptor y el acceso a Ajustes. Con duración, la píldora dice hasta qué hora. Mantener pulsado el círculo abre el mismo menú.
- Isla de música recogida como la del bloqueo: la carátula es un disco dentro de un anillo que marca lo que lleva la canción, y la isla es una cápsula. Al abrir la captura de pantalla se esconde con el panel; antes se quedaba sola.
- Grabación de pantalla con sonido: el vídeo se ve y va a la vez que el audio. Antes el archivo se guardaba, pero los reproductores solo sacaban el sonido.
- Isla de actividades: con la tarjeta abierta, pulsar el icono de otra actividad cambia a ella sin cerrar la tarjeta.
- Zenith no viene incluido: aún no está listo. Sin él instalado, no sale en el buscador (`@zenith`, «Preguntar a Zenith») ni en la hoja de atajos, y Meta+Alt+A no hace nada. Lo que se cuenta de Zenith más abajo vale solo para quien lo instale aparte.
- «Efecto genio» al restaurar: la ventana se ve salir del icono del dock y frena al llegar a su sitio. Antes pasaba más de un tercio de la animación escondida en el icono y aparecía casi de golpe.
- Gestos táctiles (paquete `bookos-extras`) en Ajustes › Funciones avanzadas: se instalan con un botón, sin terminal y sin cerrar sesión, y luego se encienden o apagan con un interruptor.
- Pantalla de inicio de sesión nueva: las cuentas van en una fila, con la elegida en grande, y la contraseña se escribe ahí mismo, sin pasar a otra pantalla. Se cambia de cuenta con un clic, arrastrando la fila, con la rueda o con las flechas, y el fondo, el acento y el material (opaco o cristal) son los de cada una. «Otro usuario» queda abajo a la izquierda. Si una cuenta ya tiene la sesión abierta, lo dice y ofrece volver a ella.
- Dock siempre visible: es una barra de lado a lado en cuanto una ventana llega hasta él, y vuelve a ser una cápsula flotante en el escritorio y en Launchpad. Las ventanas ganan los 12 px que antes quedaban debajo.
- Pantalla dividida, también una encima de la otra. «Colocar…», en el menú de la ventana (clic derecho o dedo mantenido en su título), ofrece completa, izquierda, derecha, arriba y abajo; si hay varias aplicaciones con las que compartir pantalla, pregunta con cuál. En recientes, tocar el rótulo de una tarjeta ofrece los mismos sitios y después «¿Qué ponemos aquí?».
- El divisor se queda en un tercio, la mitad o dos tercios al soltarlo cerca; llevarlo hasta el borde deja una sola ventana. Pulsarlo, con el dedo o el ratón, ofrece partes iguales, una encima de la otra (o al lado), intercambiar y separar.
- Arrastrar un icono del dock al borde izquierdo, derecho o de arriba abre esa aplicación junto a la que hay delante. Soltarlo en cualquier otro sitio la sigue quitando del dock.
- En el dock, la compañera de la ventana activa lleva la misma rayita en gris.
- Con el dedo y una ventana delante, una raya abajo recuerda el gesto de subir: dos segundos al abrir una aplicación o tocar el borde de abajo, y fija si el dock está escondido. Con el ratón no sale.
- El panel de serie se queda en escritorios, privacidad, batería, Wi-Fi, notificaciones, centro de control y reloj. Quien ya lo tuviera configurado lo conserva igual.
- Meta+Ctrl+Mayús+B, para cuando la pantalla se queda congelada o con basura. La primera pulsación rehace la pantalla sin cerrar nada, con cualquier driver. Si no basta, repetirlo antes de 8 s reinicia la GPU: en Intel (`xe`, `i915`) la sesión sigue, aunque un juego puede cerrarse; en AMD (`amdgpu`, `radeon`) se cierra la sesión, y el aviso lo dice antes. NVIDIA, nouveau y las máquinas virtuales no permiten ese segundo paso. Funciona también con la pantalla bloqueada.
- Permisos de administrador: con una huella registrada, la contraseña vale desde el primer momento. Antes no se miraba hasta que el lector acertaba o se cansaba. Vale lo primero que llegue, como en la pantalla de acceso.
- Huella en la pantalla de acceso y en los permisos: el lector sigue atento hasta que pones el dedo. Antes se apagaba a los 20 segundos y ya solo valía la contraseña. «Huella no reconocida» sale solo si hubo un dedo en el lector, y tres fallos hacen esperar unos segundos en lugar de apagarlo.
- Pantalla de acceso: se puede escribir la contraseña nada más verla, sin hacer clic en el campo. Al encender, el campo perdía el foco cuando terminaba de cargar el fondo. El ratón sale en el centro y no en la esquina.
- Salvapantallas y pantalla apagada: la tecla que los quita ya no se escribe en la contraseña del bloqueo; la siguiente sí. El que se pone con Meta+Alt+S también se va con cualquier tecla, no solo repitiendo el atajo.
- Al volver del bloqueo ya no sale la raya de los gestos táctiles, ni falta el cursor, hasta mover el ratón.
- El escritorio aguanta mejor los cuelgues: cada aplicación va en su propio grupo y entre todas, contenedores incluidos, no pasan del 80 % de la RAM, así que si una se desboca se cierra ella y no se congela todo. Si la pantalla deja de recibir imagen se rehace sola, si el compositor deja de responder se abre la recuperación, y si XWayland cae se vuelve a lanzar.
- Los efectos de sonido y la salida que tienen detrás cuentan como una sola: un solo volumen y una sola entrada en la lista de salidas.
- Textos e iconos coherentes: «Suspender», «Rendimiento» y «Alinear» se llaman igual en todos los menús, y en inglés ya no quedan en español el campo de respuesta de los avisos, las pestañas sin título ni los errores de grabación y de la pantalla de inicio. La batería simple, «Nueva ventana», Bloq Mayús y «Mantener despierto» usan los iconos propios. Los errores de pantallas, red, Bluetooth y sonido que enseña Ajustes salen en el idioma de la sesión. También los rechazos del compositor, la recuperación y las pantallas de actualización del arranque.
- Pantalla de bloqueo rehecha. La música y las notificaciones son dos tarjetas que crecen al tocarlas. Las notificaciones van agrupadas por aplicación, con cuántas hay y cuándo llegó la última, y nunca enseñan su contenido. Arriba a la derecha, batería (con el perfil de energía), Wi-Fi y apagar abren cada uno su menú, y la confirmación sale dentro del propio menú. Con la sesión bloqueada se puede encender o apagar el Wi-Fi y conectarse a redes guardadas o abiertas; para una red nueva con clave o para abrir Ajustes hay que desbloquear, y lo dice. Solo hay una cosa abierta a la vez y tocar fuera la cierra. Bajo la contraseña queda un único mensaje. El reloj y la fila de estado se oscurecen si la foto de detrás es clara. Con superficies de cristal, el bloqueo también desenfoca el fondo.
- Pantalla de bloqueo: la carátula de la isla de música es redonda, como la isla, y los tonos de aviso de WhatsApp en Lumina ya no salen como si fueran una canción (tampoco en el centro de control).
- Pantalla de bloqueo: la fecha va encima de la hora y empieza en mayúscula («Viernes, 4 de diciembre»); el bloque del reloj se alinea hacia el lado al que se lleva (izquierda, centro o derecha). Estilos completos en Ajustes › Pantalla de bloqueo › Personalizar › Reloj (Sobrio, Amplio, Editorial, Apilado, Mono), que fijan a la vez fuente, tamaño, grosor y diseño, y color de la hora Blanco o Tono (`bloqueo_reloj_color`). Se parchea `cosmic-text` para respetar la familia elegida del reloj en cualquier grosor (incluidas fuentes variables como Adwaita Sans o sin peso exacto como Comfortaa/Red Hat Display). El avatar sin foto pasa del azul vivo a un tono oscuro del acento con la inicial clara.
- Pantalla de bloqueo: la música es una isla plegada (carátula, título, pausa y siguiente) que se despliega en la tarjeta grande al tocarla y se pliega al tocar fuera. Debajo, los avisos pendientes en capas propias animadas en GPU con muelles (`AvisosResumen`, `AvisosCabecera`, `Aviso0..2`, `AvisosMas`): iconos, cuántos hay y de qué aplicaciones; al tocarlos, se despliegan en cascada sin re-rasterizar en CPU una tarjeta por aviso con la hora y «Desbloquea para ver el contenido» (el texto nunca se enseña con la sesión bloqueada), y «Plegar», y se deslizan suavemente si aparece o se despliega la isla de música. Composición nueva por defecto: reloj, música y avisos en una columna a la izquierda y el acceso en el centro; la música ya puede subir bajo el reloj cuando no comparte columna con el acceso.
- Pantalla de bloqueo: el acceso baja (avatar de 64 y campo abajo en el centro); el campo dice «Contraseña» y lleva la huella dentro si hay lector, la flecha solo al escribir y un filo fino en reposo (rojo o verde solo al fallar o reconocer). Sin el candado ni el ruego «Introduce tu contraseña…» / «Coloca el dedo en el lector…» debajo; los avisos de reintentar siguen saliendo.
- Iconos de estado del panel rediseñados con el lenguaje de la batería (macizos, esquinas redondas, lo que falta del nivel al 28 %): usuario, Bluetooth, red, volumen, brillo, notificaciones y centro de control. El Wi‑Fi tiene cuatro barras (antes tres) y sale tachado con la radio apagada; el cable es un conector ancho de cuatro contactos; el volumen tiene tres ondas; Bluetooth conectado añade dos puntos a los lados; «No molestar» atenúa y tacha la campana en vez de cambiarla por la luna. Cada icono anima solo la parte que cambia (una barra, una onda, la «A» del brillo automático) y lo que aparece como aviso —tachado, aspa del silencio, puntos del enlace— brota con rebote. Con efectos reducidos, sin animación.
- Privacidad: un anillo con un arco de color por cada cosa que graba (naranja micrófono, verde cámara, morado pantalla) en vez de puntos sueltos; entra y sale con muelle abriendo su hueco. Monitor, tráfico y consumo llevan icono delante: un chip que se llena con la CPU, flechas de bajada y subida que se encienden con tráfico (el texto pierde las flechas) y un rayo que se llena con los vatios.

- Prototipos internos de composición del cristal (`BOOKOS_CRISTAL_COMPOSICION=A/B/C`): referencia anterior a 3× o borde direccional integrado, con o sin espesor interior. B/C sustituyen el filo de las tarjetas comunes y del dock después del velo y antes del contenido; permanecen apagados de serie. Estudio del desenfoque de ventanas en `docs/cristal-composicion-y-backdrop.md`, sin implementar esa ruta.

- Calibración interna del contorno de Cristal: `BOOKOS_CRISTAL_CONTORNO=1..4` compara cuatro amplitudes estáticas sobre la misma banda interior, sin duplicar el borde del shell ni modificar la adaptación tonal. Por defecto permanece apagado.

- Cristal más esmerilado: el desenfoque de lo que queda detrás del panel, el dock y las tarjetas pasa a Dual Kawase (baja a 1/16 y vuelve a subir por pasos hasta 1/2), con la misma fuerza. Al hacer scroll bajo el dock ya no parpadea ni deja franjas a bloques sobre texto (parpadeo medido 0,37 → 0,14 niveles sin contar el grano; picos 2,9 → 1,5). Además, el oscurecido (o aclarado en tema claro) que protege la lectura solo actúa cerca del extremo —fondo blanco en oscuro, negro en claro— y deja el color de los tonos medios: con la transparencia al 100 % el fondo conserva unas tres veces más color (desvío medio 37 → 13 niveles en oscuro) con el mismo contraste mínimo del texto.

- Inicio de sesión: el reloj y el campo de contraseña comparten su diseño con el bloqueo de Meta+L. El acceso sigue el material, la transparencia y el alto contraste publicados por cada cuenta. La fecha va encima de la hora y la flecha aparece al escribir. Al pulsar Intro, la hora, el bloque de acceso y la fila de estado se desvanecen (la entrada al revés) y queda el fondo atenuado con «Comprobando el acceso…» en el espacio bajo el campo. Al aceptarse, el fondo se oscurece hasta negro y entonces se cede la pantalla. Si la contraseña es incorrecta, el formulario vuelve con su entrada escalonada mientras el fondo se aclara y muestra un aviso breve junto al campo. La sesión arranca en ese negro y, al terminar de cargar, se abre al fondo difuminado, que se enfoca hasta el escritorio mientras entran el panel y el dock. El fondo difuminado lo guarda cada sesión en `~/.cache/bookos/arranque-fondo` para la siguiente; sin él (el primer inicio) se sigue viendo el emblema con la barra. Con efectos reducidos, sin fundidos.

- Cristal de la isla: ahora difumina lo que tiene debajo, ventanas incluidas. Antes solo enseñaba el fondo de pantalla desenfocado. Una vez abierto, el launchpad muestra solo el fondo de pantalla difuminado tras la rejilla y oculta las ventanas y los iconos del escritorio.

- Cristal: los fondos difuminados dejan ver un grano fino y fijo a la pantalla, especialmente en los degradados.

- Gestos del touchpad: cuatro dedos con la exposición de tres dedos abierta la cierran antes de enseñar los escritorios o cambiar de escritorio (antes la vista salía debajo de las tarjetas). Un gesto de tres o cuatro dedos recoge la tarjeta abierta de la isla, que se quedaba flotando sobre la exposición y seguía abierta en el escritorio nuevo. Pasar el puntero por la tarjeta abierta de la isla ya no ilumina el widget del panel que queda debajo (el ⋯ caía sobre el de escritorios).

- Apariencia: los fondos SVG con texto `sans-serif` usan una fuente instalada, también en la miniatura.

- Iconos: el buscador muestra las insignias de «Calendario» y «Nuevo escritorio». Al elegir un icono de un tema, BookUI cuenta los píxeles de las variantes `@2` para evitar ampliar una versión más pequeña.

- Cristal: si GLES no puede compilar su shader, se usan los rellenos opacos existentes conservando la preferencia guardada. Dos prototipos internos independientes permiten comparar adaptación tonal y contorno estático con el esmerilado original; permanecen desactivados por defecto (véase `docs/cristal-fase1.md`).

- Material del sistema (Ajustes › Apariencia): Opaco (de serie) o Cristal. Cristal añade un fondo esmerilado al panel, al dock, a los widgets abiertos y a la isla de actividades del sistema. También se aplica a los avisos y su centro, los menús del sistema y sus submenús, los diálogos, Spotlight, Alt+Tab, Meta+Tab/tres dedos, Meta+W/cuatro dedos, los indicadores y la interfaz de captura y grabación. Con efectos reducidos, bajo consumo o alto contraste el acabado vuelve a Opaco. Se guarda en `panel.conf` (`superficies = opaco | cristal`) y se aplica a las superficies abiertas.
- Dock más recogido y opaco, como en la maqueta: menos aire entre iconos (12 px) y alrededor (13 a los lados, 12 arriba y abajo), fondo sin transparencia y teñido un 7 % del color de acento (el filo sale del propio fondo, sin acento propio) y, al señalar, una placa opaca un poco más clara que sobresale 4 px del icono (antes quedaba escondida detrás), y el icono sube 2 px. La app que tiene el foco lleva una rayita de 12 px en vez del punto gris de las abiertas. El tamaño de icono sigue siendo el de Ajustes.
- Animación «Efecto escala» (cuando el usuario la elige en Ajustes → Escritorio, sin tocar «Efecto genio» ni «Sin animación»): minimizar y restaurar desde el dock escalan con curva suave anclada hacia el icono correspondiente; maximizar, restaurar, encajar y volver a un grupo dividido usan el muelle rápido; y traer una ventana al frente aplica un sutil pulso de escala (`0.96 -> 1.0`).
- Cambio de tema y vista de escritorios (`Meta+W`): la píldora de batería actualiza su icono en el mismo fotograma al pasar de claro a oscuro o cambiar el contraste, y cerrar la vista de escritorios con `Esc` o desde el shell anima la salida de la franja y de las ventanas juntas en lugar de cortar la franja de golpe.
- Ventanas maximizadas y carga inicial: la configuración inicial y los cambios de tamaño/decoración usan `area_util` y re-alinean el buffer al área exacta (incluidas segundas ventanas del mismo programa y XWayland), mientras que las pantallas de carga o ventanas con tamaño fijo (como Vesktop mientras carga) se mantienen centradas en vez de irse a la esquina superior izquierda.
- Compartir aplicación concreta y su audio: el diálogo del portal de pantalla (`ScreenCast`) permite elegir entre **Aplicaciones** (ventanas abiertas, incluidas minimizadas o de otros escritorios, con seguimiento de redimensionado en vivo) y **Pantallas**, con un interruptor para aislar y enrutar por PipeWire el **audio** exclusivo de la aplicación compartida (Discord, Vesktop, navegadores).
- Compartir pantalla recuerda la fuente cuando la app lo pide (`persist_mode` del portal): OBS, al volver a abrirse, sigue capturando la misma pantalla o la misma aplicación sin preguntar. La pantalla se recuerda por su conector y la aplicación por su `app_id`; si ya no está, sale la tarjeta como siempre. El permiso se retira desde el almacén de permisos del portal (`flatpak permission-remove screencast <token>`).
- Desconectar los Buds desde su aviso se ve: los aros se vacían uno tras otro con un halo que se apaga, las fotos pasan a gris tras una pasada de luz y la cabecera recibe la insignia del enlace cortado; después, el sello gris de «Auriculares desconectados». Con «Reducir movimiento», el sello directamente.
- Teclas especiales con aviso en pantalla: al dejar Mayús, Ctrl o Alt puestas para la siguiente tecla, al bloquearlas con dos toques y al soltarlas sale el OSD («Mayús bloqueada», «Ctrl para la siguiente tecla»…). Gastarla con la tecla siguiente no avisa.
- Launchpad y buscador más rápidos al reabrirse: tienen su propio renderizador y ya no tiran los iconos de la caché al cerrarse (el primer fotograma del launchpad pasaba de ~180 ms; ahora 11–15 ms en debug).
- Explorador: copiar o cortar archivos los deja también en el portapapeles del sistema, para pegarlos en Dolphin, Nautilus, un chat o una terminal (ruta como texto). Cortar se respeta en GTK y en KDE.
- Escritorio: `Ctrl+V` y «Pegar» aceptan archivos del Explorador y de otros gestores. Los archivos cortados se mueven y los copiados permiten elegir entre una copia y un acceso directo. Si el nombre ya existe, la copia o el archivo movido recibe un sufijo como «(2)».
- Registro de la sesión persistente en `~/.local/state/bookos/sesion.log`, con el de la sesión anterior al lado (`sesion-anterior.log`) para poder mirar qué pasó tras un cuelgue y reinicio.

## 0.2.3

- Bloqueo (Meta+L): la música se actualiza cada segundo (barra y tiempos avanzan) y la barra se pulsa o se arrastra para ir a otro punto de la canción. Tarjeta nueva al estilo del Player: carátula grande, título en negrita, pastilla de calidad («Opus | 134 kbps»), tiempo transcurrido y restante a los lados de la barra y mandos sin placa. Play/pausa cambia de icono al pulsarlo. Con BookOS Player salen además aleatorio y repetir a los lados, como en el Player (puestos, sobre una placa; repetir la canción lleva el «1»); con otros reproductores, los tres de siempre.
- Selectores segmentados (ruido de los Buds, modo de Apariencia, modo de energía): la pastilla se desliza con el muelle del Player, pasándose un poco y volviendo. En Apariencia, cambiar entre Automático, Claro y Oscuro desliza la pastilla al instante mientras el fondo y los ajustes GTK cambian en segundo plano, sin parón previo ni reinicio del recorrido, y manteniendo el cursor por delante durante el fundido.
- Isla: abrirla, el menú ⋯ y «A continuación» estiran o encogen la tarjeta en su sitio; antes volvía a aparecer desde pequeña. Pasar de una actividad a otra con la isla abierta ya no va a tirones.
- Vista de escritorios (cuatro dedos hacia arriba): las ventanas de las miniaturas llevan las esquinas redondeadas, también las maximizadas, que asomaban en pico. La isla se va en cuanto empieza el gesto, en vez de quedarse encima de las miniaturas.
- Centro de control, en claro: lo que suena en grande conserva el color de la carátula de la celda pequeña.
- Buscador (Meta+Espacio) que aprende: recuerda lo que eliges, cuándo y qué escribiste para llegar. Con el campo vacío ofrece lo que sueles abrir a esta hora (apps, acciones como «Modo oscuro» y archivos que siguen existiendo), con más peso para lo de hoy que para lo de hace un mes. Si dos veces escribiste «te» y elegiste Telegram, la próxima va primero aunque Terminal encaje igual. Se guarda en `~/.config/bookos/buscador.conf`; borrarlo lo olvida todo.
- Menú contextual del escritorio, rehecho a partir de los menús de Windows 11 y macOS con el aspecto del HIG. En el fondo: Crear ›, Pegar (solo si hay archivos copiados), Ver › (tamaño de los iconos: pequeño, mediano o grande, y mostrar iconos), Ordenar por › (nombre, tipo, fecha de modificación, tamaño y «Alinear»), Cambiar fondo y Ajustes de pantalla. Sobre un icono: cabecera con su icono, nombre y tipo; botones Abrir, Renombrar y Copiar (en un script, Ejecutar, Editar y Copiar); según el tipo, Vista rápida, Abrir con ›, Abrir en la terminal o Comprimir; Información; los colores de carpeta dentro del menú (pulsar el que ya tiene lo quita; «+» abre el selector); y Mover a la papelera en rojo, al final. Con varios: Copiar, Comprimir y Agrupar en una carpeta nueva. Los submenús llevan flecha de icono y no se reanima la entrada al marcar una opción.
- Atajos sobre el escritorio (con un icono seleccionado y sin ventana con el teclado): Ctrl+C copia como archivos, Ctrl+V pega, F2 renombra, Espacio abre la vista rápida, Alt+Intro la información y Supr manda a la papelera.
- Pegar en el escritorio archivos copiados en otro programa: si se copiaron, pregunta si crear un acceso directo o copiarlos (con lo que ocupan); si se cortaron, los mueve sin preguntar. **El explorador de BookOS todavía no publica lo que copia** (lo guarda solo dentro de la app), así que desde él no funciona aún; sí desde Dolphin, Nautilus o el propio escritorio.
- Accesos directos en el escritorio: el icono del original con una marca blanca de flecha abajo a la izquierda; si el original ya no está, una hoja gris con la marca naranja. Su menú ofrece Abrir, Mostrar el original, Información y Quitar el acceso directo.
- Diálogos nuevos del escritorio: Renombrar (con el error debajo si el nombre no vale o ya existe), Información (tamaño, ubicación, fecha, con qué se abre y, en un script, el interruptor «Ejecutar como programa») y Vista rápida (imágenes PNG/JPEG/WebP, la primera página de un PDF, el principio de un texto).
- Menú del dock como el de macOS: con varias ventanas, su lista por título con la activa marcada (pulsar una la trae delante); Nueva ventana y las acciones propias de la app (p. ej. «Nueva ventana privada»); Opciones › con Mantener en el dock y Abrir al iniciar sesión (`~/.config/autostart`); Cerrar o Cerrar todo. Con la app cerrada, sus tres archivos recientes, Abrir y Opciones ›.
- Sesión en inglés sin textos en castellano: centro de control (No molestar sale como «Silence», que cabe en la píldora), avisos, sonido, Wi-Fi, Bluetooth, brillo, isla (temporizador, grabadora, calendario, Zenith, menú ⋯), bloqueo y su menú de apagado, Launchpad («N apps», «Folder»), calendario (días y «Today»), menús (Super, Delete, Space, Alt+Enter), compartir pantalla, proyección, captura, buscador («Settings: display»…), Buds, avisos del compositor (cuentagotas, emoji, batería baja, capturas, cámara, touchpad) los valores por defecto de dock y escritorios («Desktop N») y los nombres de lo que se crea en el escritorio («New folder»). Los nombres ya guardados en `panel.conf` y los de las capturas y su carpeta («Captura … a las …», «Imágenes/Capturas») no cambian. En castellano todo sigue igual.

## 0.2.2

- Lo que suena en grande (centro de control), rehecho como la maqueta del lienzo: mide lo que ocupa; fondo en degradado opaco del color de la carátula (sin marrones); arriba volver, el icono y nombre de la app y un botón redondo con la salida de audio que abre su lista (Buds, altavoces, cable, HDMI con pantalla), que se cierra con un clic fuera o Esc. Carátula cuadrada o, si es la miniatura de un vídeo, 16:9 con el selector Portada | Vídeo a la misma altura. Título a la izquierda con ♥ (favoritos de BookOS Player). Barra a todo el ancho que engorda de 6 a 12 al agarrarla. La etiqueta de calidad (también «Vídeo») despliega un bloque «formato → salida» con datos del archivo y el nombre del códec si lo anuncia el sistema; los bits PCM describen la entrada al sumidero, no lo que viaja por Bluetooth. Aleatorio y repetir en gris si el reproductor no los da. La carátula nueva entra desde el lado al cambiar de canción; pausar no la mueve.
- Reproducir/pausa en el centro de control ya no parpadea pausa → play → pausa.
- Apariencia (menú del logo), como la mesa del lienzo: tarjeta de 336 con título 15/600; el modo con el selector de «Modo de energía» (Automático · Claro · Oscuro, pulgar que se desliza); acentos en su grupo con el elegido marcado por aro de su color y ✓; la rejilla de fondos ofrece las familias de la versión 0.7 (Albera), con aro opaco y «+» para abrir la galería completa en Ajustes › Fondo de pantalla (y muestra la miniatura del fondo personalizado cuando está activo, volviendo al botón normal al elegir uno del sistema). Todo opaco; Tab recorre las secciones y las flechas eligen; con Automático las miniaturas de fondo siguen al tema que se aplica.
- Lector de pantalla: el panel, el dock, la isla, los avisos y las tarjetas existen para Orca (AT-SPI2, con AccessKit). Cada botón dice su nombre y lo que enseña («Batería, 68 %, quedan 3 h 30 min»); pulsar desde Orca hace lo mismo que el ratón. La tarjeta de Wi‑Fi describe su interruptor, sus redes y el campo de clave; las demás tarjetas, de momento, solo su título. La isla anuncia el cambio de canción o de actividad sin repetir el segundero; los avisos se anuncian al llegar (los críticos interrumpen).
- Meta+Alt+L enciende o apaga el lector de pantalla (Orca), con aviso «Lector de pantalla activado/desactivado»; queda guardado para la próxima sesión. Antes Meta+Alt+L bloqueaba la pantalla, como Meta+L.
- Meta+Alt+P lleva el teclado al panel: flechas recorren, Inicio/Fin a los extremos, Tab salta al dock y vuelve, Intro o Espacio activan, Esc devuelve el teclado a la ventana. Un anillo de 2 px marca el control; al cerrar una tarjeta con Esc vuelve al botón que la abrió. Una barra apartada vuelve mientras tiene el foco.
- Acerca de este equipo, rehecho como la maqueta del lienzo: diálogo de 420 con radio 26 sin velo; render del Book5 Pro con el escritorio azul en pantalla; nombre en 22/700 y «BookUI 0.2.0 · Fedora Linux 44»; ficha agrupada como Ajustes (Chip, Gráficos, Memoria, Almacenamiento con lo libre, Pantalla con pulgadas del EDID y resolución, Número de serie); el número se destapa letra a letra y se tapa al revés; «Más información · Ajustes ›» y «Copiar la ficha», que copia al portapapeles sin cerrar y dice «Ficha copiada».
- Buscador (Meta+Espacio) con ámbitos, como las acciones de Spotlight: escribir «zenith» o «archivos» y un espacio lo convierte en una píldora delante del texto, y desde ahí lo escrito es para él; Retroceso con el campo vacío la quita. Con dos palabras o más salen «Preguntar a Zenith» y «Buscar en archivos» al final de la lista: Intro pregunta ya, Tab entra en el ámbito. También vale con @ delante («@zenith busca un archivo de BookOS-HIG»): Zenith contesta en la primera fila, «BookOS-HIG está en ~/Descargas/BookOS», con la ruta completa debajo, e Intro la copia; los archivos van debajo para abrirlos (la píldora «Explorador» dice quién lo hará) y al final, siempre, preguntarle. Si no hay nada, lo dice. Los archivos salen de `plocate` (sin carpetas ocultas) y se abren en el Explorador con el archivo seleccionado.
- Zenith acepta órdenes escritas: `bookos-assistant --preguntar «texto»`; las trata como dichas, en la misma isla.
- Avisos con el color del fondo de pantalla: la tarjeta toma el matiz dominante del fondo, mezclado y opaco (azul pizarra en oscuro, azul pálido en claro), con radio 22 y un filo de 1 px del mismo tono; los de atrás en la pila, sobre una base más honda del mismo tinte.
- Aviso de los Buds al conectarse: el render de la pareja en el sitio del icono y un aro por pieza (Izq., Dcha., Estuche) con su foto dentro y el porcentaje; verde, ámbar por debajo del 20 %. Sustituye a la isla al conectar; la isla sigue para la batería baja de los Buds. Al señalarlo salen dos botones: «Ajustes de sonido» (abre Ajustes en la página de los Buds) y «Desconectar» (corta el audio por BlueZ; confirma con «Auriculares desconectados»).
- Avisos con botones: en reposo enseñan solo lo que dicen y la hora («ahora», «hace N min»); al pasar el puntero la ✕ sustituye a la hora y, tras 150 ms, se despliegan las acciones con un muelle suave. El botón secundario se aclara al señalarlo. «Responder» abre un campo dentro del aviso (Intro o la flecha envían, Esc borra y luego cierra el campo). Se descartan arrastrándolos: a la derecha los quita de la lista, hacia arriba los guarda en el centro, y dos dedos a la derecha en el touchpad también los quitan. Mientras el puntero está encima no se van solos; al dejarlos les quedan 2 s. Pulsar un botón o enviar una respuesta no cierra el aviso de golpe: se convierte en una confirmación (✓ verde y «Respuesta enviada» con lo escrito debajo, o el nombre del botón) que se queda 1,2–1,6 s y se va.
- Visión (Ajustes › Pantallas): tamaño del texto (100–200 %), tamaño del cursor (16–64 px) y alto contraste. El cursor se cambia en caliente para lo que dibuja el compositor; las apps GTK siguen el texto al momento, las X11 y Qt lo cogen al relanzarse. **El texto no cambia en el panel, el dock ni los avisos de BookOS** (cajas de alto fijo). El alto contraste incluye ahora el texto secundario y los avisos, que antes seguían teñidos.
- Teclado accesible (Ajustes › Accesibilidad › Teclado): **teclas especiales** (Mayús, Ctrl y Alt, también AltGr, se pulsan de una en una: un toque vale para la tecla siguiente, dos la bloquean y un tercero la libera; un clic de ratón también la gasta) y **teclas lentas** (una tecla solo cuenta si se mantiene 0,3–1,5 s; soltada antes, no llega a nadie). Meta queda fuera de las especiales porque su toque abre el launchpad. Todavía no hay indicador en pantalla de qué modificador está puesto.
- Reducir movimiento (Ajustes › Accesibilidad › «Efectos y movimiento»): con «Reducidos» ya no hay desenfoque ni animaciones de ventana, y ahora tampoco el zoom de entrada del OSD y de los avisos, la entrada y la sacudida de la isla, ni el deslizamiento de la barra de brillo; las aplicaciones GTK reciben `enable-animations = false` y las que leen el portal, `reduced-motion`. Se enciende solo con la batería por debajo del 20 % sin cargador (en ese caso las apps GTK no se enteran hasta el siguiente cambio de ajustes).
- Alt+Tab y Meta+Tab: la tarjeta es opaca y lleva un filo de 1 px; en claro usa el gris de fondo del sistema, para que se vea dónde empieza sobre una ventana blanca.
- Aviso de batería baja: al bajar del 10 % sin cargador, una vez por descarga (vuelve a salir tras enchufar o pasar del 15 %). Pila ámbar con su nivel por icono y una barra debajo; sale también con «No molestar» y a pantalla completa.

## 0.2.0

- Fondo de pantalla: Ajustes › Fondo de pantalla elige cómo encaja la imagen, como en Windows: Rellenar (de serie), Ajustar, A lo ancho, Estirar y Normal (tamaño real, centrada). Vale para imágenes y vídeos, y el cristal del panel y del dock, y las miniaturas de escritorios, siguen el mismo encuadre. Se guarda en `panel.conf` (`fondo_encaje`) y viaja por `ApplyConfig`. Antes la imagen siempre se estiraba y se deformaba si no tenía la forma de la pantalla.
- Diagnóstico: coste de pintura del shell (`shell_ms`), entrada hasta presentación (`entrada_ms`) y primera presentación de cada emergente (`abrir_ms`). Incluye la pintura del shell en el presupuesto de fotograma. Las latencias solo se consumen tras un encolado aceptado y su presentación.
- Escritorios: cuatro dedos desplazan la tira continuamente. Al soltar decide la posición proyectada por el impulso reciente; cancelar devuelve el escritorio original. Los extremos ofrecen resistencia. Los atajos usan el mismo muelle, incluida la inversión durante el recorrido.
- Exposición: tres dedos mueven las ventanas hacia sus miniaturas y permiten devolverlas antes de soltar. Abrir, cerrar y redirigir conservan posición y velocidad.
- Launchpad: el pellizco de cinco dedos controla alfa y escala mientras la mano sigue apoyada. Las emergentes comparten un muelle para abrir y cerrar sin reiniciar el movimiento.
- Física compartida: los tokens se expresan con amortiguación y respuesta. El movimiento ordinario usa amortiguación crítica (100 %); solo el impulso capaz de alcanzar el destino permite un 80 %. La proyección integra una deceleración exponencial de constante 200 ms: es un parámetro de movimiento, no una espera de reconocimiento.
- Agarre: apoyar los dedos detiene el recorrido visible; cancelar sin elegir eje lo libera hacia su destino anterior. Los deslizamientos se reconocen tras 10 puntos. El exceso en los límites no acumula distancia invisible al invertir.
- Pantalla táctil: el apoyo resalta los controles del shell y la acción se confirma al levantar el dedo. Salir de una holgura de 10 puntos cancela el toque; solo una zona que admite arrastre puede convertirlo en desplazamiento. Los clientes conservan `wl_touch`. Cancelar el dispositivo o bloquear evita confirmar el botón pendiente.
- Bloqueo: reloj, acceso, música y energía tienen texturas propias. Su entrada no rasteriza por fotograma; escribir solo repinta el acceso. El ejemplo `bloqueo` exporta un PNG de cada capa.
- Dock: el realce se funde y los iconos rebotan mediante composición de texturas. El hover no vuelve a rasterizar la barra.
- Menú BookOS (el del logo, Meta+Z): sin iconos, más compacto y con esquinas de 10 px, como el menú de macOS. El ancho se ajusta a la entrada más larga y «Cerrar sesión» lleva el nombre de la cuenta. Los atajos se dibujan con los símbolos de macOS: Meta+L es ⌘L y Ctrl+Alt+Supr es ⌃⌥⌦. Los menús del dock y del escritorio comparten el radio y el alto de fila.
- Menús (logo con Meta+Z, dock y clic derecho del escritorio): filas de 30 px y esquinas de popover (18), como el resto de emergentes; el realce queda concéntrico con la esquina. En el escritorio, «Color de la carpeta…» va antes de la papelera y solo queda una raya, con lo destructivo al final.
- Bloqueo (Meta+L): el menú de apagado usa texto en peso medio y glifos de 20 px, a juego con el trazo fino de los iconos y con la fila de estado de la que cuelga.
- Foco: una ventana que se abre o se trae al frente mientras otra tiene un menú abierto recibe el teclado (antes subía sin él y había que pulsarla). Cerrar una ventana que no tenía el foco, o un tooltip de X11, ya no se lo quita a la que se estaba usando.
- Batería: la lista de perfiles de energía se pregunta una vez por sesión; abrir la tarjeta lanza un `busctl` menos (8–11 ms).
- Centro de control rediseñado: una rejilla de 4×4 en la que alternan círculos y píldoras. Wi‑Fi y Bluetooth van apilados junto a lo que suena (2×2, teñido con el color de la carátula); debajo, Luz nocturna, Modo oscuro, No molestar, Micrófono, Captura y Mantener despierto, y Pantalla y Sonido en tarjetas con título. Encendido = disco blanco con el glifo en acento. Todo actúa al soltar; mantener y soltar abre el detalle (lista de Wi‑Fi o Bluetooth, o lo que suena en grande con barra de posición y la salida de audio con su códec Bluetooth). Sin la cabecera de usuario ni Avión, Ahorro, Compartir y Bloquear.
- Isla dinámica: en el tono de control del tema (`#1C1C1E` en oscuro; `#D8D8DD` con tinta oscura, gris `#545458` y acento más oscuro en claro) y una actividad a la vez. Pasar a otra con la rueda ya no reinicia la animación: la isla se queda y da un empujón de 2 px y un 3 % en 260 ms. La rueda o dos dedos encima pasan a la siguiente (un paso por gesto); abierta, una columna a la derecha enseña un icono por actividad viva, la actual grande, y pulsarlo la trae. La música compacta es carátula + ondas, sin título; abierta, play en círculo blanco y saltos sin placa.
- Galaxy Buds: los toques (uno reproduce/pausa, dos siguiente, tres anterior) llegan al reproductor: la sesión arranca `mpris-proxy`, que registra los reproductores en BlueZ para AVRCP.
- Efectos reducidos: los muelles saltan al destino y se elimina el bote del dock.
- Mostrar escritorio: cuatro dedos hacia abajo apartan las ventanas siguiendo la mano, y hacia arriba las devuelven si ya estaban apartadas. Se puede deshacer antes de soltar, y al soltar decide la posición proyectada, como en la exposición. La exposición pide el doble de recorrido (480 en vez de 240).
- Exposición: tocar una ventana la sube al frente al instante; la vuelta se pinta con el apilado real.
- Panel: el resaltado del ratón y el de la tarjeta abierta se funden al entrar y al salir, y pasan de un widget a otro cruzándose. El cambio de icono usa un muelle crítico sin rebote, el punto de escritorios se redirige sin reiniciarse al cambiar varias veces seguidas, y «Desconectado» abre y cierra su hueco en vez de empujar a los vecinos de golpe.
- Panel: los widgets se eligen, ordenan y ocultan desde `ApplyConfig` (`centro`, `derecha`) y el cambio se ve al instante, sin reiniciar. Un nombre desconocido o repetido se rechaza con un error en vez de ignorarse, y `GetConfig` devuelve `widgets_disponibles` (solo lectura). Widgets nuevos: `monitor` (CPU, RAM y temperatura del procesador), `trafico` (bajada y subida de red) y `consumo` (vatios de la batería); se actualizan cada 2 s y solo cuestan algo si están en el panel.
- Vista de escritorios (Meta+W): cuatro dedos hacia arriba la abren siguiendo a la mano y, abierta, hacia abajo la cierran. Al soltar decide la posición proyectada por el impulso; cancelar la devuelve. Las ventanas y la franja leen el mismo muelle, así que van a la vez. Antes subir disparaba la apertura a un tercio del recorrido y el resto del movimiento se ignoraba.
- Hoja de atajos: las teclas se dibujan como teclas. Las letras y las flechas van cuadradas y todas con la misma altura; `←/→` y «Flechas» se reparten en una tecla por flecha; Mayús es `⇧`. Los gestos llevan su flecha como tecla tenue.
- Captura de pantalla: la barra de la capa (Impr, Meta+Mayús+S) tiene un tercer grupo. «Sin cursor / Con cursor» deja la flecha fuera de la foto, que es lo de serie; «Sin espera / 3 s / 5 s / 10 s» espera antes de capturar, con la capa ya cerrada, para abrir un menú o quitar la mano. Las dos se recuerdan en `panel.conf` (`captura_cursor`, `captura_retardo`) y viajan por `ApplyConfig`. Las capturas del portal y de `grim` siguen llevando el cursor.
- Todas las ventanas (tres dedos arriba, Meta+Tab): las miniaturas ya no están topadas a 300×250. Crecen hasta el 45 % del ancho y el 50 % del alto de la pantalla, y el reparto elige la rejilla que da la miniatura mayor (2×2 con cuatro ventanas, 4×2 con ocho), sin renunciar a la fila única si pierde menos del 20 %. Deja libres 110 px arriba y abajo para el panel y el dock.
- Emojis: al desplazar la rejilla, la fila que sale se corta contra el borde y la que entra asoma cortada, a tamaño real. Antes la de arriba se montaba sobre la cabecera y desaparecía de golpe, y la de abajo salía encogida.
- Buscador: el resaltado de la elegida se desliza entre filas, la tarjeta crece y encoge con un muelle al cambiar los resultados, el realce del ratón se funde y aparece en su sitio sin caer. Ejemplo `buscador_png` → `/tmp/buscador/` con capturas a mitad y el coste de repintar.
- Tarjetas: interruptores, OSD, teclado en pantalla, desplazamiento de emojis y menús del greeter usan muelle crítico en vez de curva con duración; pulsar a mitad conserva la velocidad. Bluetooth, Wi-Fi y la Estación de Control dicen «No conectado» donde antes ponían «Emparejado», nada o «Sin conexión».
- Cambiar de escritorio con cuatro dedos: el aviso «Escritorio N» sale al soltar y solo si se llega; antes salía al empezar a mover. El fondo se desliza a la misma velocidad que las ventanas en pantallas con escala distinta de 1: corría a la mitad y la costura se quedaba a media pantalla.
- Estación de Control: las baldosas, las tarjetas de Wi-Fi y Bluetooth, los botones de la cabecera, del volumen, del brillo y de la música actúan al soltar encima, no al apretar. Al apretar la baldosa se hunde (encoge un 8 % y se oscurece) con un muelle; salirse antes de soltar la devuelve y no hace nada.
- Tarjetas de Wi-Fi y Bluetooth: apagados, enseñan «Wi-Fi apagado» o «Bluetooth apagado» en el centro en vez de la lista de dispositivos «No conectado».
- Tarjeta de Bluetooth: dos secciones, «Mis dispositivos» y «Otros dispositivos» (lo que BlueZ descubre mientras está abierta; para al cerrarla), con el icono de cada tipo (auriculares, móvil, ratón, teclado, altavoz) y sin los que solo traen su dirección por nombre. Pulsar uno emparejado lo conecta («Conectando…»); uno nuevo se empareja y abre Ajustes para confirmar el código. Los Galaxy Buds conectados se despliegan con la batería de cada pieza, el control de ruido (Cancelación, Ambiente, No), «Desconectar» y «Ajustes de los Buds». El desplegable sale de bookos-budsd: sin él, la fila se comporta como cualquier otra.
- Barras de Pantalla y Sonido del centro de control, y las de la tarjeta de Brillo: la misma barra, de 10 px en reposo (antes 6) y 15 al agarrarla, blanca y sin tirador, con un punto al llegar al mínimo e iconos a los dos lados.
- Tarjeta de Brillo: una tarjeta con título por barra (Pantalla y Teclado) y la Luz nocturna como fila con interruptor. «Auto» pasa a ser un interruptor con nombre (antes, una chapa AUTO y un botón redondo con una «A»); la marca de lo que pondría el sensor es un punto bajo la barra y «Restablecer» vuelve a ese nivel. El teclado va por sus cuatro niveles (Apagada, Baja, Media, Alta). Al llegar al mínimo del 5 % lo explica.
- Tarjeta de Wi-Fi: la red conectada arriba («Conectado · Excelente»), «Redes conocidas» y «Otras redes» (con un «buscando…» al abrir, que pide un escaneo), icono por intensidad en tres escalones y candado en las protegidas. Conectar a una guardada o abierta muestra «Conectando…». La clave de una red nueva sigue pidiéndola Ajustes.
- Tarjeta de batería: el porcentaje a la derecha del título y del estado, y el modo de energía como una cápsula con una píldora que se desliza al elegido, con su descripción debajo. «Preferencias de batería…» pasa a una fila de texto.
- Icono de batería del panel: una píldora con el porcentaje dentro, que se invierte donde lo cubre el relleno; verde con un rayo al lado mientras carga o está enchufado, y el tiempo restante fuera si lo hay.
- Tarjeta de Notificaciones: los avisos de una misma app se agrupan en una pila (el más nuevo delante, con el número y dos capas asomando); pulsarla la abre, y la cabecera del grupo tiene la app como botón para abrirla, «Mostrar menos» y una ✕ que borra el grupo. Un grupo largo enseña cuatro y «Mostrar N más». **Pulsar un aviso hace su acción por defecto** (abrir la app o la conversación) y lo descarta; sin ella lo despliega, y si no hay nada que desplegar lo cierra. Al pasar el puntero salen un chevron (desplegar sin abrir), un menú ⋯ (Abrir, Silenciar/Activar avisos de la app, Ajustes de notificaciones, Borrar) y la ✕; desplegado enseña el cuerpo entero y sus botones, con «Abrir» el primero. Los urgentes salen de las pilas y van siempre arriba; un punto marca lo no leído; las barras de progreso y el icono de cada app van en la tarjeta. La lista se desplaza con la rueda. «Borrar» y los ajustes son botones grises; «No molestar» es una fila con interruptor y, al activarlo, sus cuatro duraciones en píldoras y la nota de que las urgentes siguen sonando. Cada aviso o pila de una app silenciada enseña la etiqueta «Silenciada» y su estado se guarda en `notificaciones_silenciadas`.
- Teclado en pantalla: interruptor propio en Ajustes › Pantallas (`teclado_pantalla` en panel.conf); apagado, el táctil sigue funcionando y el teclado no sale.
- Guiones anidados: `deslizar inicio 4`, `deslizar avance dx dy`, `deslizar fin|cancelar` y `pellizcar inicio 4`, `pellizcar avance escala`, `pellizcar fin|cancelar`. Admiten los milisegundos hasta la siguiente orden al final; permiten capturar con los dedos apoyados y atraviesan `input::handle`. El recorrido reproducible está en `crates/bookos-comp/tests/movimiento_020.guion`.
- Verificación táctil: `dedo widget volumen`, `dedo apoyar x y`, `dedo mover x y`, `dedo soltar|cancelar` separan las fases. `comprobar emergente nombre|ninguna` hace fallar el guion si una tarjeta se confirma antes de tiempo o tras cancelar.
- Color de carpeta: arrastrar rápido por el selector de color libre ya no se atasca. Cada repintado cuesta un tercio y se junta en uno por fotograma, también en los demás arrastres dentro de una tarjeta, como el del volumen.
- Cuentagotas: después de elegir un color, la rueda y los clics vuelven a llegar a la ventana de debajo sin tener que mover antes el ratón; la suelta del clic que elige ya no le llega.
- Cuentagotas: una lupa sigue al puntero con 15 × 15 píxeles ampliados, el central marcado y el hex debajo; el clic copia ese píxel. Lleva borde oscuro para verse sobre blanco.
- Barra superior: tamaño pequeño, mediano o grande en Ajustes › Escritorio (`panel_tamano` en panel.conf). Todo el panel crece a la vez y el alto se ajusta ±10 % al alto de la pantalla.
- Launchpad: su icono del dock va por el tema de iconos (claro, oscuro, tintados) como el resto de apps; el cohete guardado en panel.conf se cambia solo.
- Acerca de: dibujo del Galaxy Book5 Pro o del Book5 Pro 360 según el modelo; los demás equipos, uno de frente.
- Buscador: «brillo 30» o «volumen 50» (también `brightness`, `volume`, con o sin `%`) dan una fila que lo pone con Intro y enseña el aviso de siempre.
- Zenith en la isla: la onda de «Te escucho…» sigue la voz de verdad (antes no recibía el nivel y quedaba plana); «Pensando…» lleva una onda propia que recorre las barras; un error se sacude dos veces y media al aterrizar la tarjeta. Con las animaciones de la isla apagadas, la onda se queda quieta y no hay sacudida.
- Zenith, pulsar para hablar: mantener Meta+Alt+A (o la tecla remapeada al asistente) más de 400 ms escucha sin cortar en los silencios y envía al soltar; la isla dice «Suelta para enviar». Un toque sigue escuchando y cortando solo. Un clic fuera mientras escucha lo minimiza a la burbuja sin dejar de escuchar; Esc y la ✕ cancelan.
- Zenith: sale en la isla aunque las actividades estén apagadas en Ajustes. El brillo de borde se funde al aparecer y al irse (antes se encendía y apagaba de golpe) y, mientras escucha, se aviva con la voz; la píldora crece hasta un 4 % al hablarle y la onda sigue la voz sin escalones.
- Zenith: nueva animación del borde al activarlo. Un filo blanco recorre el contorno, cede a la luz con los colores del fondo, que corre despacio mientras escucha y se ensancha con la voz, y más deprisa mientras piensa; se abre más arriba, junto a la isla, y se recoge al apagarse.
- Zenith: la píldora de la isla es más estrecha (de 440 a 300) y de una línea, con un canto de color que gira, un orbe que late con la voz y una onda de colores; mientras dictas se ve el final de la frase.
- Zenith: la isla sigue a la vista aunque el panel esté oculto; las demás actividades se van con él.
- Gestos: en la exposición de tres dedos, pulsar mientras se abre elige la ventana que se ve debajo del cursor. Con cuatro dedos, subir la mano con algo de deriva lateral ya no cambia de escritorio.
- Vista de escritorios: la ✕ de las ventanas es un botón redondo con fondo propio, que se ve sobre cualquier ventana y se pone rojo al señalarlo.
- Meta+Tab y exposición: debajo de las miniaturas sale la aplicación de la ventana elegida, con icono y nombre grandes, y el título de la ventana debajo.
- Pantalla de acceso: la contraseña se ve con los mismos puntos grandes del bloqueo y el texto del campo es algo mayor. Hora y fecha van igual en las dos pantallas.
- Pantalla de acceso: al confirmar la contraseña o reconocer la huella aparece
  el logo de BookOS con la barra de carga. El escritorio recoge esa composición
  al arrancar. Las preguntas adicionales de PAM devuelven el foco al formulario.
- Bloqueo (Meta+L): en vez de los tres puntos, batería, red y botón de apagado arriba a la derecha, como en la pantalla de acceso.
- Zenith: al llegar la respuesta o un error, la píldora se despliega en tarjeta en su sitio, sin desaparecer y volver a crecer; minimizar y volver hacen la entrada completa en el sitio nuevo, sin teletransportarse.
- Selector de emojis: 21 nuevos (🏳️‍⚧️ bandera trans, ⚧️, 🥀 rosa marchita, 🫶, 🥹, 🫠, 🫡, 🩷, 🩵, 🩶, 💅, 🫂, 🌷, 💐…). La bandera arcoíris pasa a Banderas y se encuentra también por «gay» y «lgtb».
- Selector de emojis: pasar el ratón ya no va a tirones; cada repintado baja de 12,4 a 4,0 ms (debug) al no pintar los fondos de celda y de categoría que no se ven.
- Panel: pasar de una tarjeta a otra (clic en otro widget, Meta+Z → Meta+X) abre la nueva al instante, como una barra de menús. Antes esperaba a que la anterior terminara de salir: ~500 ms por cambio.
- Hoja de atajos: mantener Meta sola un segundo enseña todos los atajos de teclado y gestos; al soltarla se va sin abrir el launchpad. También desde el buscador («Atajos de teclado»).
- Buscador: se cierra tras cualquier acción (luz nocturna, mantener despierto, nuevo escritorio seguían con él abierto y parecía que no hacían nada); «Mantener despierto» desde el buscador ahora sí lo cambia; los lanzadores cuyo `TryExec` no existe ya no salen (el `bookos-captura` roto tapaba la acción de captura).
- Guiones anidados: `apretar tecla` y `levantar tecla` para mantener una tecla pulsada.
- Launchpad: los puntos de página se pulsan y llevan a su página; con el dock escondido ya no se le reserva su franja y los puntos bajan al fondo.
- Avisos más compactos: el texto va bajo el título, a la derecha del icono, y no debajo del icono; uno de una línea pasa de 85 a 75 de alto. El de conectar o desconectar el cargador sale en el idioma de la sesión («Charger connected» en inglés).
- Cristal del panel y del dock: el fondo se sube ya reducido a un octavo (−49 MB de memoria de GPU medidos en anidado), con el mismo aspecto.

No se añade una pausa para entrar en multitarea: el gesto actual controla la
exposición directamente y no comparte un recorrido de «ir a casa» que haya
que distinguir por aceleración. El desenfoque de movimiento y el estiramiento
quedan fuera hasta medir los saltos entre fotogramas en la sesión DRM;
no se introducen como efecto global.

Validación de estos ajustes: 656 pruebas superadas y una ignorada, compilación
del workspace y Clippy sin avisos nuevos. El guion anidado comprueba apoyo,
cancelación y liberación, además de las inversiones de gesto. Se detectó una
limitación intermitente al tomar capturas consecutivas: algún PNG omite las
ventanas, aunque las trazas conservan las cuatro mapeadas, con alfa 1 y sin
cambios de geometría. No se ha aislado la causa; las capturas no sustituyen
la validación pendiente en DRM y con dispositivos físicos.

Medidas locales (perfil dev con dependencias optimizadas, 2880×1800): antes,
6,02–6,38 ms por tecla del bloqueo y 9,06–10,16 ms con música; con la capa de
acceso, 2,37–2,86 ms en ambos casos. El hover del dock costaba 1,38 ms por
pintado; las pruebas de la nueva ruta verifican cero invocaciones de pintura
para el movimiento del bloqueo y el hover.

En 30 arranques de cada reproductor con `--help`, `pw-play` dio mediana
0,243 ms y máximo 1,135 ms; `canberra-gtk-play`, 0,226 y 0,352 ms. Se conserva
la reproducción actual y se añade `arranque_ms` a las trazas de depuración
para medir también los eventos de la sesión real.

Quedan condicionados a medición en sesión DRM: precalentar tarjetas si
`abrir_ms` supera un fotograma, sustituir el audio si el arranque supera ese
plazo y confirmar el plano del cursor tras despertar. El registro anterior
contiene fallos de prueba del plano, pero no demuestra que todos los
movimientos caigan a composición. El controlador es `xe`; los estados de PSR
y panel replay no se han podido leer: sus parámetros y debugfs no son
accesibles con los permisos de esta sesión. No se han
cambiado VRR, PSR ni ajustes de potencia. El anidado comprueba los flujos y la
composición visual, no la suavidad a 120 Hz ni DPMS.

Para repetir la batería de forma aislada, usar `XDG_CONFIG_HOME` temporal y
`--test-threads=1`: las pruebas existentes comparten la paleta global y el
buscador lee las sugerencias de `usos.conf` del usuario.

Cada función nueva o mejorada se apunta aquí en la versión en la que entra.

---

## Atajos de teclado

| Atajo | Qué hace | Versión |
|---|---|---|
| Meta | Abrir o cerrar el launchpad | 0.1.0 |
| Meta+Espacio | Buscador de aplicaciones, ajustes y acciones | 0.1.0 |
| Meta+Return · Ctrl+Alt+T | Abrir un terminal | 0.1.0 |
| Alt+Tab | Elegir aplicación por icono | 0.1.0 |
| Meta+Tab | Elegir ventana por miniatura | 0.1.0 |
| Meta+F | Maximizar o restaurar | 0.1.0 |
| Meta+flechas | Encajar en media pantalla; otra flecha, en un cuarto | 0.1.0 |
| Meta+Q | Cerrar la ventana | 0.1.0 |
| Meta+H | Minimizar | 0.1.0 |
| Meta+W | Vista de escritorios | 0.1.0 |
| Meta+Ctrl+D | Mostrar el escritorio | 0.1.0 |
| Meta+1…5 | Ir a un escritorio | 0.1.0 |
| Meta+Ctrl+← / → | Escritorio anterior / siguiente (con Mayús, llevándose la ventana) | 0.1.0 |
| Meta+Esc · botón de encendido | Diálogo de apagado | 0.1.0 |
| Meta+L | Bloquear | 0.1.0 |
| Meta+Mayús+S | Captura de pantalla | 0.1.0 |
| Meta+Z · Meta+X · Meta+E | Menú BookOS · Centro de control · Explorador | 0.1.0 |
| Meta+Alt+B · Meta+Alt+D | Panel o dock: esquivar ventanas o siempre visibles | 0.1.0 |
| Meta+Alt+T | Ventana siempre encima | 0.1.0 |
| Meta+Alt+F | Panel de diagnóstico (fotogramas) | 0.1.0 |
| Alt+F3 | Menú de la ventana | 0.1.0 |
| Meta+arrastrar | Mover la ventana (botón derecho: redimensionar) | 0.1.0 |
| Ctrl+Alt+F1…F12 | Cambiar de terminal virtual | 0.1.0 |
| Meta+. | Selector de emojis | **0.1.1** |
| Meta+Alt+C | Cuentagotas: copiar el color de la pantalla | **0.1.1** |
| Meta+Alt+S · Meta+Alt+Mayús+S | Salvapantallas, en su estilo o en el otro | **0.1.1** |
| Meta+Alt+O | Apagar solo las pantallas, sin suspender | **0.1.1** |
| Meta+Ctrl+Mayús+B | Reiniciar los gráficos | **0.2.4** |

Las teclas que Linux no usa (Copilot y similares) se pueden remapear en
`teclas.conf` desde 0.1.0. En 0.1.1 pueden apagar la pantalla o poner el
salvapantallas.

## Gestos del touchpad

| Gesto | Qué hace | Versión |
|---|---|---|
| Pellizco de 5 dedos hacia dentro / fuera | Abrir / cerrar el launchpad (con 4 hasta la 0.2.0; en la 0.2.0 se lee del touchpad, porque libinput no emite gestos de 5) | 0.1.0 |
| 4 dedos a un lado | Cambiar de escritorio | 0.1.0 |
| 4 dedos abajo | Apartar las ventanas y ver el escritorio | 0.1.0 |
| 4 dedos arriba | Devolver las ventanas o, si no hay, vista de escritorios | 0.1.0 |
| 3 dedos arriba / abajo | Ver todas las ventanas / cerrar esa vista | 0.1.0 |
| Pellizco de 2 dedos | Zoom de la aplicación (pasa a la ventana) | 0.1.0 |

**0.1.1:** la vista de todas las ventanas sale desde donde está cada una, en
vez de aparecer de golpe. Al apartar las ventanas, se van animadas por el borde
y vuelven por donde se fueron. Ahora se recuerda por escritorio, y cambiar de
escritorio ya no las devuelve. En el modo kiosko no hay gestos.

**0.2.0:** escritorios, exposición y launchpad siguen al dedo hasta soltarlo;
los dos dedos de zoom siguen reservados a la aplicación.

## Pantalla táctil y teclado en pantalla — 0.1.1

- La pantalla táctil funciona: toques y arrastres llegan a las ventanas, y
  donde no hay ventana hacen de clic.
- Teclado en pantalla, que sube desde abajo cuando una ventana pide escribir.
  Toma el color del acento.
- Se puede desactivar la pantalla táctil en Ajustes; sin ella, el teclado en
  pantalla se retira.

- Desde el borde de abajo, un deslizamiento corto muestra el dock. Si
  se continúa hacia arriba se abre Aplicaciones recientes con el mismo gesto.
  Volver hacia abajo antes de soltar permite quedarse en el dock o cancelar.
  El borde de arriba sigue mostrando el panel. Las barras se recogen tras
  tres segundos de inactividad y se mantienen mientras esté abierto su menú.
  El primer icono del dock y el menú del escritorio abren Launchpad.
- En Aplicaciones recientes, un barrido horizontal recorre las tarjetas.
  Tocar una la abre, deslizarla hacia arriba pide cerrarla y repetir el gesto
  desde el borde inferior muestra el escritorio.
- Arrastrar el rótulo de una tarjeta hacia un lateral prepara la pantalla
  dividida con la otra ventana reciente disponible. Arrastrarlo hacia el
  centro inferior recupera la ventana flotante. Las parejas comparten tarjeta.
- Deslizar tres dedos en horizontal cambia de escritorio virtual. Al
  mantener el dedo en el dock, en el escritorio o en una barra de título
  del compositor se abre su menú contextual.
- En pantalla dividida, arrastrar el divisor ajusta ambas ventanas. Un toque
  en el divisor abre sus opciones. En una ventana flotante, arrastrar
  un borde ajusta su eje, y arrastrar una esquina inferior ajusta los dos.
- En recientes, ← y → cambian la selección, Intro abre, Supr cierra y Esc
  vuelve. Tab recorre Escritorio y Cerrar todo. ↑ coloca a la izquierda,
  ↓ a la derecha y Mayús+↓ abre la ventana flotante.

## Sonidos del sistema

| Sonido | Cuándo | Versión |
|---|---|---|
| `desktop-login` | Al entrar en la sesión, con el escritorio ya pintado | 0.1.0 |
| `screen-lock` · `screen-unlock` | Bloquear · desbloquear | 0.1.0 |
| `screen-capture` | Hacer una captura | 0.1.0 |
| `audio-volume-change` | Al soltar la tecla de volumen | 0.1.0 |
| `power-plug` · `power-unplug` | Conectar · desconectar el cargador | 0.1.0 |

Tema de sonido propio (BookOS, con respaldo en freedesktop) y opción de
silenciar los sonidos de la interfaz desde 0.1.0.

**0.1.1:** al suspender desde el menú ya no suena el candado. Se oía dos veces,
antes de dormir y al despertar.

## Ventanas y multitarea

| Función | Versión |
|---|---|
| Encajar arrastrando al borde: lados = mitades, esquinas = cuartos | 0.1.0 |
| Barra de título del sistema, con doble clic para maximizar | 0.1.0 |
| Minimizar con efecto «lámpara» hacia el dock; cerrar con la apertura al revés | 0.1.0 |
| Siempre encima | 0.1.0 |
| Escritorios virtuales, también por monitor | 0.1.0 |
| Mover ventanas entre escritorios y monitores | 0.1.0 |
| **Grupos lado a lado**: dos ventanas encajadas forman un grupo con separador arrastrable | **0.1.1** |
| **Grupos en pestañas**, con barra de pestañas propia | **0.1.1** |
| Unir, separar y cambiar de lado a lado a pestañas desde el menú de la ventana | **0.1.1** |
| Los diálogos van con su ventana: al minimizar, mover, cambiar de escritorio o de monitor | **0.1.1** |
| Alt+Tab muestra un grupo como una sola celda | **0.1.1** |

**0.1.1, mejoras:**
- Al maximizar una ventana de un grupo, la otra se queda en su mitad, y al
  restaurarla vuelve el grupo.
- Lado a lado, cada ventana lleva su propia barra: Firefox ya no sale con dos.
- «Siempre encima» se recuerda por aplicación y lo anuncia un aviso.
- Los diálogos nuevos salen sobre su ventana, no en una esquina, y sin el efecto
  de abrir desde el dock.
- Los menús de las aplicaciones X11 (VirtualBox) salen donde deben.
- En pantallas con escala, las aplicaciones X11 reciben el puntero en toda la
  pantalla y su cursor tiene el tamaño correcto.

## Dock

| Función | Versión |
|---|---|
| Aplicaciones ancladas y abiertas, con punto bajo las abiertas | 0.1.0 |
| Menú de cada icono (abrir otra ventana, anclar, cerrar…) | 0.1.0 |
| Esquivar ventanas o quedarse siempre visible | 0.1.0 |
| **Arrastrar iconos para reordenarlos** (el orden se guarda) o sacarlos del dock | **0.1.1** |
| El icono bota al abrir la aplicación | **0.1.1** |

**0.1.1, mejoras:** «Cerrar» cierra también las ventanas minimizadas y las
apartadas. Con la aplicación cerrada, el menú dice «Abrir». Los iconos que
cambian solos (calendario y similares) solo se recargan cuando cambian.

## Panel superior

| Widget | Versión |
|---|---|
| Reloj y calendario | 0.1.0 |
| Batería, con perfiles de energía | 0.1.0 |
| Wi-Fi y Bluetooth, con sus tarjetas | 0.1.0 |
| Volumen y brillo, con sus tarjetas | 0.1.0 |
| Notificaciones (campana con contador y «No molestar») | 0.1.0 |
| Escritorios | 0.1.0 |
| Centro de control | 0.1.0 |
| **«Desconectado» unos segundos junto al icono al perder la Wi-Fi o soltar un dispositivo Bluetooth** | **0.1.1** |

**0.1.1, centro de control:** baldosas más limpias (solo el icono), iconos
macizos, se puede pulsar la barra de la canción para saltar dentro de ella, y en
oscuro lo seleccionado se distingue mejor. La tarjeta Wi-Fi sabe qué redes están
guardadas y permite elegir si se conectan solas.

## Launchpad y buscador

| Función | Versión |
|---|---|
| Launchpad con páginas, carpetas y búsqueda | 0.1.0 |
| Buscador (Meta+Espacio) de aplicaciones y acciones del sistema | 0.1.0 |
| **Sugerencias con el campo vacío: lo que más abres** | **0.1.1** |
| **Calculadora en el buscador** | **0.1.1** |
| **Una aplicación ya abierta lleva a su ventana en vez de abrir otra** | **0.1.1** |
| **Aprende qué eliges, a qué hora y con qué palabras** | **0.2.3** |

**0.1.1, mejoras:** en los dos, lo que más usas sale antes a igual coincidencia.
Las acciones del sistema compiten con las aplicaciones, así que «so» ya
encuentra Sonido. El buscador es más grande y ya no oscurece el fondo.

**0.2.0:** el cambio de página del launchpad y abrir o cerrar una carpeta van
con muelle en vez de con duración fija: sin rebote, y repetirlos deprisa no
da tirones.

## Escritorio

| Función | Versión |
|---|---|
| Iconos de archivos y carpetas, con selección por banda | 0.1.0 |
| Fondos de imagen y de vídeo | 0.1.0 |
| Tema claro, oscuro o automático según la hora | 0.1.0 |
| Acentos de color | 0.1.0 |
| **Menú del botón derecho propio**: abrir, papelera, nueva carpeta, cambiar fondo, pantalla, mostrar u ocultar iconos | **0.1.1** |
| **Color de carpeta** (el mismo que pone el explorador; desde la 0.2.0, con su mismo diálogo: vista previa, color libre y hexadecimal) | **0.1.1** |
| **Acento automático, sacado del fondo** | **0.1.1** |

## Notificaciones

| Función | Versión |
|---|---|
| Avisos flotantes en pila, con botones de acción | 0.1.0 |
| Responder sin abrir la aplicación | 0.1.0 |
| «No molestar» (las críticas pasan) | 0.1.0 |

**0.1.1:**
- Tarjeta más compacta: de 116 a 85 px de alto.
- Otra de la misma aplicación sustituye a la que hay delante en vez de apilarse.
- Sobre un vídeo o un juego a pantalla completa van directas a la campana; las
  críticas, no.

## Bloqueo y sesión

| Función | Versión |
|---|---|
| Pantalla de bloqueo con reloj, música y botón de apagado | 0.1.0 |
| Desbloqueo con huella | 0.1.0 |
| Diálogo de apagado: dormir, bloquear, salir, reiniciar, apagar | 0.1.0 |
| Bloqueo, atenuación y suspensión por inactividad | 0.1.0 |
| **Desbloqueo con PIN** | **0.1.1** |
| **Salvapantallas** (estela o rebote) y apagado de pantalla por inactividad, cada uno con su plazo | **0.1.1** |
| **Pantalla de acceso propia (greeter)**, con el aspecto de la sesión | **0.1.1** |

**0.1.1, mejoras:**
- Tras suspender, la huella sigue funcionando.
- Al despertar, la pantalla de bloqueo sale entera; antes faltaban cosas hasta
  pulsar una tecla.
- La pantalla ya no se enciende un instante al dormir.
- La tarjeta de música del bloqueo va en blanco sobre cristal, como el resto.

## Capturas, pantallas y compartir

| Función | Versión |
|---|---|
| Captura de pantalla o de una zona, a archivo o al portapapeles | 0.1.0 |
| Compartir pantalla en el navegador (Meet y similares), con permiso | 0.1.0 |
| Varios monitores y selector de proyección (Fn+F4) | 0.1.0 |
| Selector de archivos del sistema (explorador de BookOS) | 0.1.0 |
| **Cuentagotas** (Meta+Alt+C): copia `#RRGGBB` y avisa con una muestra; lupa desde la 0.2.0 | **0.1.1** |

## Brillo, luz y energía

| Función | Versión |
|---|---|
| Teclas de volumen, brillo y touchpad, con aviso en pantalla | 0.1.0 |
| Brillo automático (pantalla y luz del teclado) | 0.1.0 |
| Luz nocturna | 0.1.0 |
| Aviso al conectar o desconectar el cargador | 0.1.0 |

**0.1.1:** el brillo automático hace transiciones suaves que se redirigen si
cambia la luz. La luz del teclado se recupera si se recarga su driver.

## Isla de actividades y música — 0.1.0

La isla muestra la canción en curso con carátula, la batería de los Galaxy Buds
(`bookos-budsd`) y otras actividades del sistema.

**0.1.1:** gasta menos memoria; ya no copia las carátulas cada segundo.

## Rendimiento — 0.1.1

- Menos memoria en reposo: un asignador ajustado (de 70,4 a 52,3 MB anónimos tras
  abrir y cerrar launchpad, centro y buscador) y los iconos enormes se reducen
  antes de guardarse.
- El panel, el dock y las tarjetas reutilizan sus búferes en vez de crearlos
  en cada repintado.

## Modo kiosko — 0.1.1

`bookos-comp --kiosko programa`: solo ese programa, a pantalla completa, sin
escritorio, atajos ni gestos. Lo usa el asistente; el compositor termina con el
código de salida del programa.

# Kompas

Mezclador de DJ de escritorio para Windows 11, nativo y ligero, con hasta cuatro platos. Se maneja con ratón y teclado, en español o en inglés.

**[Descargar en la Microsoft Store](https://apps.microsoft.com/detail/9MT3G5WCT86Z)**, gratis, con el nombre Kompas DJ.

*DJ mixer for Windows 11 with up to four decks, in English or Spanish. Free in the [Microsoft Store](https://apps.microsoft.com/detail/9MT3G5WCT86Z) as Kompas DJ. The first steps in English are in [instalador/README.txt](instalador/README.txt).*

![Kompas con cuatro platos](capturas/cuatro-platos.png)

## Qué hace ya

- Dos o cuatro platos con archivos MP3, WAV, FLAC, M4A (AAC y ALAC), OGG Vorbis y AIFF.
- Reproducir, pausar, CUE, CUP, empujones para cuadrar y tempo con margen de ±8, ±16 o ±50 %.
- Bucles de 1/32 a 32 golpes o a mano, saltos por golpes y ocho puntos guardados por pista, que también pueden ser bucles.
- FLX: tras un bucle o un punto, la pista sigue por donde iría. REV: suena hacia atrás y luego vuelve a donde iría.
- BPM y rejilla de tiempos detectados al cargar la pista, también si el tempo varía. Se pueden retocar a mano y se recuerdan.
- Sincronía: un plato sigue el tempo y los golpes del maestro. El maestro es un plato, que cambia solo cuando el actual para, o un reloj propio.
- MIDI Clock: marca el tempo a cajas de ritmos, sintetizadores y otros programas, o sigue el suyo.
- El tono se conserva al cambiar el tempo, y se puede subir o bajar hasta 12 semitonos.
- Formas de onda coloreadas por frecuencia: dentro de cada plato, o juntas una sobre otra para comparar los golpes.
- Por canal: ganancia, que puede igualar sola el volumen de todas las pistas, filtro de un mando, con tres modelos, ecualizador de tres o cuatro bandas, con cuatro modelos, volumen, medidor y lado del crossfader.
- Stems: separa cualquier canción en batería, bajo, voz y lo demás, sin conexión y sin preparar nada antes. Cada parte tiene su onda, volumen, filtro y envío a efectos, y se puede callar o dejar sola. También abre archivos `.stem.mp4`, que ya traen las cuatro partes.
- Platos de remezcla: cualquier plato puede lanzar bucles y sonidos cortos en lugar de una pista, 64 repartidos en cuatro columnas, siempre a tiempo con la mezcla. Se capturan de otro plato con un clic o se traen de un archivo. Lo que lanzas se puede grabar como una secuencia, que se repite sola.
- Dos o cuatro unidades de efectos que se asignan a cada canal, con 45 efectos propios, muchos al compás de la mezcla. Cada unidad lleva tres efectos a la vez, o uno con tres mandos.
- Cada unidad puede ser también una batería de 16 pasos, a tiempo con la mezcla, con 17 kits propios. DUCK baja la pista en cada golpe.
- El filtro de cada canal puede llevar un efecto detrás del mismo mando: Reverb, Delay, Tape Echo, Noise, Gater, Flanger, Phaser, Shifter o Lo-Fi.
- Grabadora de bucles: graba a tiempo unos golpes de la mezcla o de un canal, los repite y suma capas encima. El resultado se puede llevar a un plato de remezcla.
- Entrada en directo: un micrófono, un instrumento u otro reproductor ocupa un plato, con su canal y sus efectos.
- Crossfader, volumen general y limitador para que la suma de platos no sature. BOOST sube la mezcla sin deformarla.
- Grabación de la mezcla en WAV de 24 bits.
- Auriculares aparte de la mezcla: en otro dispositivo del PC, sin tarjeta externa, en las salidas 3 y 4 de la misma tarjeta, o con un cable en Y.
- En Windows, la tarjeta de sonido puede ir en modo rápido o exclusivo para que Kompas responda antes.
- Con una tarjeta de cuatro salidas o más, cada plato puede salir por su par para mezclar en una mesa de verdad.
- Escucha previa: cualquier canción de la lista suena en los auriculares sin cargarla en un plato.
- Biblioteca con carátula, título, artista, BPM, tono, duración y valoración de cada canción, que se ordena por cualquier columna. Las canciones se analizan solas mientras no suena nada, y lo encontrado se recuerda.
- Siete colores para marcar canciones, y un candado que protege su BPM, su tono y su rejilla.
- Tono de cada canción detectado y escrito del 1 al 12 con m (menor) o d (mayor). Combinan bien el mismo número y los vecinos, que además tienen colores parecidos.
- CD de audio: al poner uno, sus pistas aparecen en la biblioteca y se cargan como las demás.
- Favoritos: hasta doce accesos directos a listas y carpetas, encima de las canciones.
- Todos los atajos de teclado se pueden cambiar.
- Listas inteligentes, que se llenan solas con las canciones que cumplen unas condiciones: BPM, tono, género, valoración, cuándo sonaron por última vez…
- En español y en inglés: usa el idioma de Windows, o el que elijas en la ventana de pantalla.
- Pantalla a tu gusto: dos o cuatro platos, mesa a la vista u oculta, biblioteca grande, cuatro colores de onda y disposiciones guardadas con nombre.
- Listas propias, historial de lo que ha sonado cada día y acceso a las grabaciones. Las canciones se arrastran a un plato o a una lista.

La comparación completa con Traktor Pro 4 está en [docs/FUNCIONES.md](docs/FUNCIONES.md), y la disposición de la pantalla, en [docs/DISPOSICION.md](docs/DISPOSICION.md).

## Abrirla en Windows 11

Hay tres formas:

- **Desde la [Microsoft Store](https://apps.microsoft.com/detail/9MT3G5WCT86Z)**, donde se llama Kompas DJ. Es la más sencilla: sin avisos de Windows, y se actualiza sola.
- **Con el instalador** (`Kompas-1.1-instalador.exe`), desde [la última versión publicada](https://github.com/MaleSyrupOG/kompas/releases/latest). Crea los accesos directos y se quita desde Configuración, Aplicaciones, Aplicaciones instaladas. No pide permisos de administrador. Para actualizar, abre el instalador de la versión nueva: tus listas y ajustes se conservan.
- **Sin instalar nada.** Extrae el zip y haz doble clic en `kompas.exe`.

Con las dos últimas, Windows puede avisar de que no conoce al autor, porque el programa no está firmado: pulsa "Más información" y luego "Ejecutar de todas formas".

Para compilarla tú desde el código:

1. Instala Rust desde <https://rustup.rs>. Si te pide las herramientas de C++ de Visual Studio, acepta.
2. Abre una terminal en la carpeta del proyecto.
3. Escribe `cargo run --release`. La primera vez tarda unos minutos.

El programa queda en `target\release\kompas.exe`. Para hacer también el instalador, instala [NSIS](https://nsis.sourceforge.io) y escribe:

```
makensis -INPUTCHARSET UTF8 -DVERSION=1.1 -DEXE=%CD%\target\release\kompas.exe -DSALIDA=%CD%\Kompas-1.1-instalador.exe instalador\kompas.nsi
```

El paquete para la Microsoft Store se hace en PowerShell, con el SDK de Windows instalado:

```
tienda\paquete.ps1
```

Antes de subir una versión, cambia el número en `Cargo.toml` y en `tienda/AppxManifest.xml`, donde lleva cuatro cifras y acaba en 0. GitHub instala el paquete en un Windows de verdad con cada cambio, abre Kompas y guarda una captura.

## Primeros pasos

1. Pulsa "Abrir…" y elige tu carpeta de música.
2. Elige una canción con las flechas y pulsa Intro para cargarla en el plato activo. El plato activo tiene el borde de color y se cambia con F1 a F4.
3. Pulsa 1 para que suene el plato A.
4. Elige el plato B con F2, cárgale otra canción y pulsa T para sincronizarlo. Pulsa 2 y entrará a tempo.
5. Pasa de uno a otro con las flechas izquierda y derecha.

## Altavoces y auriculares

1. Pulsa el botón de los kHz, arriba a la izquierda.
2. En "Altavoces" elige dónde suena la mezcla, y en "Auriculares", tus cascos. Pueden ser dos dispositivos distintos del PC.
3. Para preparar una canción sin que se oiga fuera, cárgala, baja su volumen o deja el crossfader al otro lado y enciende los cascos de su canal (tecla H).
4. A los lados del crossfader están los mandos de los auriculares: el izquierdo pasa de lo que has elegido a la mezcla, y el derecho es el volumen.

Los auriculares Bluetooth llegan con retraso, así que para comparar golpes conviene oír en ellos las dos cosas con el mando izquierdo. Sin auriculares, la escucha previa suena por los altavoces, pero solo si no hay nada sonando.

## Biblioteca

- A la izquierda están las carpetas, tus listas, las grabaciones y el historial. El + crea una lista, corriente o inteligente. Doble clic en el nombre de una corriente lo cambia.
- Arrastra una canción a un plato para cargarla, o al nombre de una lista para guardarla en ella. Dentro de una lista, arrastrar cambia el orden.
- Para oír una canción sin cargarla, señálala y pulsa los cascos, o elígela con las flechas y pulsa Ñ. Abajo a la izquierda aparece su onda: pulsa en ella para ir a otro punto.
- Una lista inteligente se llena sola con las canciones de tu carpeta que cumplen sus condiciones, por ejemplo BPM entre 120 y 128, género que contiene "house" y que no haya sonado en los últimos 30 días. Se pueden pedir todas las condiciones o solo alguna. Doble clic en su nombre las cambia, y con el botón derecho se copia a una lista corriente.
- Tab encoge los platos y deja el resto de la pantalla para la biblioteca. Otra vez Tab lo devuelve a su sitio.
- Arrastra una lista o una carpeta a la barra de encima de las canciones para tenerla en favoritos. Ahí se pueden ordenar arrastrando, y soltar canciones sobre una lista. Se quitan con el botón derecho.
- Pulsa el título de una columna para ordenar, otra vez para invertir el orden y una tercera para volver al original.
- Pulsa una estrella para valorar, y la misma para quitar la valoración. El botón derecho muestra lo demás.
- Pulsa el punto que hay antes del número para marcar la canción con un color. El candado de al lado protege su BPM, su tono y su rejilla: con él puesto no se vuelven a buscar ni se pueden cambiar.
- La marca verde señala lo que ya ha sonado hoy más de 30 segundos.

## Pantalla

El menú de arriba a la derecha ("2 platos" o "4 platos") reúne todo lo que se puede elegir:

- **Platos**: dos o cuatro.
- **Ondas**: dentro de cada plato, o juntas arriba para comparar los golpes.
- **Efectos**: ocultos, dos unidades o cuatro.
- **Mesa**: en el centro u oculta. Sin ella los platos son más anchos, que viene bien con una mesa externa. El teclado sigue manejando volúmenes, ecualizador y crossfader.
- **Biblioteca**: normal, o grande con los platos pequeños. Es lo mismo que hace Tab.
- **Color de onda**: Brasa, Hielo, Espectro o Gris. En todos, el color dice si mandan los graves, los medios o los agudos.

La línea que separa los platos de la biblioteca se arrastra para repartir el alto. Doble clic la devuelve a su sitio.

Para guardar una disposición, escribe un nombre al final del menú y pulsa "Guardar esta disposición". Caben ocho, y se vuelve a cada una con un clic.

## Stems

1. Carga una canción y pulsa STEMS en su plato (tecla Ins). Mientras se separa puedes seguir mezclando, también esa canción. En el botón se ve por dónde va, y si lo pulsas otra vez, lo deja.
2. Al terminar, la onda se divide en cuatro: batería, bajo, otros y voz. STEMS las muestra u oculta. Con las ondas ocultas, una luz en el botón avisa de que hay stems, y es roja si alguno está cambiado.
3. Pulsa el nombre de una parte para callarla, o el botón derecho para dejarla sola. Los tres mandos de cada una son el volumen, el filtro y cuánto pasa a los efectos del plato, y su luz los enciende o los apaga.
4. El botón derecho sobre STEMS deja las cuatro partes como al principio o borra los stems guardados de esa canción.

Cada canción se separa una sola vez. El resultado se guarda en `%LOCALAPPDATA%\kompas\stems` y aparece solo la próxima vez que la cargas. Ocupa unos 10 MB por minuto de música. Para tener varias preparadas, haz clic con el botón derecho sobre ellas en la lista y elige "Separar sus stems". Las canciones de más de 20 minutos no se separan.

Un archivo `.stem.mp4` no hay que separarlo: al cargarlo aparecen sus cuatro partes, con los nombres que traiga.

## Platos de remezcla

Un plato de remezcla no lleva una pista, sino celdas con bucles y sonidos cortos. Tiene cuatro columnas, y en cada una suena una celda a la vez.

1. Pulsa la letra de un plato (A, B, C o D) y elige "Plato de remezcla". Así también vuelve a ser de pista.
2. Pon una canción en otro plato y pulsa una celda libre. Kompas copia en ella el bucle que tenga ese plato o, si no tiene, los golpes que duraría. Si allí hay stems con alguna parte callada, captura solo lo que se oye. El botón DE elige de qué plato se captura.
3. También puedes arrastrar a una celda una canción de la lista o el título de otro plato, o elegir un archivo con el botón derecho. Lo que dura menos de 40 segundos se repite, salvo los golpes sueltos. Las canciones enteras suenan una vez. Se cambia en la fila de abajo.
4. Pulsa una celda para lanzarla. Entra en el siguiente golpe, o cada cuantos golpes diga QUANT; si pulsas el número de QUANT, entra al momento. Volver a pulsarla la empieza de nuevo.
5. Pulsa la onda de una columna para silenciarla y otra vez para que vuelva. STOP para las cuatro.

Para que lo que lanzas se repita solo, graba una secuencia:

1. A la derecha de los números de página, elige cuántos golpes dura: el número cambia de 4 a 64 con cada clic.
2. Pulsa el círculo rojo (o la I) y lanza el primer sonido. La secuencia empieza con él, y se graban también los que lances después y lo que silencies.
3. Cuando pasan esos golpes, se repite sola. Lo que lances a mano sigue sonando, y manda sobre ella.
4. El círculo rojo graba encima durante una vuelta. El botón de al lado (o la O) la para y la vuelve a poner desde el principio, y la cruz la borra. STOP también la para.

La secuencia se guarda con el conjunto. Si cambias el sonido de una celda, lanza el nuevo.

Los mandos de cada columna son el volumen y el filtro. Los botones conservan el tono, pasan la columna por los efectos del plato, la llevan a los auriculares y, con P, hacen que los sonidos no empiecen por el principio, sino por donde irían.

La fila de abajo es para la celda elegida: repetirse o sonar una vez, sonar solo mientras se mantiene pulsada (GATE), hacia atrás (REV), seguir el tempo de la mezcla (SYNC), tono, ganancia, BPM y principio. Con el botón derecho se cambia su nombre, se copia, se pega o se borra.

El conjunto se guarda solo en la carpeta `Kompas\Remezclas`, dentro de tu carpeta de música, con sus sonidos en FLAC. Aparece en "Remezclas", a la izquierda de las canciones: arrástralo a un plato para abrirlo.

## Efectos

1. Enciende el 1 o el 2 de un canal, junto a FX, para pasarlo por esa unidad (las dos teclas a la derecha de la P).
2. En la unidad, elige los efectos en los tres menús. Están ordenados por familias: ecos, ritmo, modulación, filtros, color y sonidos añadidos.
3. Cada mando dice cuánto hace su efecto, y el botón de debajo lo enciende. D/W es cuánto se oye el conjunto.
4. El número de la unidad cambia lo que hace: tres efectos, uno solo con tres mandos, o una batería.

Para tener cuatro unidades, elige "4 unidades de efectos" en el menú de la disposición, arriba a la derecha. Las teclas de las unidades 1 y 2, con Mayús, manejan la 3 y la 4.

El modelo de ecualizador y el de filtro se eligen en la ventana de sonido, que se abre con el botón de los kHz:

| Ecualizador | Cómo es |
| --- | --- |
| Corte total | Tres bandas que desaparecen del todo, con cortes en 220 y 2600 Hz |
| Suave | Las bandas se mezclan entre sí, y a cero queda un poco de cada una |
| Extremos | HI y LO solo tocan lo más agudo y lo más grave: cortes en 110 y 6500 Hz |
| Cuatro bandas | Dos mandos para los medios: cortes en 120, 650 y 3500 Hz |

| Filtro | Cómo es |
| --- | --- |
| Limpio | Corte rápido, con algo de resonancia |
| Escalera | Más resonancia y un poco de saturación, como en los sintetizadores antiguos |
| Suave | Corte lento y sin resonancia |

## Batería

1. Pulsa el número de una unidad, arriba a la izquierda o a la derecha, y elige "Batería".
2. Pulsa el botón de reproducir. Suena si algún canal tiene encendido el 1 o el 2 de esa unidad, junto a FX. Si no hay ninguno, se enciende el del plato activo.
3. PREV y NEXT cambian de sonido: bombo, caja, palmas, platillo cerrado y abierto, percusión, shaker y ride. El mando de al lado elige uno de sus ocho patrones, de menos a más golpes.
4. Pulsa los pasos para cambiar el patrón, o arrastra para pintar varios. Doble clic en el mando del patrón los deja como estaban.

Sigue el tempo del maestro. Si no suena nada, va al último tempo que haya habido, o a 120 BPM.

## Grabadora de bucles

1. En el borde izquierdo de los efectos hay dos botones: FX y una flecha circular. Pulsa la flecha para cambiar los efectos por la grabadora. Los efectos siguen sonando, y el bucle también cuando vuelves a ellos.
2. Elige qué se graba y cuántos golpes dura. Un canal se graba antes de su volumen, así que puedes preparar un bucle con el canal bajado.
3. Pulsa REC (la tecla `<`). Graba desde el golpe más cercano, aunque pulses un poco tarde, y al terminar se queda repitiendo a tiempo con la mezcla.
4. Pulsa REC otra vez para sumar una capa durante una vuelta. DESHACER quita la última y la vuelve a poner.
5. D/W va de la mezcla sola, a la izquierda, al bucle solo, a la derecha.
6. Arrastra la onda del bucle a una celda de un plato de remezcla para quedártelo.

## Entrada en directo

1. Pulsa la letra de un plato y elige "Entrada en directo". Debajo se eligen el dispositivo y sus canales. Kompas solo escucha el micrófono mientras hay un plato así.
2. La onda enseña lo que llega, aunque esté cerrada. Pulsa PLAY para que suene.

Lo que entra se oye con un pequeño retraso, el del búfer de la tarjeta más unas milésimas. Si el micrófono oye los altavoces, pitará: usa auriculares o baja el volumen de ese canal. Si Windows no deja usar el micrófono, se permite en Configuración, Privacidad y seguridad, Micrófono.

## Modo de la tarjeta

En la ventana de sonido, "Modo de la tarjeta" decide cuánto tarda en oírse lo que haces. Debajo se ve si la tarjeta lo admite. Si no, Kompas suena en modo normal.

| Modo | Qué hace |
| --- | --- |
| Normal | Funciona con cualquier tarjeta |
| Rápido | Bloques de unos 5 ms en lugar de 10. Los demás programas siguen sonando |
| Exclusivo | Kompas se queda con la tarjeta y los demás programas callan. El sonido no pasa por el mezclador de Windows |

Si se oyen cortes, sube el tamaño del búfer o vuelve al modo normal. No hay modo ASIO: usarlo obliga a firmar un acuerdo con Steinberg o a publicar Kompas con licencia GPL.

## MIDI Clock

El botón MIDI, arriba a la izquierda, abre su ventana.

- **Que otros sigan a Kompas:** elige su puerto en "Mandar el tempo de la mezcla a". Junto al tempo de la mezcla aparece un botón que los arranca en el próximo compás y los para. Con Mayús los vuelve a colocar en el compás. Si no suenan a la vez que los platos, ajusta el retraso.
- **Que Kompas siga a otro:** elige su puerto en "Seguir el tempo de". El botón MASTER de encima de la mesa pasa a llamarse EXT, y los platos con SYNC van con lo que llega. Si la señal se corta, siguen al último tempo.

Para sincronizar con otro programa del mismo PC hace falta un puerto MIDI virtual, como los que crea loopMIDI. No hay que elegir el mismo puerto para mandar y para seguir.

## Mesa externa

Si tu tarjeta tiene cuatro salidas o más, en la ventana de sonido aparece "Mesa externa". El plato A sale por 1-2, el B por 3-4, el C por 5-6 y el D por 7-8, sin pasar por los volúmenes ni el crossfader de Kompas. Los auriculares de Kompas necesitan entonces otro dispositivo. La grabación recoge la suma de los platos, no lo que haces en la mesa.

## Teclado

Estas son las teclas de fábrica. Para cambiar una, abre la ventana con F12, haz clic en la tecla y pulsa la nueva. Si ya la usaba otra acción, se intercambian. Los números y los signos van por su sitio en el teclado.

| Tecla | Qué hace |
| --- | --- |
| 1, 2, 3, 4 | Reproducir o pausar A, B, C, D |
| Q, W, E, R | CUE de A, B, C, D |
| F1 a F4 | Elegir el plato activo |
| Espacio | Reproducir o pausar el plato activo |
| A, S | Frenar o acelerar mientras se mantiene |
| Z, X | Bajar o subir el tempo 0,05 % (con Mayús, 0,5 %) |
| C | Volver al tempo original |
| T | Sincronizar el plato activo con el maestro |
| Y | Hacer maestro al plato activo |
| U | Conservar el tono o no |
| L | Retocar la rejilla de tiempos |
| P | CUP: volver al punto CUE y sonar al soltar |
| 5, 6, 7, 8, 9, 0 y las dos teclas siguientes | Puntos 1 a 8: guardar o saltar (con Mayús, borrar) |
| M | Empezar o terminar el bucle |
| Coma, punto | Bucle de la mitad o del doble |
| I, O | Principio y final de un bucle a mano |
| La tecla a la derecha del punto | FLX |
| Retroceso | REV mientras se mantiene |
| N | SNAP: fijar puntos y bucles en el golpe más cercano |
| Ins | Separar los stems del plato activo, y luego mostrarlos u ocultarlos |
| Inicio, RePág, Fin, AvPág | Callar la batería, el bajo, los otros o la voz (con Mayús, dejarla sola) |
| 5, 6, 7, 8, 9, 0 y las dos teclas siguientes, en un plato de remezcla | Lanzar una celda, o capturar en ella si está libre (con Mayús, callar su columna) |
| J, K, en un plato de remezcla | Pasar a las celdas de arriba o de abajo |
| P, en un plato de remezcla | Callar las cuatro columnas |
| Inicio, RePág, Fin, AvPág, en un plato de remezcla | Silenciar una columna (con Mayús, dejarla sola) |
| I, O, en un plato de remezcla | Grabar una secuencia, y ponerla o pararla |
| M, coma y punto, en un plato de remezcla | Entrar a tiempo o al momento, y cada cuántos golpes |
| D, F, G | Quitar graves, medios o agudos |
| V, B | Bajar o subir el volumen del canal |
| H | Escuchar el canal en los auriculares |
| J, K | Saltar golpes atrás o adelante (con Mayús, cambiar cuántos) |
| Izquierda, derecha | Crossfader (con Mayús, hasta el extremo) |
| Arriba, abajo, Intro | Recorrer la lista y cargar en el plato activo |
| Ñ | Escuchar la canción elegida en los auriculares, o parar |
| La tecla a la derecha de la Ñ | Adelantar la escucha 15 segundos (con Mayús, atrás) |
| Ctrl+R | Grabar la mezcla o terminar la grabación |
| Tab | Biblioteca grande, con los platos pequeños |
| Ctrl+F | Buscar en la lista (Esc para salir) |
| F5, F6, F7 | Encender o apagar los efectos de la unidad 1. Si es una batería: reproducir, sonido siguiente y DUCK |
| F8, F9, F10 | Lo mismo en la unidad 2 |
| F5 a F10, con Mayús | Lo mismo en las unidades 3 y 4, si están a la vista |
| Las dos teclas a la derecha de la P | Pasar el plato activo por la unidad de efectos 1 o 2 (con Mayús, 3 o 4) |
| La tecla a la derecha de Mayús (`<`) | Grabadora de bucles: grabar o sumar una capa |
| La tecla a la izquierda del 1 (`º`) | Oír o callar su bucle (con Mayús, borrarlo) |
| Ç | Quitar su última capa o volver a ponerla |
| F11 | Pantalla completa |
| F12 | Ver y cambiar los atajos |

Las grabaciones van a la carpeta `Kompas`, dentro de tu carpeta de música. Se puede cambiar en la ventana de sonido, que se abre con el botón de los kHz. El volumen general no afecta a lo que se graba.

CUE funciona como en un plato: con la pista parada fija el punto, en el punto suena mientras lo mantienes, y con la pista sonando vuelve al punto y para.

## Por qué Rust

Se compila a código nativo y no tiene recolector de basura, así que nada detiene el audio en mitad de una mezcla. Las bibliotecas que necesita son libres. Mezclar cuatro platos a la vez gasta alrededor del 1 % de un núcleo en la máquina de pruebas, el 6 % si los cuatro cambian de tempo conservando el tono, y el 7 % si además cada uno lleva seis efectos.

## Cómo está hecho

| Archivo | Qué contiene |
| --- | --- |
| `src/engine.rs` | Motor de mezcla. Recibe órdenes (`Command`) y publica su estado (`Shared`) |
| `src/eq.rs`, `src/filter.rs` | Modelos de ecualizador y de filtro |
| `src/dsp.rs` | Lectura a velocidad variable, limitador y maximizador |
| `src/fx.rs`, `src/fx/` | Efectos, sus unidades y los de canal |
| `src/stems.rs`, `src/parts.rs` | Las cuatro partes de una canción y sus mandos |
| `src/stems/` | Separación: la red neuronal, el taller que trabaja en segundo plano y el guardado en FLAC. Lectura de `.stem.mp4` |
| `modelo/` | Lo que ha aprendido la red, de dónde sale y su licencia |
| `src/remix.rs`, `src/sequence.rs`, `src/sets.rs` | Platos de remezcla: las columnas, las secuencias y los conjuntos con sus sonidos |
| `src/recorder.rs` | Grabación de la mezcla |
| `src/looper.rs` | Grabadora de bucles |
| `src/reader.rs` | Lectura de una pista: velocidad, sentido, bucles y tono |
| `src/stretch.rs`, `vendor/signalsmith/` | Cambio de tempo sin cambio de tono |
| `src/analysis.rs`, `src/grid.rs` | Detección del BPM y rejilla de tiempos |
| `src/drums.rs`, `src/kits.rs` | Batería: patrones, reproducción y sonidos |
| `src/loudness.rs` | Volumen percibido de cada pista, para igualarlas |
| `src/notes.rs` | Rejilla retocada y puntos guardados de cada pista |
| `src/controls.rs` | Recorrido de los mandos, de 0 a 1 |
| `src/audio.rs`, `src/phones.rs` | Dispositivos de sonido (WASAPI en Windows), y paso de sonido entre dos con relojes distintos: auriculares y entrada |
| `src/direct.rs` | Modos rápido y exclusivo de la tarjeta en Windows |
| `src/clock.rs`, `src/midi.rs` | MIDI Clock: los pulsos que se mandan, el tempo que se sigue y los puertos |
| `src/preview.rs` | Escucha previa |
| `src/track.rs`, `src/waveform.rs` | Descodificación y forma de onda |
| `src/cd.rs` | Lectura de los CD de audio en Windows |
| `src/tonality.rs` | Detección del tono |
| `src/library.rs`, `src/catalog.rs`, `src/lists.rs`, `src/smart.rs` | Biblioteca, lo que se recuerda de cada canción, listas e historial, y condiciones de las listas inteligentes |
| `src/settings.rs` | Preferencias |
| `src/language.rs`, `src/language/` | Idiomas de la interfaz |
| `src/ui/` | Interfaz. `keys.rs` contiene los atajos de fábrica y sus cambios |
| `instalador/`, `herramientas/icono.py` | Instalador de Windows y dibujo del icono |
| `tienda/` | Paquete para la Microsoft Store y su prueba |
| `PRIVACY.md` | Política de privacidad, en inglés y en español |

Reglas que conviene mantener:

- El hilo de audio no reserva memoria, no espera a otros hilos y no lee el disco. Una prueba comprueba lo primero.
- El motor no depende de la interfaz. Todo lo que lo controla envía un `Command`.
- Con todo parado, la pantalla solo se redibuja una vez cada dos segundos, o cuando tocas algo.

### Dónde encaja lo siguiente

- **Más efectos:** una variante nueva de `fx::Kind`, con sus mandos en `face` y `spread`.
- **Más platos:** la constante `DECKS` dimensiona el motor; la interfaz necesita sitio para dibujarlos.
- **Otro idioma:** una tabla como la de `src/language/english.rs`, una variante de `Language` y los textos del instalador. En el código, los textos van en español dentro de `tr` o `trf!`, y una prueba avisa de los que falten por traducir.
- **Controladoras MIDI:** traducir cada mensaje a un `Command` con las curvas de `controls.rs`.

## Pruebas

`cargo test --release` carga pistas, las mezcla y mide el resultado: detección del BPM y de la tonalidad, sincronía, tono, biblioteca, listas corrientes e inteligentes, bucles, saltos, puntos guardados, inversa, filtro, efectos, stems, platos de remezcla y sus secuencias, CD de audio, batería, reparto del crossfader, cuatro platos a la vez, tempo, ecualizador, CUE, auriculares, dos dispositivos con relojes distintos, escucha previa, grabadora de bucles, entrada en directo, mesa externa, MIDI Clock, atajos cambiados, limitador, grabación, ausencia de chasquidos y lectura de cada formato.

`cargo test --release -- --ignored --nocapture` mide cuánto procesador gasta el motor.

## Limitaciones conocidas

- La detección del BPM se ha probado sobre todo con ritmos sintéticos. Con música real puede fallar en la mitad o el doble del BPM, o en el principio del compás: se corrige al pulsar el BPM del plato.
- El tono detectado también se ha probado solo con música sintética. Cuando falla, suele dar un tono vecino. No se puede corregir a mano todavía.
- Las sesiones de más de 20 minutos y las grabaciones no se analizan solas. Se analizan al cargarlas en un plato.
- Los efectos nuevos se han comprobado midiendo su sonido, no escuchándolos. Puede que alguno pida retoques al oírlo con música.
- Los auriculares en otro dispositivo se han probado con dispositivos simulados. Van unas centésimas de segundo por detrás de los altavoces, y más si son Bluetooth.
- La entrada en directo y la mesa externa se han probado con dispositivos simulados, no con un micrófono ni con una tarjeta de varias salidas.
- MIDI Clock se ha probado con señales simuladas, no con un puerto MIDI ni con otro aparato.
- Los CD de audio se han probado con un lector simulado, no con uno de verdad. Cada pista se copia a la memoria al cargarla, así que tarda lo que tarde el lector: de diez segundos a medio minuto. No se analizan solas, y los títulos son "Pista 1", "Pista 2"…
- Los modos rápido y exclusivo de la tarjeta no se han probado en un Windows de verdad. Sí se ha comprobado que, si la tarjeta no los admite, Kompas suena en modo normal.
- Los archivos `.stem.mp4` se han probado con archivos propios, no con los de una tienda. Suena la suma de sus partes, sin el compresor que algunos piden.
- Todos los platos de entrada comparten el mismo dispositivo y los mismos canales.
- La sincronía junta los golpes, pero no los compases ni las frases.
- Los WAV muestran el nombre del archivo, no sus etiquetas de título y artista.
- Cada pista ocupa unos 10 MB de memoria por minuto mientras está cargada.
- Con stems, unos 40 MB por minuto. El plato los lee por separado solo si has tocado alguna parte.
- En un plato de remezcla, las columnas que se adaptan a otro tempo gastan como un plato cada una. Con las dieciséis a la vez, el 27 % de un núcleo en la máquina de pruebas.
- Los sonidos de más de 10 minutos no caben en una celda.
- Al separar una canción, Kompas usa la mitad de los núcleos del procesador, con prioridad baja.
- No abre archivos con protección anticopia ni música de servicios de streaming.

## Autoría

Kompas es un proyecto de Aleix ([MaleSyrupOG](https://github.com/MaleSyrupOG)), que decide qué hace y cómo. El código está escrito con Claude.

## Licencias

Las bibliotecas que incluye el programa y sus licencias están en `LICENCIAS-TERCEROS.txt`. Se regenera con `python herramientas/licencias.py`, que avisa si entra alguna con una licencia no aceptada. Kompas no contiene código, gráficos ni marcas de otros programas de DJ.

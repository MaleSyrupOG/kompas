# Qué tiene Kompas y qué le falta

La referencia es la lista de funciones de Traktor Pro 4 que recopiló Aleix el 27 de diciembre de 2026. No está contrastada con la documentación oficial. Donde Traktor usa tecnología de pago o con dueño, Kompas usa un equivalente propio o libre, así que el resultado puede sonar distinto.

Estados: **hecho**, **en parte**, **pendiente** y **fuera por ahora**.

## Platos y reproducción

| Función | Estado | Notas |
| --- | --- | --- |
| Cuatro platos de pista | Hecho | |
| Conservar el tono en los cuatro platos | Hecho | Signalsmith Stretch (licencia MIT) en lugar de Elastique |
| Sincronía de tempo y de golpe | Hecho | |
| Maestro automático y empujones | Hecho | AUTO pasa el maestro a otro plato que suene. MASTER usa un reloj propio |
| Rejillas flexibles para tempo variable | Hecho | Se detectan solas; a mano se mueven enteras, no tramo a tramo |
| Bucles ajustados al golpe | Hecho | De 1/32 a 32 golpes, o a mano con IN y OUT |
| Saltos por golpes | Hecho | De 1 a 64 golpes. Con un bucle activo, lo mueven |
| 8 puntos y bucles guardados por pista | Hecho | Se recuerdan al volver a cargar la pista |
| Flux y reproducción inversa | Hecho | |
| Cambiar la tonalidad | Hecho | Hasta 12 semitonos, con KEY |
| Detectar la tonalidad | Hecho | Con un método propio. Se escribe del 1 al 12 con m (menor) o d (mayor): el mismo número y los vecinos combinan bien. Probado solo con música sintética |
| Platos de stems | Hecho | Cualquier plato, con el botón STEMS |
| Platos de remezcla | Hecho | Cualquier plato. Cuatro columnas de 16 sonidos, con filtro, tono, efectos y auriculares por columna. Se capturan bucles de otros platos, con sus stems. Los lanzamientos se graban como una secuencia de 4 a 64 golpes, una por conjunto. No abre los conjuntos de Traktor |
| Platos de entrada en directo | Hecho | Cualquier plato. Todos comparten el mismo dispositivo. Probado con dispositivos simulados |

## Stems

| Función | Estado | Notas |
| --- | --- | --- |
| Separar voz, batería, bajo e instrumentos | Hecho | Con SCNet, un modelo libre, en lugar de iZotope RX. Está en [modelo/LEEME.md](../modelo/LEEME.md) |
| Separar sin preparar la canción antes | En parte | Se separa entera en segundo plano, y mientras tanto suena sin separar. Solo la primera vez |
| Volumen, filtro y efectos por stem | Hecho | También silencio y solo. La suma de las cuatro partes es exactamente la canción original |
| Cuatro ondas en pantalla | Hecho | |
| Abrir archivos .stem.mp4 | Hecho | Con los nombres de sus partes. Probado con archivos propios. No aplica el compresor ni el limitador que pueden llevar descritos |

## Efectos

| Función | Estado | Notas |
| --- | --- | --- |
| Cuatro unidades de efectos asignables a cada plato | Hecho | Dos o cuatro, con tres efectos a la vez o uno con tres mandos |
| Más de 40 efectos | Hecho | 45 efectos propios. Ecos: Delay, Ping Pong, Tape Echo, Duck Echo, Climb Echo, Reverb, Shimmer, Freeze y Grains. Ritmo: Gater, Tremolo, Auto Pan, Roll, Slicer, Bounce, Stretch, Reverse, Brake y Backspin. Modulación: Flanger, Phaser, Barber Pole, Chorus, Rotary, Vibrato, Shifter, Pitch y Ring Mod. Filtros: Filter, Auto Filter, Auto Wah, Formant, Resonator y Telephone. Color: Lo-Fi, Drive, Folder, Punch, Glue, Width y Exciter. Añadidos: Noise, Riser, Laser y Sub Octave |
| Efectos de canal con un solo mando | Hecho | El filtro, solo o acompañado de Reverb, Delay, Tape Echo, Noise, Gater, Flanger, Phaser, Shifter o Lo-Fi |
| Secuenciador de batería de 16 pasos con Duck | Hecho | Una batería por unidad, así que pueden sonar cuatro sonidos a la vez. 17 kits propios de ocho sonidos, calculados con fórmulas, y ocho patrones propios por sonido |

## Grabadora de bucles

| Función | Estado | Notas |
| --- | --- | --- |
| Grabar bucles de 4, 8, 16 o 32 golpes a tiempo | Hecho | De la mezcla, de los auriculares o de un canal, que puede ser una entrada en directo |
| Sumar capas, deshacer y rehacer | Hecho | Se deshace la última capa |
| Llevar el bucle a un plato de remezcla | Hecho | Arrastrando su onda a una celda |

## Mezcla

| Función | Estado | Notas |
| --- | --- | --- |
| Ecualizador de tres bandas que las elimina | Hecho | |
| Cuatro modelos de ecualizador y tres de filtro | Hecho | Modelos propios. No imitan ninguna mesa concreta |
| Igualar el volumen de las pistas | Hecho | Con la norma ITU-R BS.1770 |
| Maximizar el volumen sin distorsión | Hecho | BOOST sube la mezcla 3, 6 o 9 dB. Un limitador propio, que mira 2 ms por delante, evita que sature |
| Grabar la sesión | Hecho | En WAV de 24 bits |
| Auriculares en otro dispositivo del PC | Hecho | Sin tarjeta externa. Kompas corrige la diferencia entre los relojes de los dos dispositivos |
| Modo de mesa externa | Hecho | Cada plato por su par de salidas. Aparece con una tarjeta de cuatro salidas o más. Probado solo con salidas simuladas |

## Biblioteca y pantalla

| Función | Estado | Notas |
| --- | --- | --- |
| Colección con buscador, carátulas, BPM, tono y valoración | Hecho | Se analiza sola mientras no suena nada, y se recuerda |
| Ondas en paralelo | Hecho | Botón "Ondas juntas" |
| Listas propias e historial | Hecho | Las listas se guardan como .m3u8, que también leen otros programas. El historial apunta lo que suena más de 30 segundos |
| Colores y candado | Hecho | Siete colores. El candado protege el BPM, el tono y la rejilla |
| Favoritos | Hecho | Hasta doce accesos directos a listas, carpetas, grabaciones e historial |
| Listas inteligentes | Hecho | Once campos: BPM, tono (también "combina con"), género, valoración, título, artista, carpeta, duración, veces que ha sonado, última vez y fecha del archivo |
| Plato de escucha previa | Hecho | Suena mientras se lee, sin esperar. No cuenta como reproducida |
| Cuatro colores de onda | Hecho | Brasa, Hielo, Espectro y Gris, con colores propios |
| Idiomas | Hecho | Español e inglés. El de Windows, o el que se elija |
| Interfaz personalizable | Hecho | Dos o cuatro platos, ondas juntas o separadas, efectos, mesa oculta, biblioteca grande con platos pequeños, alto a repartir y hasta ocho disposiciones guardadas. La disposición está en [DISPOSICION.md](DISPOSICION.md) |
| Beatport | Fuera por ahora | Necesita un acuerdo con ellos. Aleix no lo necesita de momento |

## Sincronización

| Función | Estado | Notas |
| --- | --- | --- |
| Detección automática de la rejilla | Hecho | |
| Edición manual de la rejilla | Hecho | |
| MIDI Clock | Hecho | Manda el tempo o sigue el de otro. Probado con señales simuladas, sin un aparato de verdad |
| Ableton Link | Pendiente | Su licencia es GPL o de pago: hay que decidir antes |

## Hardware

| Función | Estado | Notas |
| --- | --- | --- |
| Atajos de teclado | Hecho | |
| Cambiar los atajos | Hecho | Una tecla por acción, desde la ventana de Teclado |
| Controladoras MIDI | Pendiente | Hace falta el aparato para probarlas |
| CDJ y vinilo con código de tiempo | Fuera por ahora | Aleix no tiene ese equipo |

## Formatos y sonido

| Función | Estado | Notas |
| --- | --- | --- |
| MP3, WAV, AIFF, FLAC, OGG Vorbis y AAC sin protección | Hecho | |
| CD de audio | Hecho | En Windows. Probado con un lector simulado. Cada pista se copia a la memoria al cargarla, y no lee los títulos que llevan algunos discos |
| WASAPI | Hecho | Modos normal, rápido y exclusivo. Los dos últimos están sin probar en un Windows de verdad |
| ASIO | Fuera por ahora | Obliga a firmar un acuerdo con Steinberg o a publicar Kompas con licencia GPL: hay que decidir antes. El modo exclusivo cubre lo mismo en la mayoría de tarjetas |

## Orden de las entregas

1. **BPM, rejilla, sincronía y tono.** Hecha.
2. **Bucles, saltos, puntos guardados, flux, inversa, KEY y la disposición de la captura.** Hecha.
3. **Efectos, filtros, maximizador y grabación.** Hecho.
4. **Biblioteca con listas, tonalidad, escucha previa y atajos a medida.** Hecha.
5. **Stems, secuenciador y platos de remezcla.** Hechos.
6. **Lo demás.** Hechos los modelos de ecualizador y de filtro, los efectos, las cuatro unidades, la grabadora de bucles, la entrada en directo, la mesa externa, las listas inteligentes, los colores de onda, las disposiciones, MIDI Clock, los modos de la tarjeta de sonido, el CD de audio, las secuencias de remezcla más de 40 efectos, los 17 kits de batería y las columnas de color y candado. Es el orden que aceptó Aleix el 27 de diciembre de 2026.

Con la 1.0 está hecho todo lo de la lista que no necesita aparatos ni licencias. Queda para cuando Aleix lo pida: controladoras MIDI, Ableton Link, ASIO, Beatport, CDJ y vinilo con código de tiempo.

# Kompas

Mezclador de DJ de escritorio para Windows 11, nativo y ligero, con hasta cuatro platos. Se maneja con ratón y teclado.

![Kompas con cuatro platos](capturas/cuatro-platos.png)

## Qué hace ya

- Dos o cuatro platos con archivos MP3, WAV, FLAC, M4A (AAC y ALAC), OGG Vorbis y AIFF.
- Reproducir, pausar, punto CUE, empujones para cuadrar y tempo con margen de ±8, ±16 o ±50 %.
- Formas de onda coloreadas por frecuencia: dentro de cada plato, o juntas una sobre otra para comparar los golpes.
- Por canal: ganancia, ecualizador de tres bandas que puede eliminarlas del todo, volumen, medidor y lado del crossfader.
- Crossfader, volumen general y limitador para que la suma de platos no sature.
- Escucha previa por auriculares en las salidas 3 y 4 de la tarjeta, o con un cable en Y si solo tiene una salida.
- Lista de canciones de una carpeta, con buscador. También se pueden arrastrar canciones a un plato.

## Abrirla en Windows 11

Si tienes `kompas.exe`, haz doble clic. No necesita instalación. Windows puede avisar de que no conoce al autor, porque el programa no está firmado: pulsa "Más información" y luego "Ejecutar de todas formas".

Para compilarla tú desde el código:

1. Instala Rust desde <https://rustup.rs>. Si te pide las herramientas de C++ de Visual Studio, acepta.
2. Abre una terminal en la carpeta del proyecto.
3. Escribe `cargo run --release`. La primera vez tarda unos minutos.

El programa queda en `target\release\kompas.exe`.

## Primeros pasos

1. Pulsa "Abrir carpeta" y elige tu carpeta de música.
2. Elige una canción con las flechas y pulsa Intro para cargarla en el plato activo. El plato activo tiene el borde de color y se cambia con F1 a F4.
3. Pulsa 1 para que suene el plato A y 2 para el B.
4. Pasa de uno a otro con las flechas izquierda y derecha.

## Teclado

| Tecla | Qué hace |
| --- | --- |
| 1, 2, 3, 4 | Reproducir o pausar A, B, C, D |
| Q, W, E, R | CUE de A, B, C, D |
| F1 a F4 | Elegir el plato activo |
| Espacio | Reproducir o pausar el plato activo |
| A, S | Frenar o acelerar mientras se mantiene |
| Z, X | Bajar o subir el tempo 0,05 % (con Mayús, 0,5 %) |
| C | Volver al tempo original |
| D, F, G | Quitar graves, medios o agudos |
| V, B | Bajar o subir el volumen del canal |
| H | Escuchar el canal en los auriculares |
| J, K | Saltar 5 segundos atrás o adelante |
| Izquierda, derecha | Crossfader (con Mayús, hasta el extremo) |
| Arriba, abajo, Intro | Recorrer la lista y cargar en el plato activo |
| Ctrl+F | Buscar en la lista (Esc para salir) |
| F12 | Ver los atajos en pantalla |

CUE funciona como en un plato: con la pista parada fija el punto, en el punto suena mientras lo mantienes, y con la pista sonando vuelve al punto y para.

## Por qué Rust

Se compila a código nativo y no tiene recolector de basura, así que nada detiene el audio en mitad de una mezcla. Las bibliotecas que necesita son libres. Mezclar cuatro platos a la vez gasta alrededor del 1 % de un núcleo en la máquina de pruebas.

## Cómo está hecho

| Archivo | Qué contiene |
| --- | --- |
| `src/engine.rs` | Motor de mezcla. Recibe órdenes (`Command`) y publica su estado (`Shared`) |
| `src/dsp.rs` | Ecualizador, lectura a velocidad variable, limitador |
| `src/controls.rs` | Recorrido de los mandos, de 0 a 1 |
| `src/audio.rs` | Tarjeta de sonido (WASAPI en Windows) |
| `src/track.rs`, `src/waveform.rs` | Descodificación y forma de onda |
| `src/library.rs`, `src/settings.rs` | Lista de canciones y preferencias |
| `src/ui/` | Interfaz. `keys.rs` contiene la tabla de atajos |

Reglas que conviene mantener:

- El hilo de audio no reserva memoria, no espera a otros hilos y no lee el disco. Una prueba comprueba lo primero.
- El motor no depende de la interfaz. Todo lo que lo controla envía un `Command`.
- Con todo parado, la pantalla solo se redibuja una vez cada dos segundos, o cuando tocas algo.

### Dónde encaja lo siguiente

- **BPM y sincronización:** analizar la pista al cargarla, en `waveform.rs`, y ajustar `tempo` y posición en el motor.
- **Bucles y puntos guardados:** en `Deck::next`, junto al salto con fundido que ya existe.
- **Efectos:** entre el ecualizador y el volumen, en `Engine::render`.
- **Más platos:** la constante `DECKS` dimensiona el motor; la interfaz necesita sitio para dibujarlos.
- **Stems:** `Track` pasaría a tener varias pistas de muestras que suenan en paralelo.
- **Controladoras MIDI:** traducir cada mensaje a un `Command` con las curvas de `controls.rs`.

## Pruebas

`cargo test --release` carga pistas, las mezcla y mide el resultado: reparto del crossfader, cuatro platos a la vez, tempo, ecualizador, CUE, auriculares, limitador, ausencia de chasquidos y lectura de cada formato.

`cargo test --release -- --ignored --nocapture` mide cuánto procesador gasta el motor.

## Limitaciones conocidas

- Cambiar el tempo cambia también el tono.
- No hay detección de BPM ni sincronización: por ahora se cuadra a oído y a la vista.
- Los WAV muestran el nombre del archivo, no sus etiquetas de título y artista.
- Cada pista ocupa unos 10 MB de memoria por minuto mientras está cargada.
- No abre archivos con protección anticopia ni música de servicios de streaming.

## Licencias

Las bibliotecas que incluye el programa y sus licencias están en `LICENCIAS-TERCEROS.txt`. Se regenera con `python herramientas/licencias.py`, que avisa si entra alguna con una licencia no aceptada. Kompas no contiene código, gráficos ni marcas de otros programas de DJ.

# El modelo que separa los stems

`scnet.bin` son los pesos de SCNet, una red neuronal que separa una canción en batería, bajo, voz y lo demás. Va dentro del ejecutable. La red está programada en `src/stems/net.rs`, sin bibliotecas de inteligencia artificial.

- **Autor:** Weinan Tong y otros, [starrytong/SCNet](https://github.com/starrytong/SCNet), con licencia MIT. El autor [confirma](https://github.com/starrytong/SCNet/issues/35) que los pesos también son MIT y que se pueden redistribuir convertidos.
- **De dónde sale el archivo:** [audiojs/scnet](https://huggingface.co/audiojs/scnet), `scnet.int8.onnx`, con SHA-256 `98228931494151762a1c4ab1ec7899a894b1f81fd4a509921a9d2f9bacc50845`. Es el modelo que publica [Music-Source-Separation-Training](https://github.com/ZFTurbo/Music-Source-Separation-Training) (MIT), convertido a ONNX y con casi todos los pesos en ocho bits.
- **Con qué se entrenó:** con MUSDB18-HQ, un conjunto de 150 canciones publicado para uso educativo. El autor da los pesos con licencia MIT, pero no está resuelto si las condiciones de las canciones alcanzan a un modelo entrenado con ellas. Hay que tenerlo en cuenta si algún día se vende o se publica Kompas.

Para volver a crear `scnet.bin`:

```
pip install numpy onnx
python herramientas/modelo.py scnet.int8.onnx
```

Con `--comparar` se comprueba que Kompas da el mismo resultado que el modelo original. Está explicado al principio de `herramientas/modelo.py`.

## Formato

Empieza por `KOMPAS-SCNET-1` y un salto de línea. Detrás van las matrices en el orden en que las usa la red. Cada una lleva un byte con su tipo: 0 para números de 32 bits, 1 para los de 16, y 2 para enteros de ocho bits con una escala por fila, que va delante. El tamaño no se guarda, porque lo fija la red.

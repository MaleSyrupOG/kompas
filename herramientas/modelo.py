"""Pasa el modelo que separa stems del formato ONNX al que lee Kompas (modelo/scnet.bin).

Uso: python herramientas/modelo.py scnet.int8.onnx [--comparar CARPETA]
Necesita numpy y onnx. De dónde sale el modelo y con qué licencia: modelo/LEEME.md.

Con --comparar (necesita también onnxruntime) guarda en CARPETA una entrada al azar y lo que
da el modelo original con ella. Para ver si Kompas da lo mismo:
KOMPAS_COMPARAR=CARPETA cargo test --release --lib igual_que_el_original -- --ignored --nocapture
"""

import argparse
import hashlib
import math
import pathlib

import numpy as np
import onnx
from onnx import numpy_helper

ROOT = pathlib.Path(__file__).resolve().parent.parent
SHA256 = "98228931494151762a1c4ab1ec7899a894b1f81fd4a509921a9d2f9bacc50845"
HEADER = b"KOMPAS-SCNET-1\n"
DIMS = [4, 32, 64, 128]
KERNEL = [3, 4, 16]
DEPTH = [3, 2, 1]
LAYERS = 6
FRAMES = 476


def expected():
    """Lo que tiene la red, en el orden en que lo usa: qué es y la forma de sus pesos."""
    for i in range(3):
        channels, hidden = DIMS[i + 1], DIMS[i + 1] // 4
        for kernel in KERNEL:
            yield "Conv", (channels, DIMS[i], kernel, 1)
        for depth in DEPTH:
            for _ in range(depth):
                yield "norm", (channels,)
                yield "Conv", (2 * hidden, channels, 3)
                yield "Conv", (hidden, 1, 3)
                yield "norm", (hidden,)
                yield "Conv", (channels, hidden, 1)
        yield "Conv", (channels, channels, 3, 3)
    for i in range(LAYERS):
        channels = DIMS[3] * (1 + i % 2)
        for _ in range(2):
            yield "norm", (channels,)
            yield "LSTM", (2, 4 * channels, channels)
            yield "MatMul", (2 * channels, channels)
    for i in reversed(range(3)):
        channels = DIMS[i + 1]
        yield "Conv", (2 * channels, 2 * channels, 3, 3)
        for kernel in KERNEL:
            yield "ConvTranspose", (channels, DIMS[i] if i else 16, kernel, 1)


class Weights:
    """Los números del modelo. Los que van en ocho bits llegan como enteros y su escala."""

    def __init__(self, graph):
        self.stored = {i.name: numpy_helper.to_array(i) for i in graph.initializer}
        self.made = {n.output[0]: n for n in graph.node}

    def constant(self, name):
        """(valores, escala o None), o None si depende de la entrada."""
        if name in self.stored:
            return self.stored[name], None
        node = self.made.get(name)
        if node is None or node.op_type not in ("Cast", "Mul", "Constant"):
            return None
        if node.op_type == "Constant":
            return numpy_helper.to_array(node.attribute[0].t), None
        if node.op_type == "Cast":
            return self.constant(node.input[0])
        q, scale = (self.constant(x) for x in node.input)
        if q is None or scale is None or q[0].dtype != np.int8:
            return None
        return q[0], scale[0]


def found(graph, weights):
    """Las piezas de la red en el orden del grafo: qué es, pesos, escala y sesgo."""
    pending = None
    for node in graph.node:
        if node.op_type in ("Conv", "ConvTranspose"):
            w, scale = weights.constant(node.input[1])
            yield node.op_type, w, scale, weights.constant(node.input[2])[0]
        elif node.op_type == "LSTM":
            w, r, b = (weights.constant(x) for x in node.input[1:4])
            yield "LSTM", (w, r), None, b[0]
        elif node.op_type in ("MatMul", "Mul", "Add"):
            both = [weights.constant(x) for x in node.input]
            known = [c for c in both if c is not None]
            if len(known) != 1:
                continue
            values, scale = known[0]
            if node.op_type == "Add":
                if pending and values.size == pending[3]:
                    yield *pending[:3], values.reshape(-1)
                    pending = None
            elif node.op_type == "Mul" and values.size > 1 and values.size == max(values.shape):
                pending = "norm", values.reshape(-1), None, values.size
            elif node.op_type == "MatMul" and values.shape[0] == 2 * values.shape[1]:
                pending = "MatMul", values, scale, values.shape[1]


def tensor(rows, scale=None):
    """Una matriz como la lee Kompas: el tipo, las escalas si las hay y los números."""
    if rows.dtype == np.int8:
        assert scale.size == rows.shape[0]
        return b"\2" + scale.astype("<f4").tobytes() + rows.tobytes()
    if rows.dtype == np.float16:
        return b"\1" + rows.astype("<f2").tobytes()
    return b"\0" + rows.astype("<f4").tobytes()


def by_output(w, axis, scale):
    """Una fila por salida, que es como van las escalas."""
    w = np.moveaxis(w, axis, 0)
    return tensor(w.reshape(w.shape[0], -1), None if scale is None else scale.reshape(-1))


def memory(w, r, b):
    """ONNX ordena las puertas i, o, f, c y Kompas i, f, c, o."""
    size = w[0].shape[1] // 4
    order = np.concatenate([np.arange(size) + size * gate for gate in (0, 2, 3, 1)])
    for way in range(2):
        for values, scale in (w, r):
            yield tensor(values[way][order], None if scale is None else scale[way][order].reshape(-1))
        both = b[way].reshape(2, -1).sum(axis=0)
        yield tensor(both[order][None])


def convert(model):
    weights = Weights(model.graph)
    out = [HEADER]
    pieces = list(found(model.graph, weights))
    wanted = list(expected())
    assert len(pieces) == len(wanted), f"{len(pieces)} piezas en vez de {len(wanted)}"
    for i, ((kind, w, scale, bias), (kind2, shape)) in enumerate(zip(pieces, wanted)):
        got = w[0][0].shape if kind == "LSTM" else w.shape
        assert (kind, got) == (kind2, shape), f"pieza {i}: {kind} {got} en vez de {kind2} {shape}"
        if kind == "LSTM":
            out.extend(memory(*w, bias))
            continue
        if kind == "norm":
            out.append(tensor(w[None]))
        else:
            out.append(by_output(w, {"Conv": 0, "ConvTranspose": 1, "MatMul": 1}[kind], scale))
        out.append(tensor(bias[None]))
    return b"".join(out)


def compare(path, folder):
    import onnxruntime

    rng = np.random.default_rng(1)
    bins = 2049
    spectrum = rng.standard_normal((1, 4, bins, FRAMES)) * 10 ** (-np.arange(bins) / bins * 3)[:, None]
    # Con golpes y silencios, para que no sea un ruido uniforme.
    spectrum = (spectrum * (1 + np.cos(np.arange(FRAMES) * math.pi / 21)) * 3).astype(np.float32)
    session = onnxruntime.InferenceSession(str(path), providers=["CPUExecutionProvider"])
    result = session.run(None, {"mix_spec": spectrum})[0]
    folder.mkdir(parents=True, exist_ok=True)
    for name, x in (("entrada.f32", spectrum), ("salida.f32", result)):
        x[0].transpose(1, 0, 2).astype("<f4").tofile(folder / name)


def main() -> None:
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("onnx", type=pathlib.Path)
    options.add_argument("--comparar", type=pathlib.Path)
    options.add_argument("--salida", type=pathlib.Path, default=ROOT / "modelo/scnet.bin")
    options.add_argument("--otro", action="store_true", help="acepta un archivo que no sea el de modelo/LEEME.md")
    args = options.parse_args()
    data = args.onnx.read_bytes()
    if not args.otro and hashlib.sha256(data).hexdigest() != SHA256:
        raise SystemExit("No es el archivo que dice modelo/LEEME.md")
    result = convert(onnx.load_from_string(data))
    args.salida.write_bytes(result)
    print(f"{args.salida}: {len(result)} bytes, SHA-256 {hashlib.sha256(result).hexdigest()}")
    if args.comparar:
        compare(args.onnx, args.comparar)


if __name__ == "__main__":
    main()

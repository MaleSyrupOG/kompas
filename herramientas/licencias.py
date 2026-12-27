"""Genera LICENCIAS-TERCEROS.txt con las bibliotecas que van dentro del ejecutable de Windows.

Uso: python herramientas/licencias.py
Falla si aparece una licencia que no esté en la lista de aceptadas.
"""

import json
import pathlib
import re
import subprocess

ROOT = pathlib.Path(__file__).resolve().parent.parent
TARGET = "x86_64-pc-windows-gnu"
ACCEPTED = {
    "MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause",
    "BSD-3-Clause", "ISC", "Zlib", "0BSD", "Unlicense", "CC0-1.0", "BSL-1.0", "Unicode-3.0",
    "MPL-2.0", "OFL-1.1", "Ubuntu-font-1.0",
}


def acceptable(expression: str) -> bool:
    """Evalúa la expresión SPDX: OR basta con una, AND las necesita todas."""
    text = expression.replace("/", " OR ").replace("(", " ( ").replace(")", " ) ")
    text = re.sub(r"(\S+) WITH (\S+)", r"\1_WITH_\2", text)
    words = {"OR": "or", "AND": "and", "(": "(", ")": ")"}
    parts = [words.get(w) or str(w.replace("_WITH_", " WITH ") in ACCEPTED) for w in text.split()]
    return eval(" ".join(parts), {"__builtins__": {}})


def main() -> None:
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
        cwd=ROOT))
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    used, pending = set(), [meta["resolve"]["root"]]
    while pending:
        node = pending.pop()
        if node in used:
            continue
        used.add(node)
        for dep in nodes[node]["deps"]:
            # Lo que solo se usa para compilar o probar no va en el ejecutable.
            if any(kind["kind"] is None for kind in dep["dep_kinds"]):
                pending.append(dep["pkg"])
    used.discard(meta["resolve"]["root"])

    packages = sorted((p for p in meta["packages"] if p["id"] in used),
                      key=lambda p: (p["name"], p["version"]))
    rejected = [p for p in packages if not acceptable(p["license"] or "NINGUNA")]
    if rejected:
        raise SystemExit("Licencias por revisar: " + ", ".join(
            f"{p['name']} ({p['license']})" for p in rejected))

    texts: dict[str, list[str]] = {}
    for p in packages:
        folder = pathlib.Path(p["manifest_path"]).parent
        files = [f for f in folder.iterdir()
                 if re.match(r"(?i)(licen[cs]e|copying|notice|unlicense)", f.name) and f.is_file()]
        files += [f for f in folder.glob("fonts/*.txt")]
        for f in sorted(files):
            text = f.read_text("utf-8", "replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(f"{p['name']} {p['version']}")

    vendored = ROOT / "vendor" / "signalsmith"
    texts.setdefault((vendored / "LICENSE.txt").read_text("utf-8").strip(), []).append(
        "Signalsmith Stretch")
    texts.setdefault((vendored / "signalsmith-linear" / "LICENSE.txt").read_text("utf-8").strip(),
                     []).append("Signalsmith Linear")
    texts.setdefault((ROOT / "modelo" / "LICENSE.txt").read_text("utf-8").strip(), []).append(
        "SCNet, el modelo que separa los stems")

    out = ["Kompas incluye estas bibliotecas de terceros.", "",
           "Las que llevan MPL-2.0 se usan sin modificar; su código fuente está en la",
           "dirección que se indica en cada una.", ""]
    for p in packages:
        where = p["repository"] or f"https://crates.io/crates/{p['name']}"
        out.append(f"{p['name']} {p['version']}  |  {p['license']}  |  {where}")
    for name in ("stretch", "linear"):
        out.append(f"signalsmith-{name}  |  MIT  |  https://github.com/Signalsmith-Audio/"
                   + ("signalsmith-stretch" if name == "stretch" else name))
    out.append("SCNet (modelo)  |  MIT  |  https://github.com/starrytong/SCNet")
    for text, owners in texts.items():
        out += ["", "=" * 80, ", ".join(dict.fromkeys(owners)), "=" * 80, text]
    (ROOT / "LICENCIAS-TERCEROS.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
    print(f"{len(packages)} bibliotecas, todas con licencia aceptada")


if __name__ == "__main__":
    main()

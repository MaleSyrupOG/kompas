"""Dibuja el icono de Kompas y las imágenes del instalador y de la Microsoft Store.

Uso: python herramientas/icono.py   (necesita numpy y Pillow)
Es el mismo dibujo que `icon()` en src/ui/mod.rs, a mayor tamaño.
"""

import pathlib

import numpy as np
from PIL import Image

ROOT = pathlib.Path(__file__).resolve().parent.parent
FOLDER = ROOT / "instalador"
STORE = ROOT / "tienda/Assets"
# Los colores de src/ui/theme.rs.
BACKGROUND, RAISED = (0x09, 0x0A, 0x0C), (0x2A, 0x30, 0x37)
TEXT, ACCENT, RING = (0xEC, 0xE7, 0xDC), (0xE8, 0x5D, 0x3D), (0x3F, 0xC1, 0xB0)


def icon(size: int) -> Image.Image:
    """Una aguja de compás sobre un disco, con el fondo transparente."""
    big = 1024
    y, x = np.mgrid[0:big, 0:big].astype(np.float32) * (128 / big) - 63.94
    r = np.hypot(x, y)
    sin, cos = np.sin(np.radians(35)), np.cos(np.radians(35))
    along, across = x * sin - y * cos, x * cos + y * sin
    needle = np.abs(across) / 13 + np.abs(along) / 46 < 1
    pixels = np.zeros((big, big, 4), np.uint8)
    pixels[..., :3] = RING
    pixels[r < 55, :3] = RAISED
    pixels[needle, :3] = TEXT
    pixels[needle & (along > 0), :3] = ACCENT
    pixels[r < 5, :3] = BACKGROUND
    pixels[..., 3] = (r < 62) * 255
    return Image.fromarray(pixels).resize((size, size), Image.Resampling.LANCZOS)


def picture(width: int, height: int, size: int, center: tuple[int, int], color) -> Image.Image:
    image = Image.new("RGB", (width, height), color)
    mark = icon(size)
    image.paste(mark, (center[0] - size // 2, center[1] - size // 2), mark)
    return image


def store() -> None:
    """Las imágenes del paquete. El final del nombre le dice a Windows cuándo usar cada una."""
    STORE.mkdir(parents=True, exist_ok=True)
    clear = (0, 0, 0, 0)
    for name, side, mark in [("StoreLogo", 50, 50), ("Square44x44Logo", 44, 44), ("Square150x150Logo", 150, 96)]:
        for scale in (100, 200, 400):
            image = Image.new("RGBA", (side * scale // 100,) * 2, clear)
            drawn = icon(mark * scale // 100)
            image.paste(drawn, ((image.width - drawn.width) // 2,) * 2)
            image.save(STORE / f"{name}.scale-{scale}.png")
    for side in (16, 24, 32, 48, 256):
        for plate in ("", "_altform-unplated", "_altform-lightunplated"):
            icon(side).save(STORE / f"Square44x44Logo.targetsize-{side}{plate}.png")


def main() -> None:
    FOLDER.mkdir(exist_ok=True)
    sizes = [256, 128, 64, 48, 32, 24, 20, 16]
    first, *rest = [icon(size) for size in sizes]
    first.save(FOLDER / "kompas.ico", sizes=[(s, s) for s in sizes], append_images=rest)
    # Al doble del tamaño que pide el asistente, para pantallas con mucha resolución.
    picture(328, 628, 220, (164, 250), BACKGROUND).save(FOLDER / "lateral.bmp")
    picture(300, 114, 92, (242, 57), (255, 255, 255)).save(FOLDER / "cabecera.bmp")
    store()


if __name__ == "__main__":
    main()

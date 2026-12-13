"""Makes TaperBench's app icons from crates/taper-gui/assets/icon/source.png.

Run from the repository root after changing the source picture, then look
at the results and commit them:

    python3 ci/icons/make_icons.py

Needs Pillow (pip install pillow). Writes, into crates/taper-gui/assets/icon/:

- taperbench-<N>.png: the cassette on a transparent square, for Windows and
  Linux (window, taskbar, launcher). 16, 24 and 32 are a simplified version
  (lighter body, brighter reels, a grey outline) so the cassette still reads
  at small sizes and on dark taskbars;
- taperbench.ico: those sizes, for the Windows .exe (see build.rs);
- taperbench-macos.png and TaperBench.icns: the cassette on a light
  rounded-square tile, as macOS icons are drawn (1024 canvas, 824 tile),
  for the app bundle and the Dock.
"""

from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageEnhance, ImageFilter

DIR = Path(__file__).resolve().parents[2] / "crates/taper-gui/assets/icon"
SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
SMALL = 32  # this size and below use the simplified picture


def cassette() -> Image.Image:
    im = Image.open(DIR / "source.png").convert("RGBA")
    # The source has faint specks of alpha in its background: clear them,
    # then crop to the cassette.
    a = im.getchannel("A").point(lambda v: 0 if v < 8 else v)
    im.putalpha(a)
    return im.crop(a.point(lambda v: 255 if v > 8 else 0).getbbox())


def fit(im: Image.Image, n: int, fill: float) -> Image.Image:
    """`im` scaled to `fill` of an n x n transparent square, centred."""
    s = n * fill / max(im.size)
    t = im.resize((max(1, round(im.width * s)), max(1, round(im.height * s))), Image.LANCZOS)
    c = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    c.paste(t, ((n - t.width) // 2, (n - t.height) // 2), t)
    return c


def small(im: Image.Image, n: int) -> Image.Image:
    rgb = im.convert("RGB")
    rgb = ImageEnhance.Brightness(rgb).enhance(1.6)
    rgb = ImageEnhance.Contrast(rgb).enhance(1.5)
    lifted = Image.merge("RGBA", (*rgb.split(), im.getchannel("A")))
    ic = fit(lifted, n, 1.0).filter(ImageFilter.UnsharpMask(radius=1, percent=120, threshold=0))
    a = ic.getchannel("A").point(lambda v: 255 if v > 100 else 0)
    edge = ImageChops.subtract(a, a.filter(ImageFilter.MinFilter(3)))
    ic.paste(Image.new("RGBA", (n, n), (150, 150, 150, 255)), (0, 0), edge)
    return ic


def mac_tile(im: Image.Image) -> Image.Image:
    n, tile, radius = 1024, 824, 185
    off = (n - tile) // 2
    canvas = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    # A soft shadow under the tile.
    mask = Image.new("L", (n, n), 0)
    ImageDraw.Draw(mask).rounded_rectangle((off, off + 12, off + tile, off + tile + 12), radius, fill=90)
    canvas.paste(Image.new("RGBA", (n, n), (0, 0, 0, 255)), (0, 0), mask.filter(ImageFilter.GaussianBlur(14)))
    # The tile: a light warm grey, top to bottom.
    grad = Image.new("RGBA", (tile, tile))
    top, bottom = (246, 244, 240), (214, 210, 202)
    for y in range(tile):
        t = y / (tile - 1)
        c = tuple(round(top[i] + (bottom[i] - top[i]) * t) for i in range(3)) + (255,)
        grad.paste(c, (0, y, tile, y + 1))
    m = Image.new("L", (tile, tile), 0)
    ImageDraw.Draw(m).rounded_rectangle((0, 0, tile - 1, tile - 1), radius, fill=255)
    canvas.paste(grad, (off, off), m)
    c = fit(im, 700, 1.0)
    canvas.paste(c, ((n - 700) // 2, (n - 700) // 2 + 6), c)
    return canvas


def main() -> None:
    im = cassette()
    pngs = {}
    for n in SIZES:
        pngs[n] = small(im, n) if n <= SMALL else fit(im, n, 0.94)
        pngs[n].save(DIR / f"taperbench-{n}.png", optimize=True)
    ico = [16, 24, 32, 48, 64, 128, 256]
    # Pillow writes each size from the image given, so pass the largest and
    # let it scale, then replace the small ones: write them as separate
    # images with append_images.
    pngs[256].save(DIR / "taperbench.ico", sizes=[(n, n) for n in ico], append_images=[pngs[n] for n in ico])
    mac = mac_tile(im)
    mac.save(DIR / "taperbench-macos.png", optimize=True)
    mac.save(DIR / "TaperBench.icns")


if __name__ == "__main__":
    main()

"""Makes TaperBench's social preview image, docs/src/images/social-preview.png.

The picture GitHub shows when someone shares a link to the repository (it is
uploaded by hand under Settings > Social preview; the API can't set it), and
the og:image / twitter:image of the user guide at https://taperbench.com
(see docs/theme/head.hbs).

Run from the repository root after changing the icon, the Editor screenshot
or the wording, then look at the result and commit it:

    python3 ci/social/make_social_preview.py

Needs Pillow (pip install pillow). 1280x640, GitHub's recommended size. The
icon, name, tagline and address stay inside GitHub's template safe area
(40 px from every edge); only the Editor screenshot runs off the right edge.

Uses the app's own icon (crates/taper-gui/assets/icon/source.png), its
Ubuntu Bold font (crates/taper-gui/assets/fonts), the Editor screenshot from
the guide (docs/src/images/taperbench-editor.png) and, for the smaller text,
Inter (SIL Open Font License 1.1) if it is installed, otherwise Ubuntu Bold.
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parents[2]
ICON = ROOT / "crates/taper-gui/assets/icon/source.png"
TITLE_FONT = ROOT / "crates/taper-gui/assets/fonts/Ubuntu-Bold.ttf"
SHOT = ROOT / "docs/src/images/taperbench-editor.png"
OUT = ROOT / "docs/src/images/social-preview.png"

W, H = 1280, 640
SAFE = 40
LEFT = 72  # text column's left edge, well inside the safe area

TAGLINE = ["Get your live concert", "recordings ready to share."]
SUBLINE = ["Split, fix, tag, render and upload a show.", "Free for Windows, macOS and Linux."]
ADDRESS = "taperbench.com"

BG_TOP = (24, 27, 33)
BG_BOTTOM = (12, 13, 16)
ACCENT = (110, 180, 255)  # the dark theme's selection blue (theme.rs)
TEXT = (240, 242, 245)
MUTED = (160, 166, 176)


def body_font(size: int, weight: str = "Medium") -> ImageFont.FreeTypeFont:
    for path in (
        f"/usr/share/fonts/opentype/inter/Inter-{weight}.otf",
        f"/usr/share/fonts/truetype/inter/Inter-{weight}.ttf",
    ):
        if Path(path).exists():
            return ImageFont.truetype(path, size)
    return ImageFont.truetype(str(TITLE_FONT), size)


def background() -> Image.Image:
    im = Image.new("RGB", (W, H))
    d = ImageDraw.Draw(im)
    for y in range(H):
        t = y / (H - 1)
        d.line([(0, y), (W, y)], fill=tuple(round(a + (b - a) * t) for a, b in zip(BG_TOP, BG_BOTTOM)))
    # A soft blue glow behind the screenshot, drawn small and scaled up.
    glow = Image.new("L", (W // 4, H // 4), 0)
    ImageDraw.Draw(glow).ellipse([170, 20, 360, 150], fill=70)
    glow = glow.filter(ImageFilter.GaussianBlur(28)).resize((W, H), Image.BILINEAR)
    im.paste(Image.new("RGB", (W, H), (40, 90, 150)), (0, 0), glow)
    return im


def screenshot(width: int) -> tuple[Image.Image, Image.Image]:
    shot = Image.open(SHOT).convert("RGB")
    shot = shot.resize((width, round(shot.height * width / shot.width)), Image.LANCZOS)
    mask = Image.new("L", shot.size, 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, shot.width - 1, shot.height - 1], 14, fill=255)
    return shot, mask


def main() -> None:
    im = background()

    # Editor screenshot, running off the right edge, with a drop shadow and a hairline border.
    shot, mask = screenshot(780)
    sx, sy = 690, (H - shot.height) // 2 + 6
    shadow = Image.new("L", (W, H), 0)
    shadow.paste(mask, (sx, sy + 14))
    shadow = shadow.resize((W // 4, H // 4)).filter(ImageFilter.GaussianBlur(8)).resize((W, H), Image.BILINEAR)
    im.paste((0, 0, 0), (0, 0), shadow.point(lambda v: v * 0.8))
    im.paste(shot, (sx, sy), mask)
    ImageDraw.Draw(im).rounded_rectangle(
        [sx, sy, sx + shot.width - 1, sy + shot.height - 1], 14, outline=(70, 76, 88), width=2
    )

    d = ImageDraw.Draw(im)

    # Icon and name.
    icon = Image.open(ICON).convert("RGBA")
    bbox = icon.getbbox()
    icon = icon.crop(bbox)
    ih = 112
    icon = icon.resize((round(icon.width * ih / icon.height), ih), Image.LANCZOS)
    top = 92
    im.paste(icon, (LEFT, top), icon)

    title = ImageFont.truetype(str(TITLE_FONT), 68)
    tx = LEFT + icon.width + 22
    tb = d.textbbox((0, 0), "TaperBench", font=title)
    d.text((tx, top + (ih - (tb[3] - tb[1])) // 2 - tb[1]), "TaperBench", font=title, fill=TEXT)

    # Tagline, subline, address.
    y = top + ih + 52
    tag = body_font(40, "SemiBold")
    for line in TAGLINE:
        d.text((LEFT, y), line, font=tag, fill=TEXT)
        y += 52
    y += 18
    sub = body_font(24, "Regular")
    for line in SUBLINE:
        d.text((LEFT, y), line, font=sub, fill=MUTED)
        y += 34
    addr = body_font(28, "SemiBold")
    ab = d.textbbox((0, 0), ADDRESS, font=addr)
    ay = H - 92
    d.text((LEFT, ay), ADDRESS, font=addr, fill=ACCENT)
    d.rounded_rectangle([LEFT, ay + ab[3] + 10, LEFT + 56, ay + ab[3] + 14], 2, fill=ACCENT)

    assert tx + d.textlength("TaperBench", font=title) < sx - 24, "name runs into the screenshot"
    assert ay + ab[3] + 14 <= H - SAFE, "address runs into the safe-area margin"
    im.save(OUT)
    print(f"wrote {OUT.relative_to(ROOT)} ({W}x{H})")


if __name__ == "__main__":
    main()

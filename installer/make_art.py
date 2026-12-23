"""Draws the icon, the installer pictures and the banner (needs Pillow). Results are committed.

The mark is a clock whose hands make a check mark: "checa" + "listo".
"""
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).parent.parent
ASSETS = ROOT / "crates/app/assets"
INK, TEAL, MINT, PAPER, AMBER = "#10363a", "#0c7a6d", "#a9d6cd", "#f3f6f5", "#ffb020"


def font(weight, size):
    return ImageFont.truetype(str(ASSETS / f"fonts/SourceSans3-{weight}.otf"), size)


def stroke(d, points, width, fill):
    d.line(points, fill=fill, width=width, joint="curve")
    for x, y in points:
        d.ellipse((x - width / 2, y - width / 2, x + width / 2, y + width / 2), fill=fill)


def dial(size, ticks=True):
    """The clock alone, on transparency."""
    s = 1024
    img = Image.new("RGBA", (s, s))
    d = ImageDraw.Draw(img)
    d.ellipse((60, 60, s - 60, s - 60), fill="white")
    if ticks:
        for a, b in (((512, 130), (512, 190)), ((894, 512), (834, 512)), ((512, 894), (512, 834)), ((130, 512), (190, 512))):
            stroke(d, (a, b), 34, MINT)
    stroke(d, ((330, 420), (490, 600), (740, 310)), 104, TEAL)
    return img.resize((size, size), Image.LANCZOS)


def icon(size):
    s = 1024
    img = Image.new("RGBA", (s, s))
    ImageDraw.Draw(img).rounded_rectangle((24, 24, s - 24, s - 24), 220, fill=INK)
    # Ticks turn to mud in the tiny sizes.
    small = size <= 48
    n = 940 if small else 800
    img.alpha_composite(dial(n, not small), ((s - n) // 2, (s - n) // 2))
    return img.resize((size, size), Image.LANCZOS)


def welcome():
    w, h = 328, 628
    img = Image.new("RGB", (w, h), INK)
    d = ImageDraw.Draw(img)
    big = dial(420)
    img.paste(big, (90, 330), big)
    d.text((28, 40), "Checalisto", font=font("Bold", 52), fill="white")
    d.text((28, 108), "Entradas y salidas,", font=font("Regular", 28), fill=MINT)
    d.text((28, 142), "sin complicarse.", font=font("Regular", 28), fill=MINT)
    img.save(ROOT / "installer/art/welcome.bmp")


def header():
    img = Image.new("RGB", (300, 114), "white")
    img.paste(icon(90), (196, 12), icon(90))
    img.save(ROOT / "installer/art/header.bmp")


def banner():
    img = Image.new("RGB", (1280, 640), INK)
    d = ImageDraw.Draw(img)
    mark = dial(150)
    img.paste(mark, (64, 96), mark)
    d.text((60, 270), "Checalisto", font=font("Bold", 104), fill="white")
    d.text((64, 400), "Entradas y salidas del personal,", font=font("Regular", 34), fill=MINT)
    d.text((64, 444), "en tu propia computadora.", font=font("Regular", 34), fill=MINT)
    d.text((64, 540), "Windows 10 y 11  ·  Software libre  ·  Rust", font=font("Semibold", 24), fill=AMBER)
    shot = ROOT / "docs/images/marcar.png"
    if shot.exists():
        s = Image.open(shot).convert("RGB")
        s = s.resize((900, round(s.height * 900 / s.width)), Image.LANCZOS)
        d.rounded_rectangle((632, 66, 1300, 66 + s.height + 16), 14, fill=TEAL)
        img.paste(s, (640, 74))
    img.save(ROOT / "docs/images/banner.png", optimize=True)


icon(256).save(ASSETS / "icon.png")
sizes = (16, 24, 32, 48, 64, 128, 256)
icon(256).save(ASSETS / "icon.ico", sizes=[(n, n) for n in sizes], append_images=[icon(n) for n in sizes])
icon(1024).save(ROOT / "installer/art/icon.icns")
welcome()
header()
banner()

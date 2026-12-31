#!/usr/bin/env python3
"""Draws the Stream Deck images and assets/discord-logo.png. Needs Pillow.
Usage: python icons.py <path to Phosphor.ttf from the egui-phosphor crate>"""
import pathlib, sys
from PIL import Image, ImageDraw, ImageFont

here = pathlib.Path(__file__).resolve().parent
root = here.parent.parent
out = here / "com.reclip.recorder.sdPlugin/imgs"
MINT, RED, WHITE, GREY = (0, 244, 208), (255, 92, 84), (255, 255, 255), (156, 161, 173)
DARK = (14, 18, 23)
mark = Image.open(root / "assets/icon.png").convert("RGBA")


def glyph(size, code, color, part, dy=0.0):
    big = size * 4
    im = Image.new("RGBA", (big, big), color + (0,))
    f = ImageFont.truetype(sys.argv[1], int(big * part))
    ImageDraw.Draw(im).text((big / 2, big * (0.5 + dy)), chr(code), font=f, fill=color + (255,), anchor="mm")
    return im.resize((size, size), Image.LANCZOS)


def logo(size, part, color=None):
    n = round(size * part)
    m = mark.resize((n, n), Image.LANCZOS)
    if color:
        m = Image.merge("RGBA", [Image.new("L", m.size, c) for c in color] + [m.getchannel("A")])
    im = Image.new("RGBA", (size, size), (color or MINT) + (0,))
    im.paste(m, ((size - n) // 2,) * 2)
    return im


def back(size, front, radius=0.0):
    im = Image.new("RGBA", (size * 2, size * 2), DARK + (0,))
    ImageDraw.Draw(im).rounded_rectangle((0, 0, size * 2 - 1, size * 2 - 1), size * 2 * radius, fill=DARK + (255,))
    im = im.resize((size, size), Image.LANCZOS)
    im.alpha_composite(front)
    return im


def both(name, size, draw):
    draw(size).save(out / f"{name}.png", optimize=True)
    draw(size * 2).save(out / f"{name}@2x.png", optimize=True)


both("plugin", 256, lambda s: back(s, logo(s, 0.62), 0.18))
both("category", 28, lambda s: logo(s, 0.92, WHITE))
BUFFER, RECORD, STOP, PAUSE, PLAY = 0xE1A0, 0xE3EE, 0xE46C, 0xE39E, 0xE3D0
MIC, MIC_OFF, SOUND, SOUND_OFF, CAMERA, WINDOW = 0xE326, 0xE328, 0xE44A, 0xE45C, 0xE10E, 0xE5DA
for name, code in dict(save=0xE248, record=RECORD, pause=PAUSE, buffer=BUFFER, mic=MIC, sound=SOUND, screenshot=CAMERA, open=WINDOW).items():
    both(f"list-{name}", 20, lambda s: glyph(s, code, WHITE, 0.95))
for name, code, color in [
    ("record-0", RECORD, MINT), ("record-1", STOP, RED), ("pause-0", PAUSE, MINT), ("pause-1", PLAY, RED),
    ("buffer-0", BUFFER, MINT), ("buffer-1", BUFFER, GREY), ("mic-0", MIC, MINT), ("mic-1", MIC_OFF, RED),
    ("sound-0", SOUND, MINT), ("sound-1", SOUND_OFF, RED), ("screenshot", CAMERA, MINT), ("open", WINDOW, MINT),
]:
    both(name, 72, lambda s: back(s, glyph(s, code, color, 0.56, -0.1)))
both("save", 72, lambda s: back(s, Image.alpha_composite(Image.new("RGBA", (s, s), DARK + (0,)), logo(s, 0.5).transform((s, s), Image.AFFINE, (1, 0, 0, 0, 1, s * 0.1)))))
back(1024, logo(1024, 0.62)).convert("RGB").save(root / "assets/discord-logo.png", optimize=True)

#!/usr/bin/env python3
"""Generate the DeepVoice icon: a deep teal tile, a large D and a voice wave."""
from pathlib import Path
import subprocess
import sys

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "assets"
RES = ROOT / "resources"
OUT.mkdir(exist_ok=True)
RES.mkdir(exist_ok=True)

S = 1024
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))

# Diagonal gradient: deep blue at the bottom-left to bright teal at the top-right.
top_left = (10, 38, 64)
bottom_right = (7, 150, 154)
grad = Image.new("RGBA", (S, S))
gp = grad.load()
for y in range(S):
    for x in range(S):
        t = (x + y) / (2 * (S - 1))
        c = tuple(int(top_left[i] * (1 - t) + bottom_right[i] * t) for i in range(3)) + (255,)
        gp[x, y] = c

mask = Image.new("L", (S, S), 0)
ImageDraw.Draw(mask).rounded_rectangle((26, 26, S - 26, S - 26), radius=220, fill=255)
img.paste(grad, (0, 0), mask)

# Soft light behind the mark.
glow = Image.new("RGBA", (S, S), (0, 0, 0, 0))
ImageDraw.Draw(glow).ellipse((120, 70, 820, 660), fill=(120, 255, 235, 42))
glow = glow.filter(ImageFilter.GaussianBlur(110))
img = Image.alpha_composite(img, Image.composite(glow, Image.new("RGBA", (S, S)), mask))

# A clean D glyph (Arial Rounded Bold ships with macOS). The counters of the
# glyph are transparent, so the hole shows the teal gradient and the voice bars.
d_alpha = Image.new("L", (S, S), 0)
font_path = "/System/Library/Fonts/Supplemental/Arial Rounded Bold.ttf"
font = ImageFont.truetype(font_path, 850)
bbox = font.getbbox("D")
glyph_x = (S - (bbox[2] - bbox[0])) // 2 - bbox[0]
glyph_y = (S - (bbox[3] - bbox[1])) // 2 - bbox[1]
ImageDraw.Draw(d_alpha).text((glyph_x, glyph_y), "D", font=font, fill=255)

# Soft shadow under the letter.
shadow_alpha = d_alpha.filter(ImageFilter.GaussianBlur(20))
shadow_alpha = ImageChops.offset(shadow_alpha, 10, 16)
shadow = Image.new("RGBA", (S, S), (0, 20, 32, 0))
shadow.putalpha(shadow_alpha.point(lambda value: int(value * 0.30)))
img = Image.alpha_composite(img, shadow)

# White D.
letter = Image.new("RGBA", (S, S), (250, 254, 253, 255))
letter.putalpha(d_alpha)
img = Image.alpha_composite(img, letter)

# Bright voice waveform in the opening of the D.
draw = ImageDraw.Draw(img)
wave = (152, 255, 235, 255)
for x, half in ((452, 58), (512, 142), (572, 84)):
    draw.rounded_rectangle((x - 23, 512 - half, x + 23, 512 + half), radius=23, fill=wave)

png_path = OUT / "AppIcon.png"
img.save(png_path)
print(f"wrote {png_path}")
for size in (16, 24, 32, 48, 64, 128, 256, 512):
    img.resize((size, size), Image.Resampling.LANCZOS).save(OUT / f"AppIcon-{size}.png")

# Monochrome template for the macOS menu bar (no rounded-square background).
tray = Image.new("RGBA", (S, S), (0, 0, 0, 0))
black_letter = Image.new("RGBA", (S, S), (0, 0, 0, 255))
black_letter.putalpha(d_alpha)
tray = Image.alpha_composite(tray, black_letter)
tray_draw = ImageDraw.Draw(tray)
for x, half in ((452, 58), (512, 142), (572, 84)):
    tray_draw.rounded_rectangle(
        (x - 23, 512 - half, x + 23, 512 + half), radius=23, fill=(0, 0, 0, 255)
    )
tray.resize((36, 36), Image.Resampling.LANCZOS).save(RES / "TrayIconTemplate.png")
print(f"wrote {RES / 'TrayIconTemplate.png'}")

# macOS .icns (only on macOS where iconutil exists). Keep the PNG path usable on
# Linux and in the Linux packages.
if sys.platform == "darwin":
    iconset = ROOT / "build" / "DeepVoice.iconset"
    iconset.mkdir(parents=True, exist_ok=True)
    for name, size in (
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ):
        img.resize((size, size), Image.Resampling.LANCZOS).save(iconset / name)
    subprocess.run(
        ["iconutil", "-c", "icns", str(iconset), "-o", str(RES / "AppIcon.icns")],
        check=True,
    )
    print(f"wrote {RES / 'AppIcon.icns'}")

"""Generate firmware bitmap font atlases from IBM Plex Sans JP.

Source font: IBM Plex Sans JP Medium, from the google/fonts repository:
  https://raw.githubusercontent.com/google/fonts/main/ofl/ibmplexsansjp/IBMPlexSansJP-Medium.ttf
License: SIL Open Font License 1.1, see THIRD_PARTY_LICENSES.html
(generated from about.hbs) for the copyright notice and full text.

The atlases are a rasterized Latin subset (printable ASCII 32-126)
only; firmware text rendering is byte based and has no Japanese
glyph support yet. The TTF itself is not stored in this repository.

Usage:
  uv run --with pillow python3 make_font.py [path-to-ttf]

Output format, per glyph, 95 glyphs in ASCII order:
  u16 advance in 1/64 px, i8 x offset, alpha bytes row-major.
font14.bin: 18x20 canvas, rendered at 15 px.
font32.bin: 36x38 canvas, rendered at 34 px.
"""
import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

# (output name, canvas width, canvas height, render size, y shift)
# The y shift puts the tallest glyph top at row 0 so capitals sit
# near the top of the canvas and descenders stay inside it.
SLOTS = [
    ("font14.bin", 18, 20, 15, -3),
    ("font32.bin", 36, 38, 34, -9),
]


def render_slot(font_path, width, height, size, y_shift):
    font = ImageFont.truetype(str(font_path), size)
    out = bytearray()
    for code in range(32, 127):
        ch = chr(code)
        bbox = font.getbbox(ch)
        # Shift right only when ink starts left of the pen position;
        # the record x offset compensates so layout stays exact.
        x_shift = max(0, -bbox[0])
        # Render oversized first and verify nothing is clipped.
        big = Image.new("L", (width + 16, height + 16), 0)
        ImageDraw.Draw(big).text(
            (8 + x_shift, 8 + y_shift), ch, font=font, fill=255
        )
        crop = big.crop((8, 8, 8 + width, 8 + height))
        outside = sum(big.getdata()) - sum(crop.getdata())
        if outside:
            raise SystemExit(f"glyph {ch!r} at {size}px clips: {outside}")
        advance = round(font.getlength(ch) * 64)
        out.extend(advance.to_bytes(2, "little"))
        out.append((-x_shift) & 0xFF)
        out.extend(crop.getdata())
    return bytes(out)


def main():
    font_path = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(
        "/tmp/plex/IBMPlexSansJP-Medium.ttf"
    )
    if not font_path.exists():
        raise SystemExit(
            f"font not found: {font_path}\n"
            "Download IBM Plex Sans JP Medium from the google/fonts "
            "repository (see module docstring) and pass its path."
        )
    root = Path(__file__).resolve().parents[1] / "src"
    for name, width, height, size, y_shift in SLOTS:
        data = render_slot(font_path, width, height, size, y_shift)
        (root / name).write_bytes(data)
        print(f"{name}: {len(data)} bytes, {size}px on {width}x{height}")


if __name__ == "__main__":
    main()

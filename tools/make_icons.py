"""Draws the CraftShots icon and saves it in the formats the app uses.

Usage:  python tools/make_icons.py
Needs Pillow. Writes to app/icons/.
"""

from pathlib import Path

from PIL import Image, ImageDraw

SIDE = 1024
OUTPUT = Path(__file__).resolve().parent.parent / "app" / "icons"

LIGHT_GREEN = (76, 175, 80)
DARK_GREEN = (27, 94, 32)
WHITE = (255, 255, 255)
SKY = (187, 222, 251)
HILL = (46, 125, 50)
HILL_SHADE = (27, 94, 32)
SUN = (255, 202, 40)


def background() -> Image.Image:
    """Rounded square with a vertical gradient."""
    gradient = Image.new("RGBA", (SIDE, SIDE))
    pix = gradient.load()
    for y in range(SIDE):
        t = y / (SIDE - 1)
        color = tuple(round(a + (b - a) * t) for a, b in zip(LIGHT_GREEN, DARK_GREEN)) + (255,)
        for x in range(SIDE):
            pix[x, y] = color
    mask = Image.new("L", (SIDE, SIDE), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, SIDE - 1, SIDE - 1), radius=220, fill=255)
    gradient.putalpha(mask)
    return gradient


def photo(opacity: int, with_landscape: bool) -> Image.Image:
    """A photo: a white frame and, if asked for, a landscape of blocks inside."""
    layer = Image.new("RGBA", (SIDE, SIDE), (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)
    x0, y0, x1, y1 = 212, 292, 812, 732
    d.rounded_rectangle((x0, y0, x1, y1), radius=56, fill=WHITE + (opacity,))
    if with_landscape:
        m = 44  # thickness of the frame
        ix0, iy0, ix1, iy1 = x0 + m, y0 + m, x1 - m, y1 - m
        d.rounded_rectangle((ix0, iy0, ix1, iy1), radius=20, fill=SKY + (255,))
        # Square sun.
        d.rectangle((ix1 - 150, iy0 + 44, ix1 - 62, iy0 + 132), fill=SUN + (255,))
        # Stepped hill, made of blocks.
        step = (ix1 - ix0) // 8
        heights = [1, 2, 3, 4, 3, 2, 2, 1]
        for i, h in enumerate(heights):
            bx0 = ix0 + i * step
            bx1 = ix1 if i == len(heights) - 1 else bx0 + step
            by0 = iy1 - h * step * 0.62
            color = HILL if i < 4 else HILL_SHADE
            d.rectangle((bx0, by0, bx1, iy1), fill=color + (255,))
        # Rounds the lower corners of the landscape again.
        inside = Image.new("L", (SIDE, SIDE), 0)
        ImageDraw.Draw(inside).rounded_rectangle((ix0, iy0, ix1, iy1), radius=20, fill=255)
        frame = Image.new("L", (SIDE, SIDE), 0)
        ImageDraw.Draw(frame).rounded_rectangle((x0, y0, x1, y1), radius=56, fill=255)
        ImageDraw.Draw(frame).rectangle((ix0, iy0, ix1, iy1), fill=0)
        alpha = Image.composite(Image.new("L", (SIDE, SIDE), 255), Image.new("L", (SIDE, SIDE), 0), inside)
        alpha = Image.composite(Image.new("L", (SIDE, SIDE), 255), alpha, frame)
        layer.putalpha(alpha)
    return layer


def icon() -> Image.Image:
    img = background()
    # Two photos behind, rotated: the idea is "gathering".
    for angle, opacity in ((-13, 110), (9, 170)):
        behind = photo(opacity, with_landscape=False).rotate(angle, resample=Image.BICUBIC, center=(512, 512))
        img = Image.alpha_composite(img, behind)
    return Image.alpha_composite(img, photo(255, with_landscape=True))


def main() -> None:
    OUTPUT.mkdir(parents=True, exist_ok=True)
    master = icon()
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    versions = {t: master.resize((t, t), Image.LANCZOS) for t in sizes}

    versions[256].save(OUTPUT / "icon.png")
    versions[256].save(
        OUTPUT / "icon.ico",
        format="ICO",
        sizes=[(t, t) for t in sizes],
        append_images=[versions[t] for t in sizes if t != 256],
        bitmap_format="bmp",
    )
    # RGBA pixels without a header, so that the app loads them without decoding anything.
    for t in (32, 128):
        (OUTPUT / f"icon_{t}.rgba").write_bytes(versions[t].tobytes())
    print("Icons written to", OUTPUT)


if __name__ == "__main__":
    main()

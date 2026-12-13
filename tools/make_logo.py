import sys
from pathlib import Path
from PIL import Image, ImageDraw

NIGHT = (0x1C, 0x21, 0x30)
HORIZON = (0xFF, 0xB8, 0x6B)
SS = 8


def squircle_mask(n, exp=5.0):
    m = Image.new("L", (n, n), 0)
    px = m.load()
    r = n / 2
    for y in range(n):
        for x in range(n):
            dx, dy = abs(x + 0.5 - r) / r, abs(y + 0.5 - r) / r
            if dx**exp + dy**exp <= 1.0:
                px[x, y] = 255
    return m


def draw(size, tile=True):
    n = size * SS
    img = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    u = n / 100.0
    small = size <= 24
    mid = size <= 48

    if tile:
        bg = Image.new("RGBA", (n, n), NIGHT + (255,))
        img.paste(bg, (0, 0), squircle_mask(n))

    hy = 58 * u
    r = (27 if small else 25) * u
    cx = 50 * u
    d.pieslice([cx - r, hy - r, cx + r, hy + r], 180, 360, fill=HORIZON + (255,))

    if small:
        bars = [(-23, 21, 1.0), (-9, 15, 0.62)]
        gap, th = 4.5, 7.0
    elif mid:
        bars = [(-25, 21, 1.0), (-14, 18, 0.72), (-17, 5, 0.48)]
        gap, th = 4.2, 5.2
    else:
        bars = [(-26, 20, 1.0), (-13, 19, 0.74), (-20, 6, 0.52), (-3, 11, 0.32)]
        gap, th = 3.8, 4.4
    y = hy + gap * u
    for (x0, x1, a) in bars:
        col = tuple(round(h * a + b * (1 - a)) for h, b in zip(HORIZON, NIGHT)) + (255,)
        d.rounded_rectangle([cx + x0 * u, y, cx + x1 * u, y + th * u], radius=th * u / 2, fill=col)
        y += th * u + gap * u * 0.8

    return img.resize((size, size), Image.LANCZOS)


def main():
    out = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    out.mkdir(parents=True, exist_ok=True)
    sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
    frames = [draw(s) for s in sizes]
    frames[-1].save(out / "lumora.ico", sizes=[(s, s) for s in sizes], append_images=frames[:-1])
    draw(256).save(out / "lumora-256.png")
    draw(64).save(out / "lumora-64.png")
    draw(1024).save(out / "lumora-1024.png")


main()

#!/usr/bin/env python3
"""Иконки трея и точки статуса для меню — из фирменной иконки app-icon.svg.

Трей: точка на tray-32.png перекрашивается в цвет худшего статуса (§2 промпта трея).
Перекраска идёт по HLS — тон и насыщенность берутся у целевого цвета, светлота
сдвигается на ту же величину, что и у исходного пикселя относительно #4CC38A.
Так сохраняются градиент точки, её свечение и сглаживание, нарисованные дизайнером.

Меню: точки Ø8 px в поле 16×16 с тем же градиентом и свечением.

Запуск:  python tools/gen-tray-icons.py
"""
import colorsys
import os

from PIL import Image, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ICONS = os.path.join(ROOT, "src-tauri", "icons", "tray")

# Палитра статусов (§2, §3 промпта; совпадает с tokens.css и os/tray.rs).
OK, DEGRADED, SUSPECT, ERR, IDLE = "#4CC38A", "#F08A3E", "#E3A63A", "#E5624F", "#6B7280"
WARN = SUSPECT  # трей объединяет degraded и suspect в один «жёлтый»

# Исходный градиент точки в app-icon.svg: светлый край → тёмный, свечение = базовый цвет.
SRC_BASE, SRC_LIGHT, SRC_DARK = "#4CC38A", "#84EBB6", "#3AAE74"

TRAY = {"ok": OK, "warn": WARN, "err": ERR, "idle": IDLE}
MENU = {"ok": OK, "degraded": DEGRADED, "suspect": SUSPECT, "err": ERR, "idle": IDLE}


def hex_rgb(s):
    s = s.lstrip("#")
    return tuple(int(s[i : i + 2], 16) for i in (0, 2, 4))


def to_hls(rgb):
    r, g, b = (c / 255.0 for c in rgb)
    return colorsys.rgb_to_hls(r, g, b)


def from_hls(h, l, s):
    r, g, b = colorsys.hls_to_rgb(h, min(1.0, max(0.0, l)), min(1.0, max(0.0, s)))
    return (round(r * 255), round(g * 255), round(b * 255))


BH, BL, BS = to_hls(hex_rgb(SRC_BASE))


def shift(dst_hex, src_rgb):
    """Пиксель исходной (зелёной) точки → тот же оттенок в семье цвета dst_hex.

    Тон поворачивается, а не подменяется: разброс тонов внутри градиента
    сохраняется, и при dst == #4CC38A преобразование тождественно.
    """
    dh, dl, ds = to_hls(hex_rgb(dst_hex))
    h, l, s = to_hls(src_rgb)
    return from_hls((h + dh - BH) % 1.0, l + (dl - BL), s * (ds / BS) if BS else 0.0)


def recolor_tray(src_png, dst_hex, out):
    """Перекрасить точку и свечение, не трогая синие плитки."""
    im = Image.open(src_png).convert("RGBA")
    px = im.load()
    w, h = im.size
    for y in range(h):
        for x in range(w):
            r, g, b, a = px[x, y]
            if a == 0 or g <= b:  # плитки #7C8CF8 и пустота — мимо
                continue
            px[x, y] = (*shift(dst_hex, (r, g, b)), a)
    im.save(out, optimize=True)
    return out


def menu_dot(dst_hex, out, size=16, dot_d=8, ss=8):
    """Точка Ø dot_d в поле size×size: свечение + радиальный градиент, как у иконки."""
    light = shift(dst_hex, hex_rgb(SRC_LIGHT))
    dark = shift(dst_hex, hex_rgb(SRC_DARK))
    n = size * ss
    cx = cy = n / 2.0
    rad = dot_d / 2.0 * ss

    glow = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    gr = rad * 1.25
    ImageDraw.Draw(glow).ellipse(
        [cx - gr, cy - gr, cx + gr, cy + gr], fill=(*hex_rgb(dst_hex), 140)
    )
    glow = glow.filter(ImageFilter.GaussianBlur(rad * 0.40))

    # Радиальный градиент как в SVG: центр (.38,.32) и радиус .75 от bbox круга.
    gx, gy, grad = cx - rad + 0.38 * 2 * rad, cy - rad + 0.32 * 2 * rad, 0.75 * 2 * rad
    dot = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    dp = dot.load()
    for y in range(n):
        for x in range(n):
            d = ((x + 0.5 - cx) ** 2 + (y + 0.5 - cy) ** 2) ** 0.5
            if d > rad + 1:
                continue
            t = min(1.0, (((x + 0.5 - gx) ** 2 + (y + 0.5 - gy) ** 2) ** 0.5) / grad)
            col = tuple(round(light[i] + (dark[i] - light[i]) * t) for i in range(3))
            dp[x, y] = (*col, 255 if d <= rad else round((rad + 1 - d) * 255))

    out_im = Image.alpha_composite(glow, dot).resize((size, size), Image.LANCZOS)
    out_im.save(out, optimize=True)
    return out


def main():
    os.makedirs(ICONS, exist_ok=True)
    src = os.path.join(ICONS, "tray-32.png")
    for name, col in TRAY.items():
        print("tray ", recolor_tray(src, col, os.path.join(ICONS, f"tray-32-{name}.png")))
    for name, col in MENU.items():
        print("dot  ", menu_dot(col, os.path.join(ICONS, f"menu-dot-{name}.png")))


if __name__ == "__main__":
    main()

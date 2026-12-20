# -*- coding: utf-8 -*-
"""Prism 安装器品牌素材生成

视觉语言对齐 ui/css/style.css 的 Liquid Glass 主题：
- 深蓝黑渐变底 (#0a0e1c 系) + 径向光斑 (#4f7dff / #234a6e / #43306e)
- 玻璃卡片：半透明白渐变 + 圆角 + 高光描边
- 荧光蓝主色 #6fc3ff -> #3d8bff

产物（生成在脚本所在目录）：
  wizard-image.png   欢迎/完成页左侧大图 656x1256 (164:314 比例)
  wizard-small.png   右上角小图 232x232 (正方形)

依赖：pillow、numpy
用法：python installer/gen_assets.py
"""
import os
import sys

import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
OUT = HERE


def first_existing(*paths):
    for p in paths:
        if p and os.path.isfile(p):
            return p
    return None


# 图标：优先使用预先导出的 256px PNG，其次使用 tauri 生成的 128x128@2x
ICON = first_existing(
    os.path.join(HERE, "icon-256.png"),
    os.path.join(ROOT, "src-tauri", "icons", "128x128@2x.png"),
    os.path.join(ROOT, "src-tauri", "icons", "128x128.png"),
    os.path.join(ROOT, "src-tauri", "icons", "icon.png"),
)
if not ICON:
    sys.exit(
        "未找到图标文件。请先运行 scripts/init-icons.ps1 生成 src-tauri/icons，"
        "或把 256x256 的 icon-256.png 放到 installer/ 目录。"
    )

# 字体：微软雅黑优先，退回黑体
FONT_BOLD = first_existing(
    r"C:\Windows\Fonts\msyhbd.ttc",
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
)
FONT_REG = first_existing(
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\simhei.ttf",
)
if not FONT_BOLD or not FONT_REG:
    sys.exit("未找到中文字体（微软雅黑/黑体），请确认系统字体可用。")


def radial_glow(size, cx, cy, radius, color, alpha_peak=150):
    """叠加一个径向光斑 (RGBA)，color=(r,g,b)"""
    w, h = size
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float64)
    d = np.sqrt((xx - cx) ** 2 + (yy - cy) ** 2) / radius
    a = np.clip(1.0 - np.clip(d, 0, 1), 0, 1) ** 2
    a = (a * alpha_peak).astype(np.uint8)
    layer = np.zeros((h, w, 4), dtype=np.uint8)
    layer[..., 0] = color[0]
    layer[..., 1] = color[1]
    layer[..., 2] = color[2]
    layer[..., 3] = a
    return Image.fromarray(layer, "RGBA")


def dark_base(size):
    """深蓝黑多层径向渐变背景"""
    w, h = size
    top = np.array([16, 26, 56, 255], dtype=np.float64)
    mid = np.array([10, 16, 40, 255], dtype=np.float64)
    bot = np.array([8, 11, 26, 255], dtype=np.float64)
    yy = np.linspace(0, 1, h)[:, None]
    grad = np.zeros((h, w, 4), dtype=np.float64)
    for c in range(4):
        col = np.where(
            yy < 0.55,
            top[c] + (mid[c] - top[c]) * (yy / 0.55),
            mid[c] + (bot[c] - mid[c]) * ((yy - 0.55) / 0.45),
        )
        grad[..., c] = col
    base = Image.fromarray(grad.astype(np.uint8), "RGBA")
    base = Image.alpha_composite(
        base, radial_glow(size, w * 0.18, h * 0.06, max(w, h) * 0.55, (79, 125, 255), 120)
    )
    base = Image.alpha_composite(
        base, radial_glow(size, w * 0.92, h * 0.30, max(w, h) * 0.60, (35, 74, 110), 110)
    )
    base = Image.alpha_composite(
        base, radial_glow(size, w * 0.10, h * 0.98, max(w, h) * 0.62, (67, 48, 110), 70)
    )
    return base


def rounded_glass(w, h, rad=0.14, fill=(255, 255, 255, 34), edge=(255, 255, 255, 110)):
    """玻璃卡片：圆角矩形 + 内渐变 + 高光描边"""
    img = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    mask = Image.new("L", (w, h), 0)
    d = ImageDraw.Draw(mask)
    d.rounded_rectangle([0, 0, w - 1, h - 1], radius=int(min(w, h) * rad), fill=255)
    inner = np.zeros((h, w, 4), dtype=np.float64)
    top = np.array([*fill[:3], fill[3]], dtype=np.float64)
    bot = np.array([*fill[:3], int(fill[3] * 0.55)], dtype=np.float64)
    yy = np.linspace(0, 1, h)[:, None]
    for c in range(4):
        inner[..., c] = top[c] + (bot[c] - top[c]) * yy
    inner = Image.fromarray(np.clip(inner, 0, 255).astype(np.uint8), "RGBA")
    img.paste(inner, (0, 0), mask)
    stroke = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    ds = ImageDraw.Draw(stroke)
    ds.rounded_rectangle(
        [0, 0, w - 1, h - 1],
        radius=int(min(w, h) * rad),
        outline=edge,
        width=max(2, int(min(w, h) * 0.006)),
    )
    img = Image.alpha_composite(img, stroke)
    gloss = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    dg = ImageDraw.Draw(gloss)
    dg.rounded_rectangle(
        [int(w * 0.04), int(h * 0.03), int(w * 0.96), int(h * 0.34)],
        radius=int(min(w, h) * 0.12),
        fill=(255, 255, 255, 26),
    )
    gloss = gloss.filter(ImageFilter.GaussianBlur(max(4, int(min(w, h) * 0.02))))
    img = Image.alpha_composite(img, gloss)
    return img, mask


def glass_badge(size, icon_img):
    """玻璃圆形徽章（带图标）"""
    s = int(size)
    img = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    circle = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    dc = ImageDraw.Draw(circle)
    pad = int(s * 0.02)
    dc.ellipse([pad, pad, s - pad, s - pad], fill=(200, 225, 255, 90))
    circle = circle.filter(ImageFilter.GaussianBlur(3))
    img = Image.alpha_composite(img, circle)
    icon = icon_img.resize((int(s * 0.60), int(s * 0.60)), Image.Resampling.LANCZOS)
    ix = (s - icon.width) // 2
    iy = (s - icon.height) // 2
    img.alpha_composite(icon, (ix, iy))
    glow = Image.new("RGBA", (s, s), (0, 0, 0, 0))
    dg = ImageDraw.Draw(glow)
    dg.ellipse(
        [int(s * 0.10), int(s * 0.05), int(s * 0.90), int(s * 0.55)],
        fill=(255, 255, 255, 46),
    )
    glow = glow.filter(ImageFilter.GaussianBlur(int(s * 0.05)))
    img = Image.alpha_composite(img, glow)
    return img


def d_text_width(text, font):
    d = ImageDraw.Draw(Image.new("RGBA", (8, 8)))
    bbox = d.textbbox((0, 0), text, font=font)
    return bbox[2] - bbox[0]


def text_with_glow(img, pos, text, font, fill=(255, 255, 255, 255), glow_color=(96, 165, 255, 140), blur=12):
    """先画光晕再画文字"""
    glow_layer = Image.new("RGBA", img.size, (0, 0, 0, 0))
    dg = ImageDraw.Draw(glow_layer)
    dg.text(pos, text, font=font, fill=glow_color)
    glow_layer = glow_layer.filter(ImageFilter.GaussianBlur(blur))
    img.alpha_composite(glow_layer)
    d = ImageDraw.Draw(img)
    d.text(pos, text, font=font, fill=fill)


def draw_big():
    """欢迎/完成页左侧大图 656x1256（164:314 比例）"""
    W, H = 656, 1256
    img = dark_base((W, H))

    cw, ch = int(W * 0.72), int(H * 0.26)
    cx, cy = (W - cw) // 2, int(H * 0.26)
    card, _ = rounded_glass(cw, ch, rad=0.16)
    img.alpha_composite(card, (cx, cy))

    icon = Image.open(ICON).convert("RGBA")
    badge = glass_badge(int(cw * 0.34), icon)
    bx = cx + (cw - badge.width) // 2
    by = cy + int(ch * 0.10)
    img.alpha_composite(badge, (bx, by))

    f_title = ImageFont.truetype(FONT_BOLD, 64)
    title = "Prism"
    tw = d_text_width(title, f_title)
    text_with_glow(
        img,
        (cx + (cw - tw) // 2, by + badge.height + int(ch * 0.06)),
        title,
        f_title,
        fill=(255, 255, 255, 255),
    )

    f_sub = ImageFont.truetype(FONT_REG, 30)
    sub = "液态玻璃 · 文件搜索"
    sw = d_text_width(sub, f_sub)
    text_with_glow(
        img,
        (cx + (cw - sw) // 2, by + badge.height + int(ch * 0.06) + 78),
        sub,
        f_sub,
        fill=(196, 222, 255, 235),
        glow_color=(70, 130, 255, 110),
        blur=8,
    )

    rows = ["全盘实时索引", "毫秒级检索", "增量更新 · 零打扰"]
    f_row = ImageFont.truetype(FONT_REG, 30)
    rh = int(H * 0.20)
    rcard, _ = rounded_glass(int(W * 0.74), rh, rad=0.14)
    img.alpha_composite(rcard, ((W - int(W * 0.74)) // 2, int(H * 0.62)))
    for i, t in enumerate(rows):
        rw = d_text_width(t, f_row)
        ty = int(H * 0.62) + rh // 4 + i * int(rh * 0.26)
        text_with_glow(
            img,
            ((W - rw) // 2, ty),
            t,
            f_row,
            fill=(226, 238, 255, 226),
            glow_color=(80, 140, 255, 80),
            blur=6,
        )

    f_foot = ImageFont.truetype(FONT_REG, 22)
    foot = "Prism Installer"
    fw2 = d_text_width(foot, f_foot)
    text_with_glow(
        img,
        ((W - fw2) // 2, int(H * 0.90)),
        foot,
        f_foot,
        fill=(150, 175, 220, 170),
        glow_color=(60, 100, 200, 60),
        blur=5,
    )

    out = os.path.join(OUT, "wizard-image.png")
    img.convert("RGB").save(out)
    print("wizard-image.png", img.size, "->", out)


def draw_small():
    """右上角小图 232x232 正方形"""
    S = 232
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    circle = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    dc = ImageDraw.Draw(circle)
    dc.ellipse([4, 4, S - 4, S - 4], fill=(10, 22, 48, 210))
    circle = circle.filter(ImageFilter.GaussianBlur(2))
    img = Image.alpha_composite(img, circle)
    img = Image.alpha_composite(img, radial_glow((S, S), S * 0.30, S * 0.15, S * 0.7, (79, 125, 255), 90))
    img = Image.alpha_composite(img, radial_glow((S, S), S * 0.85, S * 0.85, S * 0.7, (35, 74, 110), 70))
    icon = Image.open(ICON).convert("RGBA")
    badge = glass_badge(int(S * 0.94), icon)
    img.alpha_composite(badge, ((S - badge.width) // 2, (S - badge.height) // 2))
    out = os.path.join(OUT, "wizard-small.png")
    img.convert("RGBA").save(out)
    print("wizard-small.png", img.size, "->", out)


draw_big()
draw_small()
print("DONE")
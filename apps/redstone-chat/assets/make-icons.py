# Copyright (c) 2026 Ednelson dos santos
# SPDX-License-Identifier: MPL-2.0
"""Gera os ícones do RedstoneChat (Pillow): balão com "Re", como em Layout/.

    python apps/redstone-chat/assets/make-icons.py

- blocos e lista de apps: balão branco em fundo transparente; o vermelho vem
  do BackgroundColor do manifesto (estilo dos blocos do Windows 10 Mobile);
- StoreLogo: o mesmo em fundo vermelho;
- tela de abertura: balão vermelho cheio com "Re" branco (como no login).
"""
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

RED = (164, 18, 44, 255)
WHITE = (255, 255, 255, 255)
CLEAR = (0, 0, 0, 0)
OUT = Path(__file__).resolve().parent
FONT = Path("C:/Windows/Fonts/segoeuisl.ttf")  # Segoe UI Semilight
SCALE = 4  # desenha 4x maior e reduz, para bordas suaves


def bubble(draw, x, y, w, h, outline=None, fill=None, stroke=0):
    """Balão: retângulo com a ponta embaixo à direita."""
    b = y + h * 0.74
    points = [
        (x, y), (x + w, y), (x + w, b), (x + w * 0.88, b),
        (x + w * 0.88, y + h), (x + w * 0.64, b), (x, b),
    ]
    draw.polygon(points, fill=fill)
    if outline:
        draw.line(points + [points[0]], fill=outline, width=stroke, joint="curve")


def logo(size, box, background=CLEAR, filled=False):
    """Imagem `size` com o logo ocupando a fração `box` da altura."""
    W, H = size[0] * SCALE, size[1] * SCALE
    img = Image.new("RGBA", (W, H), background)
    draw = ImageDraw.Draw(img)
    h = H * box
    w = h * 1.15
    x, y = (W - w) / 2, (H - h) / 2
    stroke = max(2, int(h * 0.045))
    if filled:
        bubble(draw, x, y, w, h, fill=RED)
    else:
        bubble(draw, x, y, w, h, outline=WHITE, stroke=stroke)
    font = ImageFont.truetype(str(FONT), int(h * 0.48))
    text_box = (x, y, x + w, y + h * 0.74)
    cx = (text_box[0] + text_box[2]) / 2
    cy = (text_box[1] + text_box[3]) / 2
    draw.text((cx, cy), "Re", font=font, fill=WHITE, anchor="mm")
    return img.resize(size, Image.LANCZOS)


def main():
    files = {
        "Square44x44Logo.png": logo((44, 44), 0.70),
        "Square71x71Logo.png": logo((71, 71), 0.55),
        "Square150x150Logo.png": logo((150, 150), 0.48),
        "Wide310x150Logo.png": logo((310, 150), 0.48),
        "Square310x310Logo.png": logo((310, 310), 0.44),
        "StoreLogo.png": logo((50, 50), 0.62, background=RED),
        "SplashScreen.png": logo((620, 300), 0.42, filled=True),
    }
    for name, img in files.items():
        img.save(OUT / name)
        print("ok", name, img.size)


if __name__ == "__main__":
    main()

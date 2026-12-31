# Draws the pictures shown in Gaming Mode: the controls, the hint and the hand. Needs Pillow and Noto Sans.
#   python3 share/pad-pictures.py assets
import sys, os
from PIL import Image, ImageDraw, ImageFont
out = sys.argv[1]
F = lambda s, b=False: ImageFont.truetype("/usr/share/fonts/noto/NotoSans-%s.ttf" % ("Bold" if b else "Medium"), s)
INK, DIM, BACK, EDGE = (244, 245, 250, 255), (176, 182, 200, 255), (20, 23, 34, 226), (120, 130, 165, 150)

def panel(w, h, r):
    im = Image.new("RGBA", (w, h), (20, 23, 34, 0)); d = ImageDraw.Draw(im)
    d.rounded_rectangle((3, 3, w - 4, h - 4), r, fill=BACK, outline=EDGE, width=4)
    return im, d

def button(d, x, y, s, t, c):
    if len(t) == 1:
        d.ellipse((x, y, x + s, y + s), fill=c); w = s
    else:
        w = int(s * 1.35); d.rounded_rectangle((x, y + s * .12, x + w, y + s * .88), s * .25, fill=c)
    d.text((x + w / 2, y + s / 2), t, font=F(int(s * .56), True), fill=(16, 18, 26, 255), anchor="mm")
    return w

def cross(d, x, y, s):
    a = s * .32; g = (205, 210, 224, 255)
    d.rounded_rectangle((x + (s - a) / 2, y, x + (s + a) / 2, y + s), 8, fill=g)
    d.rounded_rectangle((x, y + (s - a) / 2, x + s, y + (s + a) / 2), 8, fill=(110, 118, 140, 255))
    d.rectangle((x + (s - a) / 2, y + (s - a) / 2, x + (s + a) / 2, y + (s + a) / 2), fill=g)
    m = x + s / 2; k = s * .10
    d.polygon([(m, y + 6), (m - k, y + 6 + k * 1.2), (m + k, y + 6 + k * 1.2)], fill=(16, 18, 26, 255))
    d.polygon([(m, y + s - 6), (m - k, y + s - 6 - k * 1.2), (m + k, y + s - 6 - k * 1.2)], fill=(16, 18, 26, 255))
    return s

def stick(d, x, y, s):
    d.ellipse((x, y, x + s, y + s), outline=(205, 210, 224, 255), width=6)
    d.ellipse((x + s * .22, y + s * .22, x + s * .78, y + s * .78), fill=(205, 210, 224, 255))
    return s

G, R, B, Yl, W = (126, 211, 118, 255), (240, 112, 104, 255), (112, 172, 246, 255), (246, 208, 92, 255), (205, 210, 224, 255)
w, h = 2400, 440
im, d = panel(w, h, 56)
d.text((w / 2, 66), "The game keeps running. Until you go back, the controller works here.", font=F(46), fill=DIM, anchor="mm")
rows = [[(("stick",), "Move the hand"), (("A",), "Hold to pick up"), (("X",), "Pat"), (("B",), "Back to the game")],
        [(("cross",), "Bigger or smaller"), (("LB", "RB"), "Change avatar"), (("Y",), "Send away")]]
S, f = 80, F(54)
for r, row in enumerate(rows):
    # measure, then centre the row
    size = lambda ks: sum(int(S * 1.35) if len(k) == 2 else S for k in ks) + 14 * (len(ks) - 1)
    total = sum(size(k) + 22 + d.textlength(t, font=f) for k, t in row) + 84 * (len(row) - 1)
    assert total < w - 80, total
    x, y = (w - total) / 2, 138 + r * 134
    for ks, t in row:
        for k in ks:
            x += {"stick": stick, "cross": cross}[k](d, x, y, S) if k in ("stick", "cross") else button(d, x, y, S, k, {"A": G, "B": R, "X": B, "Y": Yl}.get(k, W))
            x += 14
        x += 8
        d.text((x, y + S / 2), t, font=f, fill=INK, anchor="lm"); x += d.textlength(t, font=f) + 84
im.save(os.path.join(out, "pad-card.png"), optimize=True)

f = F(46); t = "Press and hold both sticks to play with me"; tw = d.textlength(t, font=f); s = 72
w, h = int(tw + 2 * s + 160), 124
im, d = panel(w, h, 60)
stick(d, 44, (h - s) / 2, s); stick(d, 44 + s + 14, (h - s) / 2, s)
d.text((44 + 2 * s + 44, h / 2), t, font=f, fill=INK, anchor="lm")
im.save(os.path.join(out, "pad-hint.png"), optimize=True)

for name, r, fill in (("hand", 150, (255, 255, 255, 60)), ("holding", 104, (126, 211, 118, 150))):
    im = Image.new("RGBA", (400, 400), (255, 255, 255, 0)); d = ImageDraw.Draw(im)
    c = 200
    d.ellipse((c - r - 22, c - r - 22, c + r + 22, c + r + 22), fill=(16, 18, 26, 170))
    d.ellipse((c - r, c - r, c + r, c + r), fill=(255, 255, 255, 255))
    d.ellipse((c - r + 30, c - r + 30, c + r - 30, c + r - 30), fill=fill)
    d.ellipse((c - 22, c - 22, c + 22, c + 22), fill=(255, 255, 255, 255), outline=(16, 18, 26, 200), width=6)
    im.resize((200, 200), Image.LANCZOS).save(os.path.join(out, "pad-%s.png" % name), optimize=True)

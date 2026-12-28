"""Draws Findstow's icon (stacked boxes under a magnifier) into windows/runner/resources/app_icon.ico."""
from PIL import Image, ImageDraw

S = 1024
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(img)
d.rounded_rectangle([40, 40, S - 40, S - 40], radius=220, fill=(122, 63, 214, 255))
# Three stacked boxes (the Stow apps).
for i, shade in enumerate([(255, 255, 255, 120), (255, 255, 255, 175), (255, 255, 255, 235)]):
    y = 230 + i * 150
    d.rounded_rectangle([170, y, 610, y + 115], radius=34, fill=shade)
# Magnifier.
cx, cy, r = 650, 560, 190
d.ellipse([cx - r, cy - r, cx + r, cy + r], outline=(255, 214, 92, 255), width=70)
d.ellipse([cx - r + 35, cy - r + 35, cx + r - 35, cy + r - 35], fill=(122, 63, 214, 200))
d.line([cx + 130, cy + 130, cx + 300, cy + 300], fill=(255, 214, 92, 255), width=95)
d.ellipse([cx + 300 - 47, cy + 300 - 47, cx + 300 + 47, cy + 300 + 47], fill=(255, 214, 92, 255))
img.save("windows/runner/resources/app_icon.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
img.resize((256, 256), Image.LANCZOS).save("scripts/icon-preview.png")
print("ok")

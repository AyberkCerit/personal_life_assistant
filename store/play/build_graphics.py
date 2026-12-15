"""Builds the Play store icon and feature graphics (mobile M4).

Run from the repository root with a Python that has Pillow and Playwright (Chromium):
    python3 store/play/build_graphics.py

Play wants a 512 x 512 32-bit PNG icon, full bleed (Play rounds the corners itself), and a
1024 x 500 feature graphic without alpha. scripts/store-assets.test.mjs checks the results.
The colours are the dark theme's tokens (src/theme/tokens.css).
"""
import io
from pathlib import Path

from PIL import Image
from playwright.sync_api import sync_playwright

HERE = Path(__file__).resolve().parent
MARK = (
    '<path d="M22 48V16h12a10 10 0 0 1 0 20H22" fill="none" stroke="#0b1712" stroke-width="7" '
    'stroke-linecap="round" stroke-linejoin="round"/><circle cx="44" cy="46" r="4.5" fill="#0b1712"/>'
)
ICON = f"""<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 64 64">
<rect width="64" height="64" fill="#5fbea1"/><g transform="translate(-1.5)">{MARK}</g></svg>"""
LOGO = f'<svg width="72" height="72" viewBox="4 4 56 56"><rect x="4" y="4" width="56" height="56" rx="14" fill="#5fbea1"/>{MARK}</svg>'
# Lucide "sparkles", the app's AI mark
SPARKLES = (
    '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#94d4c0" stroke-width="1.75" '
    'stroke-linecap="round" stroke-linejoin="round"><path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 '
    '0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 '
    '1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z"/></svg>'
)

TEXTS = {
    "tr": {
        "headline": "Sen yaz,<br>PLA düzenlesin.",
        "sub": "Yapay zekâ telefonunda çalışır",
        "note": "<mark>Yarın 8'de spora gidiyorum.</mark><br>Dün gece <mark>7 saat uyudum.</mark>",
        "cards": [("Spora git", "Yarın 08:00"), ("Uyku", "7 saat")],
    },
    "en": {
        "headline": "You write,<br>PLA sorts it out.",
        "sub": "The AI runs on your phone",
        "note": "<mark>Gym tomorrow at 8.</mark><br>Last night I <mark>slept 7 hours.</mark>",
        "cards": [("Go to the gym", "Tomorrow 08:00"), ("Sleep", "7 hours")],
    },
}

CSS = """
* { box-sizing: border-box; margin: 0 }
body { width: 1024px; height: 500px; display: flex; align-items: center; gap: 56px; padding: 0 72px;
  background: #1a1d22; color: #d2d6de; font-family: 'Ubuntu Sans', 'Segoe UI', Roboto, sans-serif }
.left { flex: 1 } h1 { font-size: 50px; line-height: 1.14; font-weight: 600; margin: 30px 0 16px; white-space: nowrap }
.sub { font-size: 24px; color: #9199a7 }
.right { width: 400px } .note { background: #1f2228; border: 1px solid #2d3139; border-radius: 14px;
  padding: 24px; font-size: 24px; line-height: 1.6 }
mark { background: #243c3c; color: inherit; border-radius: 4px; padding: 2px 4px; margin: 0 -4px }
.card { display: flex; align-items: center; gap: 12px; background: #282b33; border-radius: 12px;
  padding: 18px 20px; margin-top: 14px; font-size: 22px; font-weight: 600 }
.card span { margin-left: auto; font-weight: 400; color: #9199a7 }
"""


def feature(lang: str) -> str:
    t = TEXTS[lang]
    cards = "".join(f'<div class="card">{SPARKLES}{title}<span>{detail}</span></div>' for title, detail in t["cards"])
    return (
        f'<html lang="{lang}"><style>{CSS}</style><body><div class="left">{LOGO}<h1>{t["headline"]}</h1>'
        f'<p class="sub">{t["sub"]}</p></div><div class="right"><div class="note">{t["note"]}</div>{cards}</div></body></html>'
    )


def main() -> None:
    with sync_playwright() as p:
        browser = p.chromium.launch()

        def shot(html: str, width: int, height: int) -> Image.Image:
            page = browser.new_page(viewport={"width": width, "height": height})
            page.set_content(html)
            image = Image.open(io.BytesIO(page.screenshot()))
            page.close()
            return image

        icon = shot(f'<body style="margin:0">{ICON}</body>', 512, 512).convert("RGBA")
        icon.save(HERE / "icon-512.png", optimize=True)
        for lang in TEXTS:
            shot(feature(lang), 1024, 500).convert("RGB").save(HERE / f"feature-graphic-{lang}.png", optimize=True)
        browser.close()
    print("graphics written to", HERE)


if __name__ == "__main__":
    main()

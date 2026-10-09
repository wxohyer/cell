#!/usr/bin/env python3
"""Build review snapshots from the formal Cell icon pack, never runtime assets."""

import html
import json
from pathlib import Path
import xml.etree.ElementTree as ET

DESIGN = Path(__file__).resolve().parent
ROOT = DESIGN.parents[2]
PACK = ROOT / "icons/packs/cell"
NS = "http://www.w3.org/2000/svg"
ET.register_namespace("", NS)


def icon_source(descriptor, size):
    source = descriptor["source"]
    if size != descriptor["default_size"]:
        source = next(
            (v["source"] for v in descriptor["variants"] if v["logical_size"] == size),
            source,
        )
    # Several legacy icons have default_size=16 but a 24 px design source.
    # Explicit optical variants remain authoritative for review at 16.
    if size == 16:
        source = next(v["source"] for v in descriptor["variants"] if v["logical_size"] == 16)
    return ET.fromstring((PACK / source["path"]).read_bytes())


def drawing(descriptor, logical, display=None, x=None, y=None):
    svg = icon_source(descriptor, logical)
    svg.attrib.pop("color", None)
    svg.set("width", str(display or logical))
    svg.set("height", str(display or logical))
    svg.set("aria-hidden", "true")
    if x is not None:
        svg.set("x", str(x))
        svg.set("y", str(y))
    return ET.tostring(svg, encoding="unicode")


def main():
    mapping = json.loads((DESIGN / "icon-mapping-v1.json").read_text())
    manifest = json.loads((PACK / "manifest.json").read_text())
    descriptors = {"cell/" + item["name"]: item for item in manifest["icons"]}
    cards, vector_cards = [], []
    for index, row in enumerate(mapping["icons"]):
        descriptor = descriptors[row["key"]]
        label, key, constant, meaning, change = (
            html.escape(row[field]) for field in ("label", "key", "constant", "meaning", "change")
        )
        samples = "".join(
            '<figure><div class="sample">' + drawing(descriptor, logical, display)
            + '</div><figcaption>' + caption + '</figcaption></figure>'
            for logical, display, caption in [(24, 24, "24 / 1x"), (16, 16, "16 / 1x"), (16, 32, "16 / 2x")]
        )
        cards.append(
            f'<article><div class="card-head"><h2>{label}</h2><span>{change}</span></div>'
            f'<code>{key}</code><div class="swatches"><div class="swatch light">{samples}</div>'
            f'<div class="swatch dark">{samples}</div></div><p>{meaning}</p>'
            f'<code class="constant">{constant}</code></article>'
        )
        x, y = 28 + (index % 3) * 388, 144 + (index // 3) * 190
        parts = [
            f'<g transform="translate({x} {y})">',
            '<rect width="368" height="174" rx="10" fill="#ffffff" stroke="#d5d8de"/>',
            f'<text x="14" y="24" font-size="15" font-weight="600" fill="#18222e">{label}</text>',
            f'<text x="14" y="44" font-size="10" fill="#536173">{key}</text>',
        ]
        for sx, bg, fg in [(14, "#f0f2f5", "#263445"), (192, "#17212d", "#d7e0eb")]:
            parts.append(f'<rect x="{sx}" y="58" width="162" height="82" rx="5" fill="{bg}"/>')
            parts.append(f'<g color="{fg}" fill="{fg}">')
            for logical, display, offset, caption in [(24, 24, 13, "24"), (16, 16, 66, "16"), (16, 32, 114, "16@2x")]:
                parts.append(drawing(descriptor, logical, display, sx + offset, 80 - (display - 24) / 2))
                parts.append(f'<text x="{sx + offset}" y="126" font-size="9">{caption}</text>')
            parts.append('</g>')
        parts.append(f'<text x="14" y="158" font-size="10" fill="#536173">{change} / Cell-owned / Symbolic</text></g>')
        vector_cards.append("\n".join(parts))

    page = '''<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Cell Blueprint refactor icons v1</title>
<style>
:root { --page:#e9edf1; --surface:#fff; --ink:#18222e; --muted:#536173; --border:#d5d8de; --accent:#1876c7; }
* { box-sizing:border-box; } body { margin:0; background:var(--page); color:var(--ink); font-family:"Avenir Next",Verdana,sans-serif; }
main { max-width:1240px; margin:0 auto; padding:36px 24px; }
header { border-top:3px solid var(--ink); padding-top:18px; margin-bottom:26px; }
.eyebrow { font-size:12px; letter-spacing:.16em; text-transform:uppercase; color:var(--muted); }
h1 { font-size:clamp(25px,4vw,40px); letter-spacing:-.04em; margin:10px 0; }
header p { max-width:850px; line-height:1.6; margin:8px 0; color:var(--muted); }
.controls { display:flex; flex-wrap:wrap; gap:10px; align-items:center; margin-top:18px; }
select,button { background:var(--surface); color:var(--ink); border:1px solid var(--border); border-radius:5px; padding:7px 12px; font:inherit; }
a { color:#156ba8; } :focus-visible { outline:3px solid #299de8; outline-offset:3px; }
.grid { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:16px; }
article { background:var(--surface); border:1px solid var(--border); border-radius:10px; padding:16px; }
.card-head { display:flex; justify-content:space-between; gap:8px; align-items:baseline; }
h2 { margin:0 0 8px; font-size:16px; } .card-head span { color:var(--muted); font-size:10px; white-space:nowrap; }
code { display:block; font-family:Menlo,Consolas,monospace; font-size:10px; line-height:1.6; overflow-wrap:anywhere; color:var(--muted); }
.swatches { display:grid; grid-template-columns:1fr 1fr; gap:8px; margin:14px 0; }
.swatch { display:flex; justify-content:space-around; padding:14px 4px 10px; border-radius:5px; }
.light { background:#f0f2f5; color:#263445; } .dark { background:#17212d; color:#d7e0eb; }
figure { margin:0; } .sample { height:36px; display:flex; justify-content:center; align-items:center; }
figcaption { font-size:9px; text-align:center; margin-top:5px; }
article p { font-size:12px; line-height:1.6; min-height:38px; margin:0 0 10px; }
.constant { border-top:1px solid var(--border); padding-top:10px; }
body[data-color="accent"] .sample { color:#268bd7; }
body[data-color="disabled"] .sample { opacity:.4; }
body[data-theme="dark"] { --page:#101820; --surface:#1c2632; --ink:#e1e7ef; --muted:#aab8c7; --border:#344250; }
footer { margin-top:24px; font-size:12px; line-height:1.8; color:var(--muted); }
@media(max-width:1050px) { .grid { grid-template-columns:repeat(2,minmax(0,1fr)); } }
@media(max-width:650px) { main { padding:22px 14px; } .grid { grid-template-columns:1fr; } }
</style></head><body data-theme="light" data-color="normal"><main>
<header><div class="eyebrow">Cell / Blueprint / Icon pack v1</div><h1>Refactor, route, arrange.</h1>
<p>17 new semantic icons, 6 reused identities with optical 16 px sources. Formal Cell-owned Symbolic assets; independent 24 and 16 px geometry.</p>
<p>Status: implemented in the formal icon pack. Blueprint GUI integration and device visual acceptance are separate work.</p>
<div class="controls"><label for="theme">Page theme</label><select id="theme"><option value="light">Light</option><option value="dark">Dark</option></select>
<label for="color">Icon state</label><select id="color"><option value="normal">Normal</option><option value="accent">Accent</option><option value="disabled">Disabled</option></select>
<a href="blueprint-refactor-icons-v1.svg">SVG contact sheet</a><a href="icon-mapping-v1.json">Mapping JSON</a></div></header>
<section class="grid" aria-label="Formal icon samples">''' + "\n".join(cards) + '''</section>
<footer>24 / 1x and 16 / 1x are native optical sizes. 16 / 2x magnifies the 16 px drawing; this is not physical display DPI acceptance.
Both backgrounds stay visible for comparison. Public/private require a text label; eye icons indicate shown/hidden content.
Runtime consumers load only icons/packs/cell/manifest.json through cell_icons::builtin. This page embeds review snapshots from that pack.</footer>
</main><script>
document.querySelector('#theme').addEventListener('change', event => { document.body.dataset.theme=event.target.value; });
document.querySelector('#color').addEventListener('change', event => { document.body.dataset.color=event.target.value; });
</script></body></html>
'''
    (DESIGN / "blueprint-refactor-icons-v1.html").write_text(page)
    sheet = '''<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="1728" viewBox="0 0 1200 1728">
<title>Cell Blueprint refactor icons v1</title><desc>17 new icons and 6 reused identities, 24 and 16 optical sources on light and dark surfaces.</desc>
<rect width="1200" height="1728" fill="#e9edf1"/>
<g font-family="Verdana,sans-serif">
<text x="28" y="42" font-size="12" letter-spacing="2" fill="#536173">CELL / BLUEPRINT / ICON PACK V1</text>
<text x="28" y="86" font-size="32" font-weight="600" fill="#18222e">Refactor, route, arrange.</text>
<text x="28" y="118" font-size="12" fill="#536173">17 new + 6 reused / Cell-owned / Symbolic / implemented / native 24 + 16 / optical 16@2x</text>
''' + "\n".join(vector_cards) + '''
<text x="28" y="1710" font-size="11" fill="#536173">Formal pack snapshots. GUI integration and physical DPI acceptance remain with the consumer.</text>
</g></svg>
'''
    (DESIGN / "blueprint-refactor-icons-v1.svg").write_text(sheet)
    print(f"Generated review HTML and SVG for {len(mapping['icons'])} formal references.")


if __name__ == "__main__":
    main()

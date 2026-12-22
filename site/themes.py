"""Writes the colours of src/theme.rs as CSS, so that the site always wears the themes of the app."""
import re
import sys

source = open(sys.argv[1], encoding="utf-8").read()
themes = re.findall(r'Theme \{\s*name: "(\w+)",(.*?)\n    \}', source, re.S)
assert len(themes) == 8, f"{len(themes)} themes found in {sys.argv[1]}"
for name, body in themes:
    colors = re.findall(r"(\w+): rgba\(0x([0-9A-F]{6})_([0-9A-F]{2})\)", body)
    # mdBook calls its theme navy and gives it a background too. `html` in front wins over that.
    also = ":root, html.navy, " if name == "Khana" else ""
    light = name in ("Paper", "Sage", "Light")
    print(f'{also}html[data-theme="{name}"], [data-theme="{name}"] {{')
    print(f"  color-scheme: {'light' if light else 'dark'};")
    for key, color, alpha in colors:
        print(f"  --{key.replace('_', '-')}: #{color}{'' if alpha == 'FF' else alpha};")
    print("}")

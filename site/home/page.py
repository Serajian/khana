"""Fills page.html with the words of one language: page.py en|fa <version to download>."""
import json
import pathlib
import sys

here = pathlib.Path(__file__).parent
language = sys.argv[1]
words = json.loads((here / f"{language}.json").read_text(encoding="utf-8"))
words["version"] = sys.argv[2]  # the last one, because other words may use it
page = (here / "page.html").read_text(encoding="utf-8")
for name, text in words.items():
    if isinstance(text, dict):
        text = json.dumps(text, ensure_ascii=False)
    assert f"{{{{{name}}}}}" in page, f"page.html does not use {name}"
    page = page.replace(f"{{{{{name}}}}}", text)
assert "{{" not in page, "words are missing: " + page[page.index("{{") :][:40]
print(page)

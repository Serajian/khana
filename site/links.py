"""Checks that every link and picture inside the built site leads somewhere: links.py <folder>."""
import pathlib
import re
import sys
from html.parser import HTMLParser
from urllib.parse import unquote, urlsplit

root = pathlib.Path(sys.argv[1]).resolve()


class Page(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.ids, self.links = set(), []
        self.feed(path.read_text(encoding="utf-8"))

    def handle_starttag(self, tag, attrs):
        for name, value in attrs:
            if name == "id":
                self.ids.add(value)
            elif name in ("href", "src") and value:
                self.links.append(value)


# The prototype is one closed file, and mdBook writes its 404 page for another address.
pages = {p: Page(p) for p in root.rglob("*.html") if p.name not in ("prototype.html", "404.html", "toc.html")}
broken = []
for path, page in pages.items():
    for link in page.links:
        parts = urlsplit(link)
        if parts.scheme or parts.netloc:
            continue
        target = (path.parent / unquote(parts.path)).resolve() if parts.path else path
        if target.is_dir():
            target /= "index.html"
        there = target.exists() and root in target.parents
        if there and parts.fragment and target in pages:
            there = unquote(parts.fragment) in pages[target].ids
        if not there:
            broken.append(f"{path.relative_to(root)}: {link}")
for path in root.glob("assets/**/*.css"):
    for link in re.findall(r'url\("([^"#]+)"\)', path.read_text(encoding="utf-8")):
        if not (path.parent / link).exists():
            broken.append(f"{path.relative_to(root)}: {link}")
print("\n".join(broken) or f"{len(pages)} pages, every link leads somewhere")
sys.exit(bool(broken))

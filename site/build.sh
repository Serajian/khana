#!/bin/sh
# Builds the front page and the guide, in English and Persian, into site/book.
# Needs Python 3 and mdBook 0.5: cargo install mdbook --version 0.5.4
# To look at the result: python3 -m http.server --directory site/book
set -eu
cd "$(dirname "$0")"
# The download links lead to the newest version that is published, not to the one in Cargo.toml.
newest=$(curl -sSf -o /dev/null -w '%{redirect_url}' https://github.com/Serajian/khana/releases/latest)
version=${newest##*/v}
rm -rf book
mkdir -p book/assets book/fa
cp -R fonts ../docs/images home/site.css home/site.js book/assets/
cp ../assets/logo/icon.svg book/assets/logo.svg
cp ../assets/logo/card.png book/assets/
cp ../docs/design/prototype/editor-mac.html book/prototype.html
python3 themes.py ../src/theme.rs > book/assets/themes.css
python3 home/page.py en "$version" > book/index.html
python3 home/page.py fa "$version" > book/fa/index.html
mdbook build en --dest-dir "$PWD/book/guide"
mdbook build fa --dest-dir "$PWD/book/guide-fa"
python3 links.py book
grep -ho 'https://[^"]*/releases/download/[^"]*' book/index.html book/fa/index.html | sort -u | xargs -n 1 curl -sSfIL -o /dev/null
echo "Every download of version $version is there"

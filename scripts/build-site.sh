#!/usr/bin/env bash
# Builds the GitHub Pages site into one folder (default: target/site):
#   index.html, pt-BR/index.html, assets/  the landing pages (site/) and their screenshots
#   docs/en/, docs/pt-BR/                  the two mdBook books (site/book/)
# Needs mdbook on PATH. Usage: scripts/build-site.sh [out-dir]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/target/site}"
case "$out" in /*|[A-Za-z]:*) ;; *) out="$PWD/$out" ;; esac

rm -rf "$out"
mkdir -p "$out/assets" "$out/pt-BR" "$out/docs"

cp "$root/site/index.html" "$out/index.html"
cp "$root/site/pt-BR/index.html" "$out/pt-BR/index.html"
cp "$root/site/assets/style.css" "$out/assets/style.css"
cp -r "$root/site/assets/screenshots" "$out/assets/screenshots"
cp "$root/assets/icon/icon.png" "$out/assets/icon.png"

for lang in en pt-BR; do
  mdbook build "$root/site/book/$lang" --dest-dir "$out/docs/$lang"
done

# GitHub Pages: serve files as they are (no Jekyll).
touch "$out/.nojekyll"
echo "Site built in $out"

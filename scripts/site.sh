#!/bin/bash
# Build locally with scripts/site.sh v0.6.0, then serve target/pages.
set -euo pipefail
cd "$(dirname "$0")/.."
tag=${1:?Pass a release tag}
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
out=target/pages
mkdir -p "$out/screenshots"
cp site/{dawn.webp,style.css,site.js,icon.png} assets/social-preview.png "$out/"
cp assets/screenshots/*.webp "$out/screenshots/"
sed "s/{{version}}/${tag#v}/g" site/index.html > "$out/index.html"
shift
python3 scripts/changelog.py build "$tag" "$@"
cp site/changelog.css "$out/changelog/"

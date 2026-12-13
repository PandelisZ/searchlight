#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export RUSTFLAGS="${RUSTFLAGS:---remap-path-prefix=$HOME=/build}"
cargo build --release --locked
dist=${DIST_DIR:-target/dist}
app="$dist/Searchlight.app"
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' Info.plist)
archive="Searchlight-$version-$(uname -m).zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp assets/AppIcon.icns assets/Assets.car LICENSE-GPUI "$app/Contents/Resources/"
cp Info.plist "$app/Contents/"
if [[ "$(/usr/libexec/PlistBuddy -c 'Print LSUIElement' "$app/Contents/Info.plist")" != true ]]; then
  echo "Searchlight must launch as a menu bar app (LSUIElement)" >&2
  exit 1
fi
install -m 755 target/release/searchlight "$app/Contents/MacOS/searchlight"
minimum=$(/usr/libexec/PlistBuddy -c 'Print LSMinimumSystemVersion' Info.plist)
binary_minimum=$(xcrun vtool -show-build "$app/Contents/MacOS/searchlight" | awk '/minos/ {print $2}')
if [[ "$binary_minimum" != "$minimum" ]]; then
  echo "Binary requires macOS $binary_minimum but Info.plist specifies $minimum" >&2
  exit 1
fi
identity=${SIGNING_IDENTITY:--}
options=(--force --options runtime --sign "$identity")
if [[ $identity != - ]]; then options+=(--timestamp); fi
codesign "${options[@]}" "$app"
codesign --verify --strict --verbose "$app"
cd "$dist"
ditto -c -k --norsrc --noextattr --keepParent Searchlight.app "$archive"
shasum -a 256 "$archive" > "$archive.sha256"

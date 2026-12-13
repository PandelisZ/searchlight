#!/bin/bash
# Read-only verification of a local or downloaded Searchlight release on macOS.
set -euo pipefail
tag=${1:?Pass a release tag, e.g. v0.6.0}
[[ "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 2
dir=${2:-target/dist}
version=${tag#v}
file="Searchlight-$version-arm64.zip"
key=${SEARCHLIGHT_SIGNING_KEY:-1A19696C8E36DD255436C9258F74F81E4A18C01A}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Check the expected archive itself, independent of filenames in the checksum file.
actual=$(shasum -a 256 "$dir/$file" | cut -d' ' -f1)
[[ "$(cat "$dir/$file.sha256")" == "$actual  $file" ]] || { echo 'Checksum mismatch' >&2; exit 1; }
gpg --batch --status-fd=1 --verify "$dir/$file.asc" "$dir/$file" > "$work/signature"
awk -v key="$key" '$2=="VALIDSIG" && ($3==key || $NF==key) {good=1} END {exit !good}' "$work/signature" ||
  { echo 'Unexpected OpenPGP signer' >&2; exit 1; }
ditto -x -k "$dir/$file" "$work"
app="$work/Searchlight.app"
codesign --verify --strict --verbose "$app"
plist="$app/Contents/Info.plist"
[[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$plist")" == "$version" ]]
[[ "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' "$plist")" == dev.searchlight.launcher ]]
lipo "$app/Contents/MacOS/searchlight" -verify_arch arm64
echo "Verified $file  $actual"

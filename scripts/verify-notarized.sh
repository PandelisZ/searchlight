#!/bin/bash
# Validate the exact archive delivered to users. Requires no signing credentials.
set -euo pipefail
archive=${1:?Pass the release ZIP}
version=${2:?Pass the expected version}
team=${APPLE_TEAM_ID:?Set the expected Apple team ID}
[[ "$team" =~ ^[A-Z0-9]{10}$ ]] || exit 2
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ditto -x -k "$archive" "$tmp"
app="$tmp/Searchlight.app"
[[ $(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist") == "$version" ]]
lipo "$app/Contents/MacOS/searchlight" -verify_arch arm64
codesign --verify --deep --strict --verbose --test-requirement="=anchor apple generic and identifier \"dev.searchlight.launcher\" and certificate leaf[subject.OU] = \"$team\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists" "$app"
xcrun stapler validate "$app"
spctl --assess --type execute --verbose=4 "$app"

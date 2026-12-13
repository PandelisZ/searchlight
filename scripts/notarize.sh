#!/bin/bash
# Sign locally and publish build outputs only after checking the stapled ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."
team=${APPLE_TEAM_ID:?Set APPLE_TEAM_ID to the Developer ID team}
[[ "$team" =~ ^[A-Z0-9]{10}$ && $(uname -m) == arm64 ]] || exit 2
profile=${NOTARY_PROFILE:-Searchlight}
identity=$(security find-identity -v -p codesigning |
    awk -v team="($team)" '/"Developer ID Application: / && index($0,team) { print $2 }')
if [[ ! "$identity" =~ ^[0-9A-Fa-f]{40}$ ]]; then
    echo "Expected one valid Developer ID Application identity for $team in Keychain." >&2
    exit 1
fi
version=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' Info.plist)
name="Searchlight-$version-arm64.zip"
if [[ -e "target/dist/$name.asc" ]]; then
    echo "An archive signature already exists for $version. Check the release before rebuilding." >&2
    exit 1
fi
mkdir -p target/dist
work=$(mktemp -d "$PWD/target/notarize.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
DIST_DIR="$work" SIGNING_IDENTITY="$identity" scripts/package.sh
report="$PWD/target/notary-$version.json"
xcrun notarytool submit "$work/$name" --keychain-profile "$profile" --wait --output-format json > "$report"
if [[ "$(plutil -extract status raw "$report")" != Accepted ]]; then
    echo "Apple did not accept the submission. See $report for the submission ID." >&2
    exit 1
fi
xcrun stapler staple "$work/Searchlight.app"
mkdir "$work/final"
ditto -c -k --keepParent "$work/Searchlight.app" "$work/final/$name"
scripts/verify-notarized.sh "$work/final/$name" "$version"
(cd "$work/final" && shasum -a 256 "$name" > "$name.sha256")
sparkle=$(scripts/sparkle.sh)
python3 -B scripts/appcast.py "v$version" "$work/final" --sign-with "$sparkle/bin/sign_update"
if [[ -e target/dist/Searchlight.app ]]; then
    mv target/dist/Searchlight.app "$work/previous.app"
fi
mv "$work/Searchlight.app" "$work/final/appcast.xml" "$work/final/$name" "$work/final/$name.sha256" target/dist/

#!/bin/bash
# Keep the official framework and signing tools at the same verified version.
set -euo pipefail
cd "$(dirname "$0")/.."
version=2.11.0
sha=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
dir="$PWD/target/sparkle-$version"
name="Sparkle-$version.tar.xz"
mkdir -p "$dir"
cd "$dir"
if [[ ! -f "$name" ]]; then
    file=$(mktemp ./download.XXXXXXXX)
    trap 'rm -f "$file"' EXIT
    curl --fail --silent --show-error --retry 2 --location --proto '=https' --proto-redir '=https' \
        "https://github.com/sparkle-project/Sparkle/releases/download/$version/$name" -o "$file"
    echo "$sha  $file" | shasum -a 256 -c - >&2
    mv "$file" "$name"
fi
echo "$sha  $name" | shasum -a 256 -c - >&2
tar -xf "$name" Sparkle.framework bin LICENSE
printf '%s\n' "$dir"

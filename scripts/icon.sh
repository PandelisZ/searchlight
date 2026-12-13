#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p target/AppIcon.icon/Assets target/iconcheck
cp assets/Searchlight.png target/AppIcon.icon/Assets/
cp assets/icon.json target/AppIcon.icon/
xcrun actool target/AppIcon.icon --compile target/iconcheck --platform macosx \
  --target-device mac --minimum-deployment-target 26.0 --app-icon AppIcon \
  --output-partial-info-plist target/iconcheck/partial.plist --output-format human-readable-text
cp target/iconcheck/{AppIcon.icns,Assets.car} assets/

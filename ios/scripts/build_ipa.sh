#!/usr/bin/env bash
# Produce an UNSIGNED .ipa (no Apple Developer account required).
# Installable via AltStore / Sideloadly / Xcode -> Devices after re-signing.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT/ios"

echo "== XcodeGen =="
command -v xcodegen >/dev/null 2>&1 || brew install xcodegen
xcodegen generate --spec project.yml

echo "== xcodebuild =="
rm -rf build ipa Uracle-unsigned.ipa
xcodebuild \
  -project Uracle.xcodeproj \
  -target Uracle \
  -configuration Release \
  -sdk iphoneos \
  -derivedDataPath build \
  build \
  CODE_SIGNING_ALLOWED=NO \
  CODE_SIGNING_REQUIRED=NO \
  CODE_SIGN_IDENTITY="" \
  DEVELOPMENT_TEAM=""

echo "== packaging =="
APP=""
for a in build/Build/Products/Release-iphoneos/*.app; do
  [ -d "$a" ] && APP="$a" && break
done
[ -n "$APP" ] || { echo "xcodebuild produced no .app" >&2; exit 1; }

mkdir -p ipa/Payload
cp -R "$APP" ipa/Payload/
(cd ipa && zip -qry ../Uracle-unsigned.ipa Payload)
echo "IPA -> $ROOT/ios/Uracle-unsigned.ipa"

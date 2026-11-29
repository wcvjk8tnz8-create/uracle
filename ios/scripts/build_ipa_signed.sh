#!/usr/bin/env bash
# Produce a SIGNED .ipa for real devices / TestFlight.
# Requires an Apple Developer account and a team ID.
set -euo pipefail
: "${DEVELOPMENT_TEAM:?export DEVELOPMENT_TEAM=YOUR_TEAM_ID}"
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT/ios"

command -v xcodegen >/dev/null 2>&1 || brew install xcodegen
xcodegen generate --spec project.yml

cp ExportOptions.plist.template ExportOptions.plist
/usr/libexec/PlistBuddy -c "Set :teamID $DEVELOPMENT_TEAM" ExportOptions.plist

rm -rf build out Uracle-signed.ipa
xcodebuild \
  -project Uracle.xcodeproj \
  -scheme Uracle \
  -configuration Release \
  -sdk iphoneos \
  -destination 'generic/platform=iOS' \
  -archivePath build/Uracle.xcarchive \
  DEVELOPMENT_TEAM="$DEVELOPMENT_TEAM" \
  CODE_SIGNING_ALLOWED=YES CODE_SIGNING_REQUIRED=YES \
  -quiet archive

xcodebuild -exportArchive \
  -archivePath build/Uracle.xcarchive \
  -exportOptionsPlist ExportOptions.plist \
  -exportPath out \
  -quiet

cp out/Uracle.ipa Uracle-signed.ipa
echo "Signed IPA -> $ROOT/ios/Uracle-signed.ipa"

#!/usr/bin/env bash
# Build UracleCore.xcframework for iOS device + simulator (run on macOS).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim)
for t in "${TARGETS[@]}"; do
  rustup target add "$t"
  cargo build --release --target "$t" -p uracle-ffi
done

DEV="target/aarch64-apple-ios/release/liburacle_ffi.a"
SIM="target/aarch64-apple-ios-sim/release/liburacle_ffi.a"
OUT="ios/UracleCore.xcframework"
rm -rf "$OUT"

xcodebuild -create-xcframework \
  -library "$DEV" -headers include \
  -library "$SIM" -headers include \
  -output "$OUT"

echo "Built $OUT"
echo "Next: cd ios && xcodegen generate --spec project.yml && open Uracle.xcodeproj"

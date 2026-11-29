#!/usr/bin/env bash
# Cross-compile liburacle_ffi.so for every supported Android ABI.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  for c in "${ANDROID_HOME:-}"/ndk/* "$HOME/Android/Sdk/ndk"/* /usr/local/lib/android/sdk/ndk/*; do
    [ -d "$c" ] && export ANDROID_NDK_HOME="$c" && break
  done
fi
: "${ANDROID_NDK_HOME:?NDK not found. Install via: sdkmanager \"ndk;27.0.12077973\"}"
echo "NDK: $ANDROID_NDK_HOME"

rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
command -v cargo-ndk >/dev/null 2>&1 || cargo install cargo-ndk --locked

JNI_DIR="${URACLE_JNI_DIR:-android/app/src/main/jniLibs}"
mkdir -p "$JNI_DIR"

cargo ndk \
  -t arm64-v8a -t armeabi-v7a -t x86_64 \
  -o "$JNI_DIR" \
  build --release -p uracle-ffi

echo "Built:"
for f in "$JNI_DIR"/*/liburacle_ffi.so; do echo "  $f"; done

#!/usr/bin/env bash
# Generate the Flutter Android shell (native .so files must already be built).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/flutter"

cp -R lib /tmp/uracle_dart_lib
cp pubspec.yaml /tmp/uracle_pubspec.yaml
flutter create --platforms=android --org dev.uracle --project-name uracle . >/dev/null
cp -R /tmp/uracle_dart_lib/. lib/
cp /tmp/uracle_pubspec.yaml pubspec.yaml

mkdir -p android/app/src/main/jniLibs
echo "Flutter Android shell ready; jniLibs:"
ls -R android/app/src/main/jniLibs | head -20

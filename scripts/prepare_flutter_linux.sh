#!/usr/bin/env bash
# Generate the Flutter desktop shell (UI compile check; native lib optional).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/flutter"

cp -R lib /tmp/uracle_dart_lib
cp pubspec.yaml /tmp/uracle_pubspec.yaml
flutter create --platforms=linux --org dev.uracle --project-name uracle . >/dev/null
cp -R /tmp/uracle_dart_lib/. lib/
cp /tmp/uracle_pubspec.yaml pubspec.yaml
echo "Flutter Linux shell ready"

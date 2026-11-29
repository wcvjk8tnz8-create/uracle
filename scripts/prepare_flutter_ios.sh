#!/usr/bin/env bash
# Generate the Flutter iOS shell and wire in the Rust XCFramework.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT/flutter"

# Keep our Dart sources and pubspec, let `flutter create` build the shell.
cp -R lib /tmp/uracle_dart_lib
cp pubspec.yaml /tmp/uracle_pubspec.yaml
flutter create --platforms=ios --org dev.uracle --project-name uracle . >/dev/null
cp -R /tmp/uracle_dart_lib/. lib/
cp /tmp/uracle_pubspec.yaml pubspec.yaml

# Inject the local pod + force-load so dart:ffi can find the C symbols in the
# Runner executable (DynamicLibrary.process()).
python3 - <<'PY'
from pathlib import Path
p = Path("ios/Podfile")
t = p.read_text()
needle = "target 'Runner' do\n"
assert needle in t, "Runner target block missing"
t = t.replace(needle, needle + "  pod 'UracleCore', :path => 'native'\n", 1)

# Extend the EXISTING post_install; a second one would silently replace it
# and break Flutter's own build settings hook.
pi = "post_install do |installer|\n"
assert pi in t, "post_install block missing"
inject = """  # Uracle ships as a dynamic framework; keep global symbols visible so
  # dart:ffi can resolve the C ABI exported from it.
  installer.aggregate_targets.each do |aggregate|
    proj = aggregate.user_project
    next unless proj
    proj.native_targets.each do |target|
      next unless target.name == 'Runner'
      target.build_configurations.each do |config|
        config.build_settings['IPHONEOS_DEPLOYMENT_TARGET'] = '17.0'
        config.build_settings['STRIP_STYLE'] = 'non-global'
        config.build_settings['DEPLOYMENT_POSTPROCESSING'] = 'NO'
        config.build_settings['COPY_PHASE_STRIP'] = 'NO'
      end
    end
    proj.save
  end
"""
t = t.replace(pi, pi + inject, 1)
p.write_text(t)
PY

# ---------------------------------------------------------------------------
# Bundle / application id. `flutter create --org dev.uracle --project-name
# uracle` produces `dev.uracle.uracle`; the product is `dev.uracle.app`.
APP_ID="dev.uracle.app"
python3 - "$APP_ID" <<'PYID'
import sys
from pathlib import Path
app_id = sys.argv[1]
pbx = Path("ios/Runner.xcodeproj/project.pbxproj")
if pbx.exists():
    t = pbx.read_text()
    n = t.count("dev.uracle.uracle")
    if n == 0:
        raise SystemExit("dev.uracle.uracle not found in pbxproj")
    t = t.replace("dev.uracle.uracle", app_id)
    pbx.write_text(t)
    print("iOS bundle id set to", app_id, "(", n, "occurrences )")
else:
    raise SystemExit("Runner.xcodeproj/project.pbxproj missing")
PYID

echo "Flutter iOS shell ready"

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
inject = """  # Uracle: the Rust archive is pure C symbols, so -ObjC alone is not enough.
  # -force_load the device slice into the Runner executable so that
  # dart:ffi can resolve uracle_download / uracle_progress at runtime.
  xc = Dir.glob(File.expand_path('native/UracleCore.xcframework', __dir__) + '/*/*.a')
  device = xc.find { |p| !p.include?('simulator') } || xc.first
  unless device
    raise 'UracleCore.xcframework has no static library slice'
  end
  rel = 'native/UracleCore.xcframework/' + File.basename(File.dirname(device)) + '/' + File.basename(device)
  installer.aggregate_targets.each do |aggregate|
    proj = aggregate.user_project
    next unless proj
    proj.native_targets.each do |target|
      next unless target.name == 'Runner'
      target.build_configurations.each do |config|
        raw = config.build_settings['OTHER_LDFLAGS'] || '$(inherited)'
        flags = raw.is_a?(Array) ? raw.join(' ') : raw.to_s
        flags = flags.gsub(/[\[\],]/, '')
        config.build_settings['OTHER_LDFLAGS'] =
          "#{flags} -ObjC -force_load " + '"$(PROJECT_DIR)/' + rel + '"'
        config.build_settings['IPHONEOS_DEPLOYMENT_TARGET'] = '17.0'
        # Keep exported C symbols: dart:ffi resolves them via dlsym at runtime.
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
echo "Flutter iOS shell ready"

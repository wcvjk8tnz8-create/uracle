# Flutter app (all platforms)

One Dart codebase for **iOS / iPadOS / Android / Linux / macOS / Windows**.
There is no Kotlin or Swift UI code — `dart:ffi` talks straight to the Rust
`uracle-ffi` C ABI.

```
lib/main.dart        task sheet + progress + file library
lib/player_screen.dart   video_player (native MP4 playback)
lib/uracle_ffi.dart      dart:ffi bindings + progress polling
lib/task.dart            models + Isolate runner + documents dir
```

## Why polling instead of a callback

`dart:ffi` callbacks must run on the thread that entered Dart. Rust emits
progress from Tokio worker threads, which would crash the isolate. Rust keeps
a mutex-protected `UracleProgressC` snapshot (`uracle_progress`) and the Dart
UI polls it every 200 ms. The blocking `uracle_download` runs in `Isolate.run`.

## Native library resolution

| Platform | Loading |
|---|---|
| iOS / iPadOS | `DynamicLibrary.open('UracleCore.framework/UracleCore')` — Rust static archive is force-loaded into a real dynamic framework |
| Android | `DynamicLibrary.open('liburacle_ffi.so')` from `jniLibs` |
| Linux / macOS / Windows | dynamic library next to the bundle |

## Build

```bash
# iOS (macOS + Xcode)
bash scripts/prepare_flutter_ios.sh   # needs ios/native/UracleCore.xcframework
cd flutter && flutter pub get && flutter build ipa --no-codesign

# Android (NDK + JDK 17)
URACLE_JNI_DIR=$PWD/flutter/android/app/src/main/jniLibs \
  bash scripts/build_android_libs.sh
bash scripts/prepare_flutter_android.sh
cd flutter && flutter pub get && flutter build apk --debug

# Desktop
bash scripts/prepare_flutter_linux.sh
cd flutter && flutter build linux --debug
```

`flutter create` generates the platform shells at build time, so this folder
only carries portable sources — no hand-maintained `.pbxproj` / Gradle files.

## MP4 guarantee

HLS (TS or fMP4 segments) and direct MPEG-TS links are remuxed in pure Rust
into a standard `ftyp + mdat + moov` MP4 before the file is returned. No
ffmpeg binary, no re-encoding. See `crates/uracle-core/src/remux.rs`.

Encrypted / DRM playlists, live streams and HEVC TS are refused explicitly.

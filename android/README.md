# Android (Kotlin)

A Kotlin `Activity` driving the same Rust core through JNI, with a Media3
built-in player. Progress arrives from Rust worker threads and is marshalled
onto the UI thread.

```
MainActivity.kt ──JNI──▶ liburacle_ffi.so ──▶ uracle-core
PlayerActivity.kt ──▶ Media3 ExoPlayer (MP4 / MOV / WebM / MPEG-TS)
```

## Build

```bash
export ANDROID_NDK_HOME=/path/to/sdk/ndk/27.x
bash scripts/build_android_libs.sh
cd android && ./gradlew assembleDebug
# -> app/build/outputs/apk/debug/app-debug.apk
```

## What changed (FluxDown-style)

- **New-task form**: link, editable filename, 1–32 connections, and an
  `uracle_inspect` probe that prefills the filename + detected container.
- **File library**: tap to play, long-press to delete, format + size labels.
- **Viewable output**: files land in `getExternalFilesDir(MOVIES)` with a real
  extension and are scanned into MediaStore, so system players see them too.
- **HLS**: fMP4 playlists become `.mp4`; TS playlists become `.ts`, which
  Media3's `TsExtractor` plays natively.

`minSdk 26`, `targetSdk 35`, JDK 17, Gradle 8.9, AGP 8.7.3, Kotlin 2.0.21,
Media3 1.5.1. The APK is debug-signed; add a release signing config for
distribution.

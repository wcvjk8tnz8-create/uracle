# Android (Kotlin)

A Kotlin `Activity` (no Jetpack / Compose dependencies) driving the same Rust
core through JNI. Progress arrives from Rust worker threads and is marshalled
with `runOnUiThread`.

```
MainActivity.kt  ──JNI──▶  liburacle_ffi.so  ──▶  uracle-core
```

## Build

```bash
# 1. native libs (Android NDK + cargo-ndk required)
export ANDROID_NDK_HOME=/path/to/sdk/ndk/27.x
bash scripts/build_android_libs.sh

# 2. APK
cd android
./gradlew assembleDebug
# -> app/build/outputs/apk/debug/app-debug.apk
```

CI does both on `ubuntu-latest` and uploads `uracle-android-apk`.

`liburacle_ffi.so` is produced for `arm64-v8a`, `armeabi-v7a` and `x86_64`.
`reqwest` uses bundled `webpki-roots`, so no system CA store is needed on Android.

## Notes

- `android:usesCleartextTraffic="true"` allows plain-HTTP direct links.
- Files land in `getExternalFilesDir(DIRECTORY_DOWNLOADS)` — no storage permission needed.
- `minSdk 26`, `targetSdk 35`, JDK 17, Gradle 8.9, AGP 8.7.3, Kotlin 2.0.21.
- The APK is **debug-signed** (auto-generated debug keystore). For Play / distribution,
  add a release signing config and `./gradlew assembleRelease`.

# Uracle

A fast, cross-platform downloader: **one Rust core, one Flutter UI**.
Every video download lands as a **standard MP4**.

```
  Flutter (iOS/iPadOS/Android/desktop)   uracle-cli (desktop)
        │ dart:ffi (no platform channels)      │
        └──────────────┬──────────────────────┘
                       ▼
        uracle-ffi  (C ABI + JNI + progress snapshot)
                       ▼
        uracle-core (tokio + reqwest + pure-Rust MP4 remux)
```

## MP4, always

Earlier versions just concatenated HLS segments: MPEG-TS segments produced a
`.ts` (unplayable by AVFoundation) and fMP4 produced a fragmented MP4 that
many players rejected. Now `uracle-core/src/remux.rs` lifts H.264 + AAC out of
those containers and writes a real single-file MP4 with `ftyp/mdat/moov` and
a complete `stbl` (`stts/stss/stsc/stsz/stco`):

| Input | Output |
|---|---|
| HLS with MPEG-TS segments | `.mp4` (H.264 + AAC remuxed) |
| HLS with `#EXT-X-MAP` fMP4 segments | `.mp4` (moof samples rewritten, `mvex` dropped) |
| Direct `video/mp2t` link | `.mp4` |
| Direct MP4 / MOV / WebM link | unchanged, with a real extension |

No ffmpeg, no re-encoding, no new crate dependencies. Encrypted/DRM, live
playlists and HEVC TS return explicit errors instead of a broken file.

Verified by CI unit tests: the muxer emits `ftyp/moov/mdat/avc1/stco`, and a
synthetic MPEG-TS is demuxed into a playable MP4.

## Why it is fast

- Up to 32 parallel HTTP `Range` segments; parallel HLS segment fetch.
- Resumable `.partN` files; `rustls-tls` with bundled roots.
- Fat LTO, single codegen unit, stripped symbols.
- No DRM / auth bypass / site scraping → small and store-friendly.

## The Flutter app

`flutter/` is a single Dart codebase for iOS/iPadOS, Android and desktop:
new-task sheet with link probing, 1–32 connections, task queue with
live progress, file library with format labels, and a `video_player` preview.

`dart:ffi` binds directly to the Rust C ABI — **no Kotlin or Swift UI code**.
Rust keeps a mutex-protected progress snapshot that Dart polls (ffi callbacks
cannot be invoked from Tokio worker threads). The blocking download runs in
`Isolate.run`.

## Artifacts

CI builds on every push to `main`:

| Artifact | What |
|---|---|
| `uracle-ios-unsigned-ipa` | Flutter iOS/iPadOS IPA (unsigned) |
| `uracle-android-apk` | Flutter Android debug APK |
| `uracle-cli-*` | Rust CLI for Ubuntu / macOS / Windows |

Artifacts sit at the bottom of each Actions run. The `binaries` branch carries
permanent direct links:
[IPA](https://raw.githubusercontent.com/wcvjk8tnz8-create/uracle/binaries/dist/Uracle-unsigned.ipa) ·
[APK](https://raw.githubusercontent.com/wcvjk8tnz8-create/uracle/binaries/dist/uracle-android-debug.apk)

The iOS IPA is unsigned: re-sign with AltStore / Sideloadly / a Developer
account before installing on a real device. The APK is debug-signed.

## Build locally

```bash
cargo build --release -p uracle-cli
./target/release/uracle "https://example.com/v.m3u8" -o v.mp4 -t 16

# see flutter/README.md for iOS / Android / desktop builds
```

## Layout

| Path | What |
|---|---|
| `crates/uracle-core` | engine, HLS, format probe, **MP4 remux** |
| `crates/uracle-ffi` | C ABI + JNI + `uracle_progress` snapshot |
| `crates/uracle-cli` | desktop CLI |
| `flutter/` | one Dart app for all platforms |
| `scripts/` | XCFramework / .so / Flutter shell builders |
| `include/` | `uracle.h` |

`ios/`, `android/` and the desktop CLI are retained as legacy/native
reference; the shipped mobile apps are Flutter.

## Publishing

```bash
export GITHUB_TOKEN="<freshly rotated token>"
bash scripts/publish.sh
```

## License

MIT for the code. Artwork excluded — see [NOTICE.md](NOTICE.md).

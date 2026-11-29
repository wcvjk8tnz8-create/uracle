# Uracle

A fast, cross-platform downloader: one Rust core, thin native shells.
The mobile UI borrows the parts of FluxDown that matter most: an editable
**new-task sheet**, a **task queue with progress**, a **file library with
built-in preview**, and **automatic container detection**.

```
                 ┌──────────────────────┐
  SwiftUI (iOS)  │  uracle-core (Rust)  │  CLI (desktop)
  Kotlin (And.)  │  tokio + reqwest     │
  C ABI / JNI    └──────────────────────┘
```

## Why it is fast

- **Parallel ranged requests** — up to 32 HTTP `Range` segments per file.
- **Parallel HLS segments** — VOD `.m3u8` chunks fetched concurrently.
- **Resumable** — completed `.partN` files are reused on retry.
- **Zero OpenSSL** — `rustls-tls` + bundled roots on iOS and Android.
- Fat LTO, single codegen unit, stripped symbols in `release`.

No site extractors, no DRM, no auth bypass → small, auditable, store-friendly.
See [NOTICE.md](NOTICE.md).

## Formats — the important part

Previously a URL like `/video?id=123` produced a file literally called
`video`, so the OS could not identify it and no player would open it. Now:

1. `uracle-core::format` probes `Content-Type` / `Content-Disposition`
   (HEAD, falling back to a 1-byte ranged GET) **before** writing.
2. The saved file always gets a real extension matching the bytes:
   `.mp4 .mov .m4v .webm .mkv .ts .mp3 .m4a .aac .3gp`.
3. HLS output is named after the **actual segment container**:
   - `#EXT-X-MAP` / `.m4s` → `init.mp4` + fragments concatenated → **`.mp4`**
     (fragmented MP4 plays natively in AVPlayer, no transcoding).
   - MPEG-TS segments → **`.ts`** (MPEG-TS, not "no format").
4. The CLI optionally remuxes `.ts` → `.mp4` with a local `ffmpeg`
   (`-c copy -movflags +faststart`), like FluxDown's managed components.
   `--no-remux` keeps the TS.
5. `uracle_inspect` returns the suggested filename + format so both apps
   prefill the new-task form.

| Container | iOS in-app | Android in-app |
|---|---|---|
| MP4 / MOV / M4V | AVPlayer ✅ | Media3 ✅ |
| MPEG-TS (`.ts`) | AVFoundation cannot play TS → share to VLC | Media3 TsExtractor ✅ |
| WebM / MKV | share | Media3 ✅ |

## Built-in preview

- **iOS**: tap a file → `VideoPlayer` (AVKit); TS files open a share sheet so
  VLC / another player can take them. Swipe to share or delete.
- **Android**: tap a file → Media3 ExoPlayer; long-press to delete. Files are
  written to `getExternalFilesDir(MOVIES)` and scanned into MediaStore so the
  system gallery / players see them too.

## Platform matrix

| Platform | Shell | CI artifact |
|---|---|---|
| macOS / Windows / Linux | `uracle` CLI | `uracle-cli-*` |
| iOS / iPadOS 17+ | SwiftUI + XCFramework | `uracle-ios-unsigned-ipa` |
| iOS static libs | — | `uracle-ios-xcframework` |
| Android 8+ | Kotlin + JNI | `uracle-android-apk` |

**Artifacts are at the bottom of each Actions run page.** CI also force-pushes
the IPA + APK to the `binaries` branch for permanent direct links.

## Quick start

```bash
# desktop
cargo build --release -p uracle-cli
./target/release/uracle "https://example.com/v.mp4" -o v.mp4 -t 16

# iOS / iPadOS  (macOS + Xcode)
bash ios/scripts/build_xcframework.sh
bash ios/scripts/build_ipa.sh

# Android  (NDK + JDK 17)
bash scripts/build_android_libs.sh
cd android && ./gradlew assembleDebug
```

The IPA is unsigned (re-sign with AltStore / Sideloadly / a Developer account);
the APK is debug-signed and installs via `adb install`.

## Layout

| Path | What |
|---|---|
| `crates/uracle-core` | engine, HLS, `format` detection, errors |
| `crates/uracle-ffi` | C ABI + JNI → staticlib / XCFramework / `.so` |
| `crates/uracle-cli` | desktop CLI with optional ffmpeg remux |
| `include/` | `uracle.h` + optional module map |
| `ios/` | XcodeGen spec, SwiftUI sources, icon set, IPA scripts |
| `android/` | Gradle (Kotlin DSL) + Kotlin Activity + Media3 player |

## Known limits

- Encrypted / DRM playlists and live streams are refused explicitly.
- iOS AVFoundation cannot play MPEG-TS; `.ts` files are clearly labelled and
  handed to another app. No ffmpeg binary is bundled on mobile.
- Cancellation is cooperative per chunk.
- Browser sniffing, BitTorrent / eD2K / DASH and RSS automation (FluxDown
  features) are intentionally out of scope — this stays a transport tool.
- The scaffolding sandbox has no Rust toolchain; CI verifies all five
  desktop/mobile targets.

## Publishing

```bash
export GITHUB_TOKEN="<freshly rotated token>"
bash scripts/publish.sh
```

## License

MIT for the code. Artwork is excluded — see [NOTICE.md](NOTICE.md).

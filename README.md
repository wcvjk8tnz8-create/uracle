# Uracle

A fast, cross-platform downloader: one Rust core, thin native shells.

```
                 ┌──────────────────────┐
  SwiftUI (iOS)  │  uracle-core (Rust)  │  CLI (desktop)
  Kotlin (And.)  │  tokio + reqwest     │
  C ABI / JNI    └──────────────────────┘
```

## Why it is fast

- **Parallel ranged requests** — up to 32 HTTP `Range` segments per file.
- **Parallel HLS segments** — VOD `.m3u8` chunks fetched concurrently, then
  concatenated in order (master playlist → highest bandwidth variant).
- **Resumable** — completed `.partN` files are reused on retry.
- **Zero OpenSSL** — `rustls-tls` + bundled roots, so the same code cross-compiles
  to iOS and Android without a native TLS toolchain.
- `release` profile: fat LTO, single codegen unit, stripped symbols.

No site extractors, no DRM, no auth bypass → small, auditable, store-friendly.
See [NOTICE.md](NOTICE.md).

## Platform matrix

| Platform | Shell | CI artifact |
|---|---|---|
| macOS / Windows / Linux | `uracle` CLI | `uracle-cli-*` |
| iOS / iPadOS 17+ | SwiftUI + XCFramework | `uracle-ios-unsigned-ipa` |
| iOS static libs | — | `uracle-ios-xcframework` |
| Android 8+ | Kotlin + JNI | `uracle-android-apk` |

**Artifacts are at the bottom of each Actions run page.**

## Quick start

```bash
# desktop
cargo build --release -p uracle-cli
./target/release/uracle "https://example.com/v.mp4" -o v.mp4 -t 16

# iOS / iPadOS  (macOS + Xcode)
bash ios/scripts/build_xcframework.sh
bash ios/scripts/build_ipa.sh          # -> ios/Uracle-unsigned.ipa

# Android  (NDK + JDK 17)
bash scripts/build_android_libs.sh
cd android && ./gradlew assembleDebug
```

The IPA is **unsigned**: re-sign with AltStore / Sideloadly / a Developer account
before installing on a real iPhone or iPad. Details in [ios/README.md](ios/README.md).
The APK is debug-signed and installs directly via `adb install`.

## Layout

| Path | What |
|---|---|
| `crates/uracle-core` | engine, HLS, errors, progress |
| `crates/uracle-ffi` | C ABI + JNI → staticlib / XCFramework / `.so` |
| `crates/uracle-cli` | desktop CLI |
| `include/` | `uracle.h` + module map for Swift |
| `ios/` | XcodeGen spec, SwiftUI sources, icon set, IPA scripts |
| `android/` | Gradle (Kotlin DSL) + Kotlin Activity |

## Library API

```rust
use uracle_core::{download, DownloadOptions};

let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
download("https://example.com/v.mp4", std::path::Path::new("v.mp4"),
         &DownloadOptions::default(), cancel, |p| eprintln!("{:?}", p)).await?;
```

## Known limits

- fMP4/CMAF HLS playlists concatenate into a TS-ish file; remux with
  `ffmpeg -i out.ts -c copy out.mp4`.
- Encrypted playlists (`#EXT-X-KEY`) and live playlists return explicit errors.
- Cancellation is cooperative per chunk.
- iOS: unsigned IPA needs re-signing; Android: debug-signed APK.
- The local scaffolding sandbox had no Rust toolchain, so compilation is verified
  by CI on five desktop/mobile targets instead.

## Publishing

```bash
export GITHUB_TOKEN="<freshly rotated token>"
bash scripts/publish.sh
```

Credentials are read from the environment only; none are written into the tree.

## License

MIT for the code. Artwork is excluded — see [NOTICE.md](NOTICE.md).

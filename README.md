# Uracle

A fast, cross-platform downloader: one Rust core, thin native shells.

```
                 ┌──────────────────────┐
  SwiftUI (iOS)  │  uracle-core (Rust)  │  CLI (desktop)
  C ABI / XCFW   │  tokio + reqwest     │
                 └──────────────────────┘
```

## Why it is fast

- **Parallel ranged requests** — up to 32 HTTP `Range` segments per file,
  each with its own connection from a pooled `reqwest` client.
- **Parallel HLS segments** — VOD `.m3u8` chunks fetched concurrently, then
  concatenated in order (master playlist → highest bandwidth variant).
- **Resumable** — completed `.partN` files are reused on retry.
- **Zero OpenSSL** — `rustls-tls`, so the same static library cross-compiles
  to iOS/Android without a native TLS toolchain.
- `release` profile: fat LTO, single codegen unit, stripped symbols.

No site extractors, no DRM, no auth bypass → small, auditable, store-friendly.
See [NOTICE.md](NOTICE.md).

## Platform matrix

| Platform | Shell | Status |
|---|---|---|
| macOS / Windows / Linux | `uracle` CLI | Ready |
| iOS / iPadOS 17+ | SwiftUI + XCFramework | Ready (universal `1,2`) |
| Android | JNI + Kotlin | C ABI ready, wrapper TODO |

## Quick start (desktop)

```bash
rustup target add x86_64-unknown-linux-gnu   # or your host triple
cargo build --release -p uracle-cli
./target/release/uracle "https://example.com/v.mp4" -o v.mp4 -t 16
```

## iOS / iPadOS

See [ios/README.md](ios/README.md). In short:

```bash
bash ios/scripts/build_xcframework.sh
cd ios && xcodegen generate --spec project.yml && open Uracle.xcodeproj
```

`ios/project.yml` sets `TARGETED_DEVICE_FAMILY = "1,2"`, so the same build runs
on iPhone and iPad with `NavigationSplitView` adapting to the wide layout.

## Layout

| Path | What |
|---|---|
| `crates/uracle-core` | engine, HLS, errors, progress |
| `crates/uracle-ffi` | C ABI → staticlib / XCFramework |
| `crates/uracle-cli` | desktop CLI |
| `include/` | `uracle.h` + module map for Swift |
| `ios/` | XcodeGen spec + SwiftUI sources + icon set |
| `assets/` | App icon (placeholder, see NOTICE.md) |

## Library API

```rust
use uracle_core::{download, DownloadOptions};

let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
download("https://example.com/v.mp4", std::path::Path::new("v.mp4"),
         &DownloadOptions::default(), cancel, |p| eprintln!("{:?}", p)).await?;
```

## Known limits

- fMP4/CMAF HLS playlists concatenate into a TS-ish file; remux with
  `ffmpeg -i out.ts -c copy out.mp4` (or add a remux step).
- Encrypted playlists (`#EXT-X-KEY`) and live playlists return explicit errors.
- Cancellation is cooperative per chunk: `uracle_request_cancel()` flips the
  active download's flag, which the engine polls on every received chunk.
- The sandbox used to scaffold this repo had **no Rust toolchain and no crates.io
  access**, so `cargo check` was not executed here. Run it once on a networked
  machine; CI (`.github/workflows/ci.yml`) does this on three desktop hosts plus
  the two iOS targets.

## Publishing

```bash
export GITHUB_TOKEN="<freshly rotated token>"
bash scripts/publish.sh
# REPO=wcvjk8tnz8-create/uracle by default
```

Credentials are read from the environment only; none are written into the tree.

## License

MIT for the code. Artwork is excluded — see [NOTICE.md](NOTICE.md).

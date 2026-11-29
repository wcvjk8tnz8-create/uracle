# iOS / iPadOS shell

`TARGETED_DEVICE_FAMILY = 1,2` → universal binary, runs natively on iPhone and iPad
(including Split View / Stage Manager). Deployment target: iOS/iPadOS 17.0+.

```bash
brew install xcodegen
cd uracle
bash ios/scripts/build_xcframework.sh    # needs macOS + Xcode + rustup iOS targets
cd ios && xcodegen generate --spec project.yml
open Uracle.xcodeproj                     # select any iOS device / iPad simulator
```

The Swift sources live in `ios/Uracle/`. `UracleBridge.swift` wraps the synchronous
C ABI in `async/await` and marshals progress onto the main queue.

App Store note: Apple reviews downloader apps strictly. Ship only generic
direct-link / self-hosted VOD support, keep the in-app compliance notice, and do not
bundle site-specific bypass logic. Encrypted / DRM streams are refused by the core.

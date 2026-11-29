# iOS / iPadOS shell

`TARGETED_DEVICE_FAMILY = 1,2` → universal binary, runs natively on iPhone and iPad
(including Split View / Stage Manager). Deployment target: iOS/iPadOS 17.0+.

## Get the IPA

```bash
brew install xcodegen
cd uracle
bash ios/scripts/build_xcframework.sh    # needs macOS + Xcode + rustup iOS targets
bash ios/scripts/build_ipa.sh            # -> ios/Uracle-unsigned.ipa
cd ios && xcodegen generate --spec project.yml
open Uracle.xcodeproj
```

CI builds `Uracle-unsigned.ipa` on `macos-15` and attaches it as the
`uracle-ios-unsigned-ipa` artifact.

### About the unsigned IPA

`build_ipa.sh` passes `CODE_SIGNING_ALLOWED=NO`, so the bundle has **no
signature and no provisioning profile**. iOS will refuse a plain install. To put
it on a device:

- open it with [AltStore](https://altstore.io) / [Sideloadly](https://sideloadly.io) (free Apple ID re-sign), or
- `codesign -f -s "Apple Development: you@mail.com" --entitlements ent.plist Payload/Uracle.app` then re-zip, or
- use `build_ipa_signed.sh` with a paid Developer account:
  ```bash
  export DEVELOPMENT_TEAM=ABCDE12345
  bash ios/scripts/build_ipa_signed.sh    # -> Uracle-signed.ipa
  ```
  Edit `ExportOptions.plist.template` for `ad-hoc` / `app-store` distribution.

## Layout

- `ios/Uracle/` — SwiftUI sources (`ContentView`, `UracleBridge`, `UracleApp`)
- `Uracle-Bridging-Header.h` exposes `include/uracle.h` to Swift
- `Assets.xcassets/AppIcon.appiconset` — full iPhone + iPad icon set
- `UracleCore.xcframework` is generated, generated files are gitignored

App Store note: Apple reviews downloader apps strictly. Ship only generic
direct-link / self-hosted VOD support, keep the in-app compliance notice, and do not
bundle site-specific bypass logic. Encrypted / DRM streams are refused by the core.

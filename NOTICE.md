# Scope & compliance

Uracle is a **transport tool**. It downloads:

- public direct HTTP(S) media files (MP4, WebM, MOV, ...), and
- VOD HLS playlists (`.m3u8`) made of unencrypted MPEG-TS segments.

It deliberately does **not**:

- decrypt AES-128 / Widevine / FairPlay / PlayReady or any DRM,
- bypass authentication, paywalls, geo-blocks or rate limits,
- scrape or embed site-specific extractors for third-party platforms,
- support live streams.

You are responsible for having the right to save the content you download.
App Store reviewers apply extra scrutiny to downloader apps; ship the generic
feature set only and keep this notice reachable from the app UI.

## Artwork

`assets/AppIcon-1024.png` is derived from the user-supplied illustration
(visible `@Atari` credit). It is a **placeholder**. Obtain the illustrator's
permission before any public release, distribution or App Store submission,
or replace it with original artwork. The icon files are not covered by the
code license.

## Credentials

No tokens are stored in this repository. If a GitHub token has appeared in a
chat, log, screenshot or clipboard, revoke it at
https://github.com/settings/tokens and issue a new one before publishing.

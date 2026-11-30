//! Best-effort YouTube **page** link resolution.
//!
//! A link like `https://youtu.be/XFW3S_Rf0NQ` is an HTML page, not a media
//! file. Downloading it verbatim produces ~1.5 MB of HTML, which the content
//! sniffer correctly labels `text` — and the UI shows a `.txt` "video".
//!
//! This module reads the public `ytInitialPlayerResponse` embedded in the
//! watch page and picks a **directly downloadable** media URL:
//!   * a progressive MP4 format (video + audio in one file) — preferred
//!   * the HLS manifest as a fallback (may be video-only)
//!
//! Deliberately NOT supported: signature-cipher URLs (needs a JS engine),
//! DRM/encrypted streams, login/age/region-gated playback, separate DASH
//! audio+video merging. Those return an explicit error instead of a broken
//! file. No auth bypass, no scraping of private content.

use crate::error::{Error, Result};
use crate::DownloadOptions;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_LANGUAGE, CONTENT_TYPE, COOKIE, USER_AGENT,
};
use std::time::Duration;
use url::Url;

const BROWSER_UA: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ",
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
);
/// Public, long-lived key used by the YouTube web/mobile clients themselves.
/// It is not a credential and grants no private access.
const PLAYER_API_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";
const ANDROID_CLIENT_VERSION: &str = "19.09.37";

#[derive(Debug, Clone)]
pub struct Resolved {
    /// Real media URL (googlevideo.com / manifest.googlevideo.com).
    pub media_url: String,
    /// Video title, used to build a friendly filename.
    pub title: String,
    /// True when media_url is an HLS manifest.
    pub is_hls: bool,
    /// Human-readable note for the UI (e.g. audio may be missing).
    pub note: Option<String>,
}

fn yt_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com"
            | "youtu.be"
            | "www.youtu.be"
    )
}

/// Is this a YouTube *watch page* link (rather than an already-resolved
/// googlevideo.com media URL)?
pub fn is_youtube_page(url: &str) -> bool {
    let Ok(u) = Url::parse(url) else { return false };
    let Some(host) = u.host_str() else { return false };
    if !yt_host(host) { return false; }
    // googlevideo.com is a CDN, not a page — those are already direct links.
    let p = u.path();
    host.contains("youtu.be") || p.starts_with("/watch") || p.starts_with("/shorts/")
        || p.starts_with("/embed/") || p.starts_with("/live/") || p.starts_with("/v/")
        || p.starts_with("/playlist")
}

fn video_id(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    if host.contains("youtu.be") {
        return u.path_segments()
            .and_then(|s| s.filter(|x| !x.is_empty()).next())
            .map(|s| s.to_string());
    }
    for (k, v) in u.query_pairs() {
        if k.as_ref() == "v" && !v.is_empty() { return Some(v.into_owned()); }
    }
    let segs: Vec<&str> = u.path_segments()
        .map(|s| s.filter(|x| !x.is_empty()).collect())
        .unwrap_or_default();
    for prefix in ["shorts", "embed", "live", "v"] {
        if segs.first() == Some(&prefix) && segs.len() > 1 {
            return Some(segs[1].to_string());
        }
    }
    None
}

fn build_page_client(opts: &DownloadOptions) -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    for (k, v) in &opts.headers {
        headers.insert(
            HeaderName::from_bytes(k.as_bytes())?,
            HeaderValue::from_str(v)?,
        );
    }
    if !headers.contains_key(USER_AGENT) {
        headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
    }
    if !headers.contains_key(ACCEPT_LANGUAGE) {
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    }
    if !headers.contains_key(COOKIE) {
        // Skip the EU consent interstitial, which otherwise hides the player
        // response entirely.
        headers.insert(COOKIE, HeaderValue::from_static("CONSENT=YES+cb.20210328-17-p0.en+FX+111"));
    }
    Ok(reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(opts.timeout_secs.max(20)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()?)
}

/// Find the `ytInitialPlayerResponse = {...}` JSON object in a watch page.
/// Handles braces inside JSON strings and escaped quotes.
fn extract_player_response(html: &str) -> Option<serde_json::Value> {
    const KEY: &str = "ytInitialPlayerResponse";
    let mut from = 0usize;
    while let Some(pos) = html[from..].find(KEY) {
        let abs = from + pos + KEY.len();
        from = abs;
        let rest = &html[abs..];
        let Some(rel) = rest.find('{') else { continue };
        let start = abs + rel;
        let b = html.as_bytes();
        let mut depth = 0i32;
        let mut in_str = false;
        let mut esc = false;
        let mut i = start;
        while i < b.len() {
            let c = b[i];
            if in_str {
                if esc { esc = false; }
                else if c == b'\\' { esc = true; }
                else if c == b'"' { in_str = false; }
            } else {
                match c {
                    b'"' => in_str = true,
                    b'{' => depth += 1,
                    b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&html[start..=i]) {
                                if v.get("streamingData").is_some() || v.get("playabilityStatus").is_some() {
                                    return Some(v);
                                }
                            }
                            break;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
    }
    None
}

fn quality_of(f: &serde_json::Value) -> u64 {
    let h = f.get("height").and_then(|v| v.as_u64()).unwrap_or(0);
    let w = f.get("width").and_then(|v| v.as_u64()).unwrap_or(0);
    let br = f.get("bitrate").and_then(|v| v.as_u64()).unwrap_or(0);
    h.saturating_mul(w).saturating_add(br)
}

fn has_audio(f: &serde_json::Value) -> bool {
    f.get("mimeType")
        .and_then(|v| v.as_str())
        .map(|m| {
            let m = m.to_ascii_lowercase();
            m.contains("mp4a") || m.contains("audio") || m.contains("opus")
        })
        .unwrap_or(false)
}

/// Ask the public `youtubei/v1/player` endpoint with the ANDROID client.
/// Unlike the watch page, this normally returns plain `url` fields (no
/// signatureCipher JS challenge) and is not blocked by the consent cookie.
async fn player_api(client: &reqwest::Client, id: &str) -> Option<serde_json::Value> {
    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/player?key={}&prettyPrint=false",
        PLAYER_API_KEY
    );
    let body = serde_json::json!({
        "videoId": id,
        "context": {
            "client": {
                "clientName": "ANDROID",
                "clientVersion": ANDROID_CLIENT_VERSION,
                "androidSdkVersion": 30,
                "hl": "en",
                "gl": "US"
            }
        },
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let resp = client
        .post(&endpoint)
        .header(CONTENT_TYPE, "application/json")
        .header("X-Youtube-Client-Name", "3")
        .header("X-Youtube-Client-Version", ANDROID_CLIENT_VERSION)
        .json(&body)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() { return None; }
    let text = resp.text().await.ok()?;
    let v = serde_json::from_str::<serde_json::Value>(&text).ok()?;
    if v.get("streamingData").is_some() { Some(v) } else { None }
}

/// Watch page fallback: parse the embedded `ytInitialPlayerResponse`.
async fn player_page(client: &reqwest::Client, id: &str) -> Option<serde_json::Value> {
    let page_url = format!("https://www.youtube.com/watch?v={}&hl=en&gl=US", id);
    let html = client.get(&page_url).send().await.ok()?.text().await.ok()?;
    extract_player_response(&html)
}

/// Pick a directly downloadable media URL from a player response.
fn pick_media(pr: &serde_json::Value, title: String) -> Result<Resolved> {
    let status = pr
        .pointer("/playabilityStatus/status")
        .and_then(|v| v.as_str())
        .unwrap_or("UNKNOWN");
    if status != "OK" {
        let reason = pr
            .pointer("/playabilityStatus/reason")
            .and_then(|v| v.as_str())
            .unwrap_or(status);
        return Err(Error::Unsupported(format!(
            "YouTube 拒绝播放：{}（登录 / 年龄 / 地区限制不做鉴权绕过）",
            reason
        )));
    }

    let formats = pr
        .pointer("/streamingData/formats")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // Prefer a progressive MP4 that already contains audio; highest quality.
    let mut best: Option<(&serde_json::Value, u64)> = None;
    let mut saw_cipher = false;
    for f in &formats {
        let Some(_u) = f.get("url").and_then(|v| v.as_str()) else {
            if f.get("signatureCipher").is_some() || f.get("cipher").is_some() {
                saw_cipher = true;
            }
            continue;
        };
        let mime = f.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
        if !mime.to_ascii_lowercase().contains("video/mp4") || !has_audio(f) {
            continue;
        }
        let q = quality_of(f);
        if best.as_ref().map(|(_, bq)| q > *bq).unwrap_or(true) {
            best = Some((f, q));
        }
    }
    if let Some((f, _)) = best {
        let media = f.get("url").and_then(|v| v.as_str()).unwrap().to_string();
        let label = f.get("qualityLabel").and_then(|v| v.as_str()).unwrap_or("MP4");
        return Ok(Resolved {
            media_url: media,
            title,
            is_hls: false,
            note: Some(format!(
                "YouTube 页面已解析出真实媒体地址（{}，含音轨）",
                label
            )),
        });
    }

    // Fallback: HLS manifest, usually adaptive (video + separate audio group).
    if let Some(m) = pr
        .pointer("/streamingData/hlsManifestUrl")
        .and_then(|v| v.as_str())
    {
        return Ok(Resolved {
            media_url: m.to_string(),
            title,
            is_hls: true,
            note: Some(concat!(
                "YouTube 页面已解析出 HLS 地址；该串流可能只有视频轨、无独立音轨"
            )
            .to_string()),
        });
    }

    if saw_cipher {
        return Err(Error::Unsupported(concat!(
            "该视频的媒体地址需要签名解密（signatureCipher），本工具不含 JS 引擎，",
            "暂不处理。请导出真实直链后粘贴，或使用 yt-dlp 等工具。"
        )
        .to_string()));
    }
    Err(Error::Unsupported(concat!(
        "YouTube 未返回可直接下载的媒体地址（仅分离音视频轨 / DASH）。",
        "本工具不合并分离音轨，请导出直链后重试。"
    )
    .to_string()))
}

/// Resolve a YouTube page to a directly downloadable media URL.
pub async fn resolve(opts: &DownloadOptions, url: &str) -> Result<Resolved> {
    let id = video_id(url)
        .ok_or_else(|| Error::Unsupported("无法从 YouTube 链接解析出视频 ID".into()))?;
    // A YouTube video id only contains [A-Za-z0-9_-], safe to embed directly.
    let client = build_page_client(opts)?;

    // Try the player API first (plain URLs, no consent page), then the watch
    // page as a fallback. Both are public, unauthenticated endpoints.
    let pr = match player_api(&client, &id).await {
        Some(v) => v,
        None => player_page(&client, &id).await.ok_or_else(|| {
            Error::Unsupported(concat!(
                "YouTube 未返回播放信息（可能被限流、需要同意 Cookie 或需要登录）。",
                "请改贴 googlevideo.com 的真实媒体直链，或用支持签名解密的工具导出直链。"
            )
            .to_string())
        })?,
    };

    let title = pr
        .pointer("/videoDetails/title")
        .and_then(|v| v.as_str())
        .unwrap_or(&id)
        .to_string();
    pick_media(&pr, title)
}

/// If `url` is a YouTube page, resolve it; otherwise pass it through untouched.
pub async fn maybe_resolve(
    opts: &DownloadOptions,
    url: &str,
) -> Result<(String, Option<Resolved>)> {
    if !is_youtube_page(url) {
        return Ok((url.to_string(), None));
    }
    let r = resolve(opts, url).await?;
    Ok((r.media_url.clone(), Some(r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(extra: &str) -> String {
        format!(
            r#"<html><head><script>var ytcfg = {{}}; ytInitialPlayerResponse = {{
  "playabilityStatus": {{"status": "OK"}},
  "videoDetails": {{"title": "Test: a {{braced}} video / & more"}},
  "streamingData": {{"formats": [{extra}], "hlsManifestUrl": "https://manifest.googlevideo.com/x.m3u8"}}
}};</script></head><body>hi</body></html>"#
        )
    }

    #[test]
    fn detects_youtube_pages_not_cdn() {
        assert!(is_youtube_page("https://youtu.be/XFW3S_Rf0NQ"));
        assert!(is_youtube_page("https://www.youtube.com/watch?v=XFW3S_Rf0NQ"));
        assert!(is_youtube_page("https://youtube.com/shorts/XFW3S_Rf0NQ"));
        assert!(is_youtube_page("https://m.youtube.com/embed/XFW3S_Rf0NQ"));
        assert!(!is_youtube_page("https://rr1.googlevideo.com/videoplayback?x=1"));
        assert!(!is_youtube_page("https://example.com/v.mp4"));
    }

    #[test]
    fn extracts_video_id() {
        assert_eq!(video_id("https://youtu.be/XFW3S_Rf0NQ").as_deref(), Some("XFW3S_Rf0NQ"));
        assert_eq!(video_id("https://youtube.com/watch?v=XFW3S_Rf0NQ&t=5").as_deref(), Some("XFW3S_Rf0NQ"));
        assert_eq!(video_id("https://youtube.com/shorts/XFW3S_Rf0NQ").as_deref(), Some("XFW3S_Rf0NQ"));
    }

    #[test]
    fn extracts_player_json_with_braces_in_strings() {
        let html = page(r#"{"itag":18,"mimeType":"video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"","url":"https://rr.googlevideo.com/a","qualityLabel":"360p","height":360,"width":640,"bitrate":500000}"#);
        let v = extract_player_response(&html).expect("player response");
        assert_eq!(v.pointer("/videoDetails/title").and_then(|x| x.as_str()),
                   Some("Test: a {braced} video / & more"));
        assert_eq!(v.pointer("/streamingData/formats/0/itag").and_then(|x| x.as_u64()), Some(18));
    }

    #[test]
    fn pick_media_selects_highest_progressive_with_audio() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus": {"status":"OK"},
          "videoDetails": {"title":"Demo"},
          "streamingData": {"formats":[
            {"itag":18,"mimeType":"video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"","url":"https://rr.googlevideo.com/a","qualityLabel":"360p","height":360,"width":640,"bitrate":500000},
            {"itag":22,"mimeType":"video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"","url":"https://rr.googlevideo.com/b","qualityLabel":"720p","height":720,"width":1280,"bitrate":2000000},
            {"itag":137,"mimeType":"video/mp4; codecs=\"avc1.640028\"","url":"https://rr.googlevideo.com/c","qualityLabel":"1080p","height":1080,"width":1920,"bitrate":4000000}
          ]}
        }"#).unwrap();
        let r = pick_media(&pr, "Demo".into()).unwrap();
        assert_eq!(r.media_url, "https://rr.googlevideo.com/b");
        assert!(!r.is_hls);
        assert_eq!(r.title, "Demo");
    }

    #[test]
    fn pick_media_rejects_gated_and_cipher_only() {
        let gated: serde_json::Value = serde_json::from_str(
            r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in"}}"#,
        ).unwrap();
        assert!(pick_media(&gated, "x".into()).is_err());

        let cipher: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "streamingData":{"formats":[{"itag":18,"signatureCipher":"s=abc"}]}
        }"#).unwrap();
        let e = pick_media(&cipher, "x".into()).unwrap_err().to_string();
        assert!(e.contains("签名解密"), "{}", e);
    }

    #[test]
    fn pick_media_falls_back_to_hls() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "streamingData":{"formats":[],"hlsManifestUrl":"https://manifest.googlevideo.com/x.m3u8"}
        }"#).unwrap();
        let r = pick_media(&pr, "x".into()).unwrap();
        assert!(r.is_hls);
        assert!(r.note.unwrap().contains("可能只有视频轨"));
    }

    #[test]
    fn progressive_mp4_with_audio_is_preferred() {
        let html = page(r#"{"itag":18,"mimeType":"video/mp4; codecs=\"avc1.42001E, mp4a.40.2\"","url":"https://rr.googlevideo.com/a","qualityLabel":"360p","height":360,"width":640,"bitrate":500000},{"itag":22,"mimeType":"video/mp4; codecs=\"avc1.64001F, mp4a.40.2\"","url":"https://rr.googlevideo.com/b","qualityLabel":"720p","height":720,"width":1280,"bitrate":2000000}"#);
        let v = extract_player_response(&html).unwrap();
        let formats = v.pointer("/streamingData/formats").and_then(|x| x.as_array()).unwrap();
        let mut best: Option<(&serde_json::Value, u64)> = None;
        for f in formats {
            if !f.get("mimeType").and_then(|x| x.as_str()).unwrap_or("").contains("video/mp4") { continue; }
            if !has_audio(f) { continue; }
            let q = quality_of(f);
            if best.as_ref().map(|(_, b)| q > *b).unwrap_or(true) { best = Some((f, q)); }
        }
        let f = best.unwrap().0;
        assert_eq!(f.get("qualityLabel").and_then(|x| x.as_str()), Some("720p"));
    }
}

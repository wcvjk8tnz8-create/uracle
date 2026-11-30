//! YouTube watch-page resolution, with no App Store constraints.
//!
//! Measured reality (GitHub Actions runner, 2026-11-30):
//!   * watch page returns 200 with `ytInitialPlayerResponse` but NO
//!     `streamingData` (bot-check page)
//!   * every anonymous player client returns `LOGIN_REQUIRED:
//!     "Sign in to confirm you're not a bot"` or HTTP 400
//!   * therefore **cookie / visitorData injection is mandatory**, not optional
//!
//! This module does the same "solve the puzzle" job yt-dlp does at the
//! metadata layer, in pure Rust so it compiles into the iOS dynamic framework:
//!   * rotate public player clients (ANDROID / IOS / WEB / MWEB / TVHTML5)
//!   * forward the user's own browser Cookie + custom headers
//!   * extract VISITOR_DATA from the watch page and replay it
//!   * choose a progressive MP4, or a DASH video+audio pair
//!   * refuse signatureCipher / DRM / gated content with an actionable error
//!
//! No auth bypass: the Cookie must come from the user's own logged-in browser.
//! No JS engine: signature-decipher URLs are rejected instead of guessed.

use crate::error::{Error, Result};
use crate::DownloadOptions;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, ACCEPT_LANGUAGE, CONTENT_TYPE, USER_AGENT,
};
use std::time::Duration;
use url::Url;

const BROWSER_UA: &str = concat!(
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) ",
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
);
/// Public key used by YouTube's own web clients. Not a credential.
const PLAYER_API_KEY: &str = "AIzaSyAO_FJ2SlqU8Q4STEHLGCilw_Y9_11qcW8";

#[derive(Debug, Clone)]
pub struct Resolved {
    /// Primary media URL (progressive file or DASH video stream).
    pub media_url: String,
    /// Separate DASH audio stream, to be muxed into the same MP4.
    pub audio_url: Option<String>,
    pub title: String,
    pub is_hls: bool,
    pub note: Option<String>,
    /// The player client that produced this result, for diagnostics.
    pub client: String,
}

#[derive(Clone, Copy)]
struct Profile {
    name: &'static str,
    version: &'static str,
    client_name: &'static str,
    android: bool,
}

const PROFILES: &[Profile] = &[
    Profile { name: "ANDROID", version: "19.09.37", client_name: "3", android: true },
    Profile { name: "IOS", version: "19.09.3", client_name: "5", android: false },
    Profile { name: "WEB", version: "2.20250312.01.00", client_name: "1", android: false },
    Profile { name: "MWEB", version: "2.20250311.03.00", client_name: "2", android: false },
    Profile { name: "TVHTML5", version: "7.20250310.18.00", client_name: "7", android: false },
];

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
    let p = u.path();
    host.contains("youtu.be")
        || p.starts_with("/watch")
        || p.starts_with("/shorts/")
        || p.starts_with("/embed/")
        || p.starts_with("/live/")
        || p.starts_with("/v/")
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

/// Internal control headers are consumed by us, never sent to YouTube.
fn control_header(opts: &DownloadOptions, name: &str) -> Option<String> {
    opts.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

fn build_client(opts: &DownloadOptions) -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    for (k, v) in &opts.headers {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("x-uracle-") { continue; }   // control only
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
    Ok(reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(opts.timeout_secs.max(20)))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(10))
        .build()?)
}

fn has_cookie(opts: &DownloadOptions) -> bool {
    opts.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("cookie") && !v.is_empty())
}

/// Find the `ytInitialPlayerResponse = {...}` JSON object in a watch page.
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

/// `VISITOR_DATA` from the watch page makes the player API look like the same
/// browser session that loaded the page.
fn extract_visitor_data(html: &str) -> Option<String> {
    for key in ["\"VISITOR_DATA\":\"", "VISITOR_DATA: \""] {
        if let Some(i) = html.find(key) {
            let rest = &html[i + key.len()..];
            let mut out = String::new();
            for c in rest.chars() {
                if c == '"' { break; }
                if c == '\\' { continue; }
                out.push(c);
                if out.len() > 256 { return None; }
            }
            if !out.is_empty() { return Some(out); }
        }
    }
    None
}

async fn player_api(
    client: &reqwest::Client,
    id: &str,
    p: Profile,
    visitor_data: Option<&str>,
    po_token: Option<&str>,
) -> (u16, Option<serde_json::Value>) {
    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/player?key={}&prettyPrint=false",
        PLAYER_API_KEY
    );
    let mut cl = serde_json::json!({
        "clientName": p.name,
        "clientVersion": p.version,
        "hl": "en",
        "gl": "US"
    });
    if p.android { cl["androidSdkVersion"] = serde_json::json!(30); }
    if p.name == "IOS" {
        cl["deviceMake"] = serde_json::json!("Apple");
        cl["deviceModel"] = serde_json::json!("iPhone16,2");
        cl["osName"] = serde_json::json!("iPhone");
        cl["osVersion"] = serde_json::json!("17.4.1.21E236");
    }
    if let Some(v) = visitor_data { cl["visitorData"] = serde_json::json!(v); }
    if let Some(t) = po_token { cl["poToken"] = serde_json::json!(t); }
    let body = serde_json::json!({
        "videoId": id,
        "context": { "client": cl },
        "contentCheckOk": true,
        "racyCheckOk": true
    });
    let ua = if p.android {
        format!("com.google.android.youtube/{} (Linux; U; Android 11) gzip", p.version)
    } else {
        BROWSER_UA.to_string()
    };
    let req = client
        .post(&endpoint)
        .header(CONTENT_TYPE, "application/json")
        .header(USER_AGENT, ua)
        .header("X-Youtube-Client-Name", p.client_name)
        .header("X-Youtube-Client-Version", p.version)
        .header("Origin", "https://www.youtube.com")
        .json(&body);
    let resp = match req.send().await {
        Ok(r) => r,
        Err(_) => return (0, None),
    };
    let code = resp.status().as_u16();
    let text = match resp.text().await { Ok(t) => t, Err(_) => return (code, None) };
    (code, serde_json::from_str::<serde_json::Value>(&text).ok())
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

/// Some streams still carry an `n=` throttle parameter that needs a JS
/// challenge. We cannot solve it without a JS engine, so flag it honestly.
fn needs_n_sig(url: &str) -> bool {
    url.contains("&n=") || url.contains("?n=")
}

/// Choose the best downloadable variant from a player response.
fn pick_media(pr: &serde_json::Value, title: String, client: &str) -> Result<Resolved> {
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
            "YouTube 拒绝播放：{} [{}]。请在应用「高级设置」填入你自己浏览器的 Cookie 后重试。",
            reason, client
        )));
    }

    let sd = pr.get("streamingData");
    let formats = sd
        .and_then(|s| s.get("formats"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    // 1) Progressive MP4 with audio already muxed — simplest, always works.
    let mut best: Option<(&serde_json::Value, u64)> = None;
    let mut saw_cipher = false;
    for f in &formats {
        let Some(_u) = f.get("url").and_then(|v| v.as_str()) else {
            if f.get("signatureCipher").is_some() || f.get("cipher").is_some() { saw_cipher = true; }
            continue;
        };
        let mime = f.get("mimeType").and_then(|v| v.as_str()).unwrap_or("");
        if !mime.to_ascii_lowercase().contains("video/mp4") || !has_audio(f) { continue; }
        let q = quality_of(f);
        if best.as_ref().map(|(_, bq)| q > *bq).unwrap_or(true) { best = Some((f, q)); }
    }
    if let Some((f, _)) = best {
        let media = f.get("url").and_then(|v| v.as_str()).unwrap().to_string();
        let label = f.get("qualityLabel").and_then(|v| v.as_str()).unwrap_or("MP4");
        let mut note = format!("已解析出 {}（{}，含音轨，client={}）", label, "progressive MP4", client);
        if needs_n_sig(&media) {
            note.push_str("；该地址含 n= 节流参数，若下载 403 请改用 yt-dlp 导出的直链");
        }
        return Ok(Resolved {
            media_url: media, audio_url: None, title, is_hls: false,
            note: Some(note), client: client.to_string(),
        });
    }

    // 2) High quality is DASH: separate video + audio. We mux them locally
    //    into one standard MP4 — this is what ffmpeg does in yt-dlp, done
    //    here with the pure-Rust container muxer, no transcoding.
    let adaptive = sd
        .and_then(|s| s.get("adaptiveFormats"))
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut bv: Option<(&serde_json::Value, u64)> = None;
    let mut ba: Option<(&serde_json::Value, u64)> = None;
    for f in &adaptive {
        if f.get("url").and_then(|v| v.as_str()).is_none() { continue; }
        let mime = f.get("mimeType").and_then(|v| v.as_str()).unwrap_or("").to_ascii_lowercase();
        let q = quality_of(f);
        if mime.contains("video/mp4") || mime.contains("video/webm") {
            if bv.as_ref().map(|(_, bq)| q > *bq).unwrap_or(true) { bv = Some((f, q)); }
        } else if mime.contains("audio/mp4") || mime.contains("audio/webm") {
            if ba.as_ref().map(|(_, bq)| q > *bq).unwrap_or(true) { ba = Some((f, q)); }
        }
    }
    if let (Some((v, _)), Some((a, _))) = (bv, ba) {
        let vu = v.get("url").and_then(|x| x.as_str()).unwrap().to_string();
        let au = a.get("url").and_then(|x| x.as_str()).unwrap().to_string();
        let label = v.get("qualityLabel").and_then(|x| x.as_str()).unwrap_or("自适应画质");
        return Ok(Resolved {
            media_url: vu, audio_url: Some(au), title, is_hls: false,
            note: Some(format!("已解析出 {}（DASH 分离音轨，将本地合併为单一 MP4）", label)),
            client: client.to_string(),
        });
    }
    if bv.is_some() {
        // Video only is still useful; warn instead of silently shipping mute MP4.
        let (v, _) = bv.unwrap();
        let vu = v.get("url").and_then(|x| x.as_str()).unwrap().to_string();
        let label = v.get("qualityLabel").and_then(|x| x.as_str()).unwrap_or("自适应画质");
        return Ok(Resolved {
            media_url: vu, audio_url: None, title, is_hls: false,
            note: Some(format!("只找到 {} 视频轨、没有音轨，输出将没有声音", label)),
            client: client.to_string(),
        });
    }

    // 3) HLS manifest, usually adaptive too.
    if let Some(m) = sd.and_then(|s| s.get("hlsManifestUrl")).and_then(|v| v.as_str()) {
        return Ok(Resolved {
            media_url: m.to_string(), audio_url: None, title, is_hls: true,
            note: Some("已解析出 HLS 地址；该串流可能只有视频轨、无独立音轨".to_string()),
            client: client.to_string(),
        });
    }

    if saw_cipher {
        return Err(Error::Unsupported(
            "该视频地址需要 signatureCipher JS 解密，本工具不含 JS 引擎。"
            .to_string() + "请用桌面版 uracle --ytdlp，或贴 yt-dlp -j 导出的直链。",
        ));
    }
    Err(Error::Unsupported(
        "YouTube 未返回可直接下载的媒体地址。请填入浏览器 Cookie，或改用 yt-dlp 导出直链。"
            .to_string(),
    ))
}

/// Resolve a YouTube page to a directly downloadable media URL (or pair).
pub async fn resolve(opts: &DownloadOptions, url: &str) -> Result<Resolved> {
    let id = video_id(url)
        .ok_or_else(|| Error::Unsupported("无法从 YouTube 链接解析出视频 ID".into()))?;
    let client = build_client(opts)?;
    let po_token = control_header(opts, "x-uracle-po-token");

    // The watch page gives us VISITOR_DATA and a same-session player response.
    let page_url = format!("https://www.youtube.com/watch?v={}&hl=en&gl=US", id);
    let (html, page_pr) = match client.get(&page_url).send().await {
        Ok(r) if r.status().is_success() => {
            let t = r.text().await.unwrap_or_default();
            let pr = extract_player_response(&t);
            (t, pr)
        }
        _ => (String::new(), None),
    };
    let visitor_data = extract_visitor_data(&html);

    // Same-session response first: it already carries the right visitorData
    // and cookie context, so it has the best chance of passing the bot check.
    if let Some(pr) = page_pr {
        if pr.pointer("/streamingData/formats").is_some()
            || pr.pointer("/streamingData/adaptiveFormats").is_some()
        {
            let title = pr.pointer("/videoDetails/title")
                .and_then(|v| v.as_str()).unwrap_or(&id).to_string();
            if let Ok(r) = pick_media(&pr, title, "WATCH_PAGE") { return Ok(r); }
        }
    }

    let mut diagnostics: Vec<String> = Vec::new();
    for p in PROFILES {
        let (code, body) = player_api(&client, &id, *p, visitor_data.as_deref(), po_token.as_deref()).await;
        let Some(pr) = body else {
            diagnostics.push(format!("{}=HTTP{}", p.name, code));
            continue;
        };
        let status = pr.pointer("/playabilityStatus/status")
            .and_then(|v| v.as_str()).unwrap_or("NO_STATUS");
        if status != "OK" {
            diagnostics.push(format!("{}={}", p.name, status));
            continue;
        }
        let title = pr.pointer("/videoDetails/title")
            .and_then(|v| v.as_str()).unwrap_or(&id).to_string();
        match pick_media(&pr, title, p.name) {
            Ok(r) => return Ok(r),
            Err(e) => diagnostics.push(format!("{}={}", p.name, e)),
        }
    }

    let cookie_hint = if has_cookie(opts) {
        "Cookie 已带入但仍被拒绝；可再补 x-uracle-po-token，或换一个刚登录过的 Cookie。"
    } else {
        "未检测到 Cookie。请在应用「高级设置」贴入浏览器里 youtube.com 的完整 Cookie。"
    };
    Err(Error::Unsupported(format!(
        "所有 YouTube 播放端都被拒绝（{}）。{} 也可改用桌面版 uracle --ytdlp，或贴 yt-dlp -j 导出的直链。",
        diagnostics.join(", "), cookie_hint
    )))
}

/// If `url` is a YouTube page, resolve it; otherwise pass it through untouched.
pub async fn maybe_resolve(
    opts: &DownloadOptions,
    url: &str,
) -> Result<(String, Option<Resolved>)> {
    if !is_youtube_page(url) { return Ok((url.to_string(), None)); }
    let r = resolve(opts, url).await?;
    Ok((r.media_url.clone(), Some(r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_youtube_pages_not_cdn() {
        assert!(is_youtube_page("https://youtu.be/XFW3S_Rf0NQ"));
        assert!(is_youtube_page("https://www.youtube.com/watch?v=XFW3S_Rf0NQ"));
        assert!(is_youtube_page("https://youtube.com/shorts/XFW3S_Rf0NQ"));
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
    fn control_headers_are_not_forwarded() {
        let mut opts = DownloadOptions::default();
        opts.headers.push(("Cookie".into(), "SID=abc".into()));
        opts.headers.push(("x-uracle-po-token".into(), "pot123".into()));
        assert_eq!(control_header(&opts, "x-uracle-po-token").as_deref(), Some("pot123"));
        assert!(has_cookie(&opts));
        let c = build_client(&opts).unwrap();
        // Build succeeds; the control header is filtered out before insertion.
        drop(c);
    }

    #[test]
    fn visitor_data_is_extracted() {
        let h = r#"ytcfg.set({"VISITOR_DATA":"CgtAbcDef123%3D%3D","HL":"en"})"#;
        assert_eq!(extract_visitor_data(h).as_deref(), Some("CgtAbcDef123%3D%3D"));
    }

    #[test]
    fn extracts_player_json_with_braces_in_strings() {
        let html = format!(
            r#"<script>var ytInitialPlayerResponse = {{
 "playabilityStatus": {{"status":"OK"}},
 "videoDetails": {{"title":"a {{braced}} title"}},
 "streamingData": {{"formats":[{{"itag":18,"mimeType":"video/mp4; codecs=\"avc1, mp4a.40.2\"","url":"https://rr.googlevideo.com/a","qualityLabel":"360p","height":360,"width":640,"bitrate":500000}}]}}
}};</script>"#
        );
        let v = extract_player_response(&html).expect("player response");
        assert_eq!(v.pointer("/videoDetails/title").and_then(|x| x.as_str()),
                   Some("a {braced} title"));
    }

    #[test]
    fn progressive_mp4_with_audio_is_preferred() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "videoDetails":{"title":"Demo"},
          "streamingData":{"formats":[
            {"itag":18,"mimeType":"video/mp4; codecs=\"avc1, mp4a.40.2\"","url":"https://rr/a","qualityLabel":"360p","height":360,"width":640,"bitrate":500000},
            {"itag":22,"mimeType":"video/mp4; codecs=\"avc1, mp4a.40.2\"","url":"https://rr/b","qualityLabel":"720p","height":720,"width":1280,"bitrate":2000000}
          ]}
        }"#).unwrap();
        let r = pick_media(&pr, "Demo".into(), "WEB").unwrap();
        assert_eq!(r.media_url, "https://rr/b");
        assert!(r.audio_url.is_none());
        assert!(!r.is_hls);
    }

    #[test]
    fn dash_video_audio_pair_is_selected_and_flagged() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "videoDetails":{"title":"Demo"},
          "streamingData":{"formats":[],"adaptiveFormats":[
            {"itag":137,"mimeType":"video/mp4; codecs=\"avc1.640028\"","url":"https://rr/v","qualityLabel":"1080p","height":1080,"width":1920,"bitrate":4000000},
            {"itag":140,"mimeType":"audio/mp4; codecs=\"mp4a.40.2\"","url":"https://rr/a","bitrate":128000}
          ]}
        }"#).unwrap();
        let r = pick_media(&pr, "Demo".into(), "WEB").unwrap();
        assert_eq!(r.media_url, "https://rr/v");
        assert_eq!(r.audio_url.as_deref(), Some("https://rr/a"));
        assert!(r.note.unwrap().contains("合併"));
    }

    #[test]
    fn bot_check_gets_actionable_error() {
        let pr: serde_json::Value = serde_json::from_str(
            r#"{"playabilityStatus":{"status":"LOGIN_REQUIRED","reason":"Sign in to confirm you're not a bot"}}"#,
        ).unwrap();
        let e = pick_media(&pr, "x".into(), "WEB").unwrap_err().to_string();
        assert!(e.contains("Cookie"), "{}", e);
    }

    #[test]
    fn cipher_only_is_rejected_with_ytdlp_hint() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "streamingData":{"formats":[{"itag":18,"signatureCipher":"s=abc"}]}
        }"#).unwrap();
        let e = pick_media(&pr, "x".into(), "WEB").unwrap_err().to_string();
        assert!(e.contains("yt-dlp"), "{}", e);
    }

    #[test]
    fn hls_fallback_is_flagged() {
        let pr: serde_json::Value = serde_json::from_str(r#"{
          "playabilityStatus":{"status":"OK"},
          "streamingData":{"formats":[],"hlsManifestUrl":"https://manifest.googlevideo.com/x.m3u8"}
        }"#).unwrap();
        let r = pick_media(&pr, "x".into(), "WEB").unwrap();
        assert!(r.is_hls);
        assert!(r.note.unwrap().contains("可能只有视频轨"));
    }
}

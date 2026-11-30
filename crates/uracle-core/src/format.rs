//! Media format detection.
//!
//! The #1 reason a saved video "has no format" is a URL like `/video?id=123`
//! producing a file literally named `video`. We always attach a real,
//! content-type-derived extension so iOS/Android recognise the container.

use reqwest::header::{CONTENT_DISPOSITION, CONTENT_TYPE, RANGE};
use std::path::{Path, PathBuf};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaFormat {
    Mp4,
    Mov,
    M4v,
    Webm,
    Mkv,
    Ts,
    Mp3,
    M4a,
    Aac,
    ThreeGp,
    Png,
    Jpg,
    Gif,
    Webp,
    Pdf,
    Zip,
    Gz,
    SevenZ,
    Rar,
    Wav,
    Flac,
    Ogg,
    Text,
    Html,
    Bin,
}

impl MediaFormat {
    pub fn extension(self) -> &'static str {
        match self {
            MediaFormat::Mp4 => "mp4",
            MediaFormat::Mov => "mov",
            MediaFormat::M4v => "m4v",
            MediaFormat::Webm => "webm",
            MediaFormat::Mkv => "mkv",
            MediaFormat::Ts => "ts",
            MediaFormat::Mp3 => "mp3",
            MediaFormat::M4a => "m4a",
            MediaFormat::Aac => "aac",
            MediaFormat::ThreeGp => "3gp",
            MediaFormat::Png => "png",
            MediaFormat::Jpg => "jpg",
            MediaFormat::Gif => "gif",
            MediaFormat::Webp => "webp",
            MediaFormat::Pdf => "pdf",
            MediaFormat::Zip => "zip",
            MediaFormat::Gz => "gz",
            MediaFormat::SevenZ => "7z",
            MediaFormat::Rar => "rar",
            MediaFormat::Wav => "wav",
            MediaFormat::Flac => "flac",
            MediaFormat::Ogg => "ogg",
            MediaFormat::Text => "txt",
            MediaFormat::Html => "html",
            MediaFormat::Bin => "bin",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaFormat::Mp4 => "MP4",
            MediaFormat::Mov => "QuickTime MOV",
            MediaFormat::M4v => "M4V",
            MediaFormat::Webm => "WebM",
            MediaFormat::Mkv => "Matroska",
            MediaFormat::Ts => "MPEG-TS",
            MediaFormat::Mp3 => "MP3",
            MediaFormat::M4a => "M4A",
            MediaFormat::Aac => "AAC",
            MediaFormat::ThreeGp => "3GP",
            MediaFormat::Png => "PNG 图片",
            MediaFormat::Jpg => "JPEG 图片",
            MediaFormat::Gif => "GIF 动图",
            MediaFormat::Webp => "WebP 图片",
            MediaFormat::Pdf => "PDF 文档",
            MediaFormat::Zip => "ZIP 压缩包",
            MediaFormat::Gz => "GZIP",
            MediaFormat::SevenZ => "7-Zip",
            MediaFormat::Rar => "RAR",
            MediaFormat::Wav => "WAV 音频",
            MediaFormat::Flac => "FLAC 无损音频",
            MediaFormat::Ogg => "Ogg",
            MediaFormat::Text => "文本",
            MediaFormat::Html => "HTML 网页",
            MediaFormat::Bin => "二进制文件",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            MediaFormat::Mp4 => "video/mp4",
            MediaFormat::Mov => "video/quicktime",
            MediaFormat::M4v => "video/x-m4v",
            MediaFormat::Webm => "video/webm",
            MediaFormat::Mkv => "video/x-matroska",
            MediaFormat::Ts => "video/mp2t",
            MediaFormat::Mp3 => "audio/mpeg",
            MediaFormat::M4a => "audio/mp4",
            MediaFormat::Aac => "audio/aac",
            MediaFormat::ThreeGp => "video/3gpp",
            MediaFormat::Png => "image/png",
            MediaFormat::Jpg => "image/jpeg",
            MediaFormat::Gif => "image/gif",
            MediaFormat::Webp => "image/webp",
            MediaFormat::Pdf => "application/pdf",
            MediaFormat::Zip => "application/zip",
            MediaFormat::Gz => "application/gzip",
            MediaFormat::SevenZ => "application/x-7z-compressed",
            MediaFormat::Rar => "application/vnd.rar",
            MediaFormat::Wav => "audio/wav",
            MediaFormat::Flac => "audio/flac",
            MediaFormat::Ogg => "audio/ogg",
            MediaFormat::Text => "text/plain",
            MediaFormat::Html => "text/html",
            MediaFormat::Bin => "application/octet-stream",
        }
    }

    /// `true` when Apple's AVPlayer can open the container natively.
    pub fn apple_playable(self) -> bool {
        matches!(
            self,
            MediaFormat::Mp4
                | MediaFormat::Mov
                | MediaFormat::M4v
                | MediaFormat::Mp3
                | MediaFormat::M4a
                | MediaFormat::Aac
                | MediaFormat::Wav
                | MediaFormat::Flac
        )
    }

    pub fn from_mime(ct: &str) -> Option<Self> {
        let ct = ct.split(';').next().unwrap_or(ct).trim().to_ascii_lowercase();
        Some(match ct.as_str() {
            "video/mp4" | "application/mp4" => MediaFormat::Mp4,
            "video/quicktime" => MediaFormat::Mov,
            "video/x-m4v" => MediaFormat::M4v,
            "video/webm" => MediaFormat::Webm,
            "video/x-matroska" | "application/x-matroska" => MediaFormat::Mkv,
            "video/mp2t" | "video/mpeg" => MediaFormat::Ts,
            "audio/mpeg" => MediaFormat::Mp3,
            "audio/mp4" | "audio/x-m4a" => MediaFormat::M4a,
            "audio/aac" => MediaFormat::Aac,
            "video/3gpp" => MediaFormat::ThreeGp,
            "image/png" => MediaFormat::Png,
            "image/jpeg" | "image/jpg" => MediaFormat::Jpg,
            "image/gif" => MediaFormat::Gif,
            "image/webp" => MediaFormat::Webp,
            "application/pdf" => MediaFormat::Pdf,
            "application/zip" | "application/x-zip-compressed" => MediaFormat::Zip,
            "application/gzip" => MediaFormat::Gz,
            "application/x-7z-compressed" => MediaFormat::SevenZ,
            "application/vnd.rar" => MediaFormat::Rar,
            "audio/wav" | "audio/x-wav" => MediaFormat::Wav,
            "audio/flac" => MediaFormat::Flac,
            "audio/ogg" | "application/ogg" => MediaFormat::Ogg,
            "text/plain" | "application/json" => MediaFormat::Text,
            "text/html" | "application/xhtml+xml" => MediaFormat::Html,
            "application/octet-stream" | "binary/octet-stream" => MediaFormat::Bin,
            _ => return None,
        })
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        let e = ext.trim_start_matches('.').to_ascii_lowercase();
        Some(match e.as_str() {
            "mp4" => MediaFormat::Mp4,
            "mov" => MediaFormat::Mov,
            "m4v" => MediaFormat::M4v,
            "webm" => MediaFormat::Webm,
            "mkv" => MediaFormat::Mkv,
            "ts" | "m2ts" => MediaFormat::Ts,
            "mp3" => MediaFormat::Mp3,
            "m4a" => MediaFormat::M4a,
            "aac" => MediaFormat::Aac,
            "3gp" => MediaFormat::ThreeGp,
            "png" => MediaFormat::Png,
            "jpg" | "jpeg" => MediaFormat::Jpg,
            "gif" => MediaFormat::Gif,
            "webp" => MediaFormat::Webp,
            "pdf" => MediaFormat::Pdf,
            "zip" | "docx" | "xlsx" | "jar" => MediaFormat::Zip,
            "gz" | "tgz" => MediaFormat::Gz,
            "7z" => MediaFormat::SevenZ,
            "rar" => MediaFormat::Rar,
            "wav" => MediaFormat::Wav,
            "flac" => MediaFormat::Flac,
            "ogg" => MediaFormat::Ogg,
            "txt" | "md" | "json" | "csv" => MediaFormat::Text,
            "html" | "htm" => MediaFormat::Html,
            "apk" => MediaFormat::Zip,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub content_type: Option<String>,
    pub suggested_name: Option<String>,
    pub is_hls: bool,
    pub format: Option<MediaFormat>,
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn parse_content_disposition(cd: &str) -> Option<String> {
    for part in cd.split(';') {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("filename*=") {
            let v = v.trim_matches('"');
            if let Some((_, encoded)) = v.split_once("''") {
                return Some(percent_decode(encoded));
            }
        }
        if let Some(v) = p.strip_prefix("filename=") {
            return Some(v.trim_matches('"').to_string());
        }
    }
    None
}

/// HEAD first (cheap); fall back to a 1-byte ranged GET for servers that
/// reject HEAD. Never fails the download — an unknown format just becomes .bin.
pub async fn probe(client: &reqwest::Client, url: &str) -> Probe {
    let mut out = Probe::default();
    let resp = match client.head(url).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => match client.get(url).header(RANGE, "bytes=0-0").send().await {
            Ok(r) => r,
            Err(_) => return out,
        },
    };

    if let Some(v) = resp.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok()) {
        let ct = v.split(';').next().unwrap_or(v).trim().to_ascii_lowercase();
        out.is_hls = ct.contains("mpegurl") || ct.contains("m3u8");
        out.format = MediaFormat::from_mime(&ct);
        out.content_type = Some(ct);
    }
    if let Some(v) = resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
    {
        out.suggested_name = parse_content_disposition(v);
    }
    out
}

fn sanitise(name: &str) -> String {
    let name = name.split('?').next().unwrap_or(name).split('/').last().unwrap_or(name);
    let clean: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_. ".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    clean.trim().trim_end_matches('.').to_string()
}

/// A sensible editable filename for the "new task" sheet / dialog.
pub fn suggested_filename(url: &str, p: &Probe) -> String {
    let from_url = Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|s| s.last())
                .map(|s| s.to_string())
        })
        .filter(|s| !s.is_empty());
    let raw = p
        .suggested_name
        .clone()
        .or(from_url)
        .unwrap_or_else(|| "uracle-download".into());
    let clean = sanitise(&raw);
    if clean.is_empty() {
        return format!("uracle-download.{}", MediaFormat::Bin.extension());
    }
    let path = Path::new(&clean);
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "uracle-download".into());
    match ext {
        Some(e) if MediaFormat::from_extension(&e).is_some() => clean,
        _ => {
            let target = if p.is_hls {
                MediaFormat::Mp4
            } else {
                p.format.unwrap_or(MediaFormat::Bin)
            };
            format!("{}.{}", stem, target.extension())
        }
    }
}

/// Ensure a destination has *some* extension. The real extension is decided
/// after the download by `container::normalise_download()` sniffing the bytes,
/// so we deliberately do NOT trust the HEAD probe here — a server claiming
/// `Content-Type: video/mp4` while serving MPEG-TS is exactly the bug that
/// produced unplayable ".mp4" files.
pub fn normalise_direct_dest(dest: &Path, p: &Probe) -> PathBuf {
    if dest.extension().is_some() {
        return dest.to_path_buf();
    }
    let f = p.format.unwrap_or(MediaFormat::Bin);
    dest.with_extension(f.extension())
}


/// Build a safe filename from a human title (YouTube video titles contain
/// slashes, quotes, emoji, CJK characters...). Keeps CJK, replaces path
/// separators and control characters, caps the length.
pub fn safe_filename(title: &str, ext: &str) -> String {
    let clean: String = title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let clean = clean.trim().trim_end_matches('.').trim();
    let stem: String = clean.chars().take(80).collect();
    let stem = if stem.is_empty() { "uracle-download".to_string() } else { stem };
    format!("{}.{}", stem, ext)
}

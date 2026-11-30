//! Content sniffing: never trust the URL, the requested filename or the
//! server's Content-Type. Look at the bytes we actually wrote.
//!
//! This is the fix for `XFW3S_Rf0NQ.mp4` opening as "media may be damaged":
//! the app used to force a `.mp4` suffix on a stream that was really MPEG-TS
//! or fragmented MP4, and the engine only remuxed when a HEAD probe happened
//! to say `video/mp2t`. Now every finished file is sniffed and normalised.

use crate::error::{Error, Result};
use crate::format::MediaFormat;
use crate::remux;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sniffed {
    /// MPEG-TS / M2TS -> must be remuxed into a standard MP4.
    Ts,
    /// fragmented MP4 (init + moof/mdat) -> must be rewritten into plain MP4.
    Fmp4,
    Mp4,
    Mov,
    M4v,
    Webm,
    Mkv,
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
    Apk,
    Unknown,
}

impl Sniffed {
    pub fn needs_remux(self) -> bool {
        matches!(self, Sniffed::Ts | Sniffed::Fmp4)
    }

    pub fn extension(self) -> Option<&'static str> {
        Some(match self {
            Sniffed::Ts | Sniffed::Fmp4 => "mp4",
            Sniffed::Mp4 => "mp4",
            Sniffed::Mov => "mov",
            Sniffed::M4v => "m4v",
            Sniffed::Webm => "webm",
            Sniffed::Mkv => "mkv",
            Sniffed::Mp3 => "mp3",
            Sniffed::M4a => "m4a",
            Sniffed::Aac => "aac",
            Sniffed::ThreeGp => "3gp",
            Sniffed::Png => "png",
            Sniffed::Jpg => "jpg",
            Sniffed::Gif => "gif",
            Sniffed::Webp => "webp",
            Sniffed::Pdf => "pdf",
            Sniffed::Zip => "zip",
            Sniffed::Gz => "gz",
            Sniffed::SevenZ => "7z",
            Sniffed::Rar => "rar",
            Sniffed::Wav => "wav",
            Sniffed::Flac => "flac",
            Sniffed::Ogg => "ogg",
            Sniffed::Text => "txt",
            Sniffed::Html => "html",
            Sniffed::Apk => "apk",
            Sniffed::Unknown => return None,
        })
    }

    pub fn format(self) -> MediaFormat {
        match self {
            Sniffed::Ts | Sniffed::Fmp4 | Sniffed::Mp4 | Sniffed::M4v => MediaFormat::Mp4,
            Sniffed::Mov => MediaFormat::Mov,
            Sniffed::Webm => MediaFormat::Webm,
            Sniffed::Mkv => MediaFormat::Mkv,
            Sniffed::Mp3 => MediaFormat::Mp3,
            Sniffed::M4a => MediaFormat::M4a,
            Sniffed::Aac => MediaFormat::Aac,
            Sniffed::ThreeGp => MediaFormat::ThreeGp,
            Sniffed::Png => MediaFormat::Png,
            Sniffed::Jpg => MediaFormat::Jpg,
            Sniffed::Gif => MediaFormat::Gif,
            Sniffed::Webp => MediaFormat::Webp,
            Sniffed::Pdf => MediaFormat::Pdf,
            Sniffed::Zip | Sniffed::Apk => MediaFormat::Zip,
            Sniffed::Gz => MediaFormat::Gz,
            Sniffed::SevenZ => MediaFormat::SevenZ,
            Sniffed::Rar => MediaFormat::Rar,
            Sniffed::Wav => MediaFormat::Wav,
            Sniffed::Flac => MediaFormat::Flac,
            Sniffed::Ogg => MediaFormat::Ogg,
            Sniffed::Text => MediaFormat::Text,
            Sniffed::Html => MediaFormat::Html,
            Sniffed::Unknown => MediaFormat::Bin,
        }
    }
}

fn is_mpeg_ts(h: &[u8]) -> bool {
    for stride in [188usize, 192usize, 204usize] {
        for off in 0..stride.min(h.len()) {
            if off + stride * 3 <= h.len()
                && h[off] == 0x47
                && h[off + stride] == 0x47
                && h[off + stride * 2] == 0x47
            {
                return true;
            }
        }
    }
    false
}

fn starts(h: &[u8], sig: &[u8]) -> bool {
    h.len() >= sig.len() && &h[..sig.len()] == sig
}

fn find_brand(h: &[u8], brand: &[u8; 4]) -> bool {
    if h.len() < 16 { return false; }
    let size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize;
    let end = size.min(h.len());
    let mut i = 8usize;
    while i + 4 <= end {
        if &h[i..i + 4] == brand { return true; }
        i += 4;
    }
    false
}

fn has_top_box(h: &[u8], typ: &[u8; 4]) -> bool {
    let mut i = 0usize;
    while i + 8 <= h.len() {
        let sz = u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]) as usize;
        if &h[i + 4..i + 8] == typ { return true; }
        if sz < 8 { break; }
        if sz == 0 { break; }
        i += sz;
        if i > h.len() { break; }
    }
    false
}

/// Identify a file by its magic bytes. `head` should be the first 1 MiB.
pub fn sniff(head: &[u8]) -> Sniffed {
    if head.is_empty() { return Sniffed::Unknown; }

    if is_mpeg_ts(head) { return Sniffed::Ts; }

    if head.len() >= 12 && &head[4..8] == b"ftyp" {
        if has_top_box(head, b"moof") { return Sniffed::Fmp4; }
        if find_brand(head, b"M4A ") { return Sniffed::M4a; }
        if find_brand(head, b"qt  ") { return Sniffed::Mov; }
        if find_brand(head, b"M4V ") { return Sniffed::M4v; }
        if find_brand(head, b"3gp4") || find_brand(head, b"3gp5") || find_brand(head, b"3g2a") {
            return Sniffed::ThreeGp;
        }
        // A normal MP4 may keep its moov at the end, so absence of moov in the
        // head is NOT evidence of fragmentation. Only `moof` is.
        return Sniffed::Mp4;
    }

    if starts(head, b"\x1aE\xdf\xa3") {
        return if head.windows(4).take(64).any(|w| w == b"webm".as_slice()) {
            Sniffed::Webm
        } else {
            Sniffed::Mkv
        };
    }
    if starts(head, b"\x89PNG\r\n\x1a\n") { return Sniffed::Png; }
    if starts(head, b"\xff\xd8\xff") { return Sniffed::Jpg; }
    if starts(head, b"GIF87a") || starts(head, b"GIF89a") { return Sniffed::Gif; }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP" { return Sniffed::Webp; }
    if head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WAVE" { return Sniffed::Wav; }
    if starts(head, b"%PDF-") { return Sniffed::Pdf; }
    if starts(head, b"PK\x03\x04") || starts(head, b"PK\x05\x06") || starts(head, b"PK\x07\x08") {
        // APK / docx / xlsx / jar are all ZIP containers; APK has a manifest.
        if head.windows(19).any(|w| w == b"AndroidManifest.xml".as_slice()) { return Sniffed::Apk; }
        return Sniffed::Zip;
    }
    if starts(head, b"\x1f\x8b") { return Sniffed::Gz; }
    if starts(head, b"7z\xbc\xaf'\x1c") { return Sniffed::SevenZ; }
    if starts(head, b"Rar!\x1a\x07") { return Sniffed::Rar; }
    if starts(head, b"fLaC") { return Sniffed::Flac; }
    if starts(head, b"OggS") { return Sniffed::Ogg; }
    // ADTS AAC first: its 0xff 0xf? header also matches the loose MP3 check.
    if head.len() >= 2 && head[0] == 0xff && (head[1] & 0xf6) == 0xf0 { return Sniffed::Aac; }
    if starts(head, b"ID3") || (head.len() >= 2 && head[0] == 0xff && (head[1] & 0xe0) == 0xe0) {
        return Sniffed::Mp3;
    }

    // HTML / XHTML web page. Check BEFORE the generic "printable text" rule:
    // a 1.5 MB watch page is all printable ASCII, so it used to be saved as
    // `XFW3S_Rf0NQ.txt` and shown as a successful "document" download.
    let lead = head
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .map(|i| &head[i..])
        .unwrap_or(&[]);
    let low: Vec<u8> = lead[..lead.len().min(256)]
        .iter()
        .map(|b| b.to_ascii_lowercase())
        .collect();
    if low.starts_with(b"<!doctype html")
        || low.starts_with(b"<html")
        || low.starts_with(b"<?xml")
        || low.windows(7).take(64).any(|w| w == b"<script".as_slice())
        || low.windows(5).take(64).any(|w| w == b"<head".as_slice())
    {
        return Sniffed::Html;
    }

    let probe = &head[..head.len().min(512)];
    if !probe.is_empty()
        && probe.iter().all(|b| *b == b'\t' || *b == b'\n' || *b == b'\r' || (0x20..0x7f).contains(b))
    {
        return Sniffed::Text;
    }
    Sniffed::Unknown
}

pub fn sniff_file(path: &Path) -> Result<Sniffed> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 8 * 1024 * 1024];
    let n = f.read(&mut buf)?;
    buf.truncate(n);
    Ok(sniff(&buf))
}

fn replace_file(src: &Path, dst: &Path) -> Result<()> {
    if src != dst {
        if dst.exists() { let _ = std::fs::remove_file(dst); }
        std::fs::rename(src, dst)?;
    }
    Ok(())
}

/// Called after every successful download. Guarantees:
///  * MPEG-TS / fMP4 bytes become a validated standard `.mp4`
///  * every other file gets a real, content-derived extension
///  * the returned format matches the bytes on disk
pub fn normalise_download(
    path: &Path,
    requested: &Path,
    mime_hint: Option<&str>,
) -> Result<(PathBuf, MediaFormat, bool, Option<String>)> {
    let kind = sniff_file(path)?;

    if kind.needs_remux() {
        let out = requested.with_extension("mp4");
        match kind {
            Sniffed::Ts => remux::ts_file_to_mp4(path, &out)?,
            Sniffed::Fmp4 => {
                let data = std::fs::read(path)?;
                remux::fmp4_bytes_to_mp4_file(&data, &out)?;
            }
            _ => unreachable!(),
        }
        if out != path { let _ = std::fs::remove_file(path); }
        return Ok((out, MediaFormat::Mp4, true, None));
    }

    let fmt = kind.format();
    let target = match kind.extension() {
        Some(ext) => {
            let cur = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if cur == ext { path.to_path_buf() } else { path.with_extension(ext) }
        }
        None => {
            // Unknown binary: fall back to the server's MIME (if any), else
            // keep whatever name we already have.
            match mime_hint.and_then(MediaFormat::from_mime) {
                Some(f) if path.extension().is_none() => path.with_extension(f.extension()),
                _ => path.to_path_buf(),
            }
        }
    };
    replace_file(path, &target)?;
    let warning = if kind == Sniffed::Html {
        Some(
            concat!(
                "下载到的是 HTML 网页，不是媒体文件。若目标是 YouTube 视频，",
                "请贴 youtu.be / youtube.com/watch 页面链接（新版会自动解析），",
                "或粘贴 googlevideo.com 的真实媒体直链。"
            )
            .to_string(),
        )
    } else {
        None
    };
    Ok((target, fmt, false, warning))
}

/// Validate an already-remuxed MP4 (used by HLS before returning).
pub fn validate_mp4_file(path: &Path) -> Result<()> {
    let data = std::fs::read(path)?;
    remux::validate_mp4(&data).map_err(|e| Error::Unsupported(format!("generated MP4 invalid: {}", e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_mpeg_ts() {
        let ts = crate::remux::synthetic_sample_ts();
        assert_eq!(sniff(&ts), Sniffed::Ts);
    }

    #[test]
    fn sniffs_generated_mp4_as_plain_mp4() {
        let bytes = crate::remux::ts_bytes_to_mp4(&crate::remux::synthetic_sample_ts()).unwrap();
        assert_eq!(sniff(&bytes), Sniffed::Mp4);
    }

    #[test]
    fn sniffs_html_pages_as_html_not_text() {
        assert_eq!(
            sniff(b"<!DOCTYPE html><html><head><script>var x=1;</script></head></html>"),
            Sniffed::Html
        );
        assert_eq!(
            sniff(b"\n  <html lang=\"en\"><body>hi</body></html>"),
            Sniffed::Html
        );
        // A plain text file stays text.
        assert_eq!(sniff(b"hello world\n"), Sniffed::Text);
    }

    #[test]
    fn sniffs_common_files() {
        assert_eq!(sniff(b"%PDF-1.7\n"), Sniffed::Pdf);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Sniffed::Png);
        assert_eq!(sniff(b"PK\x03\x04junk"), Sniffed::Zip);
        assert_eq!(sniff(b"hello world\n"), Sniffed::Text);
    }
}

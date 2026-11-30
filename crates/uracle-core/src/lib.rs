//! uracle-core: the platform-independent download engine.
//!
//! Fast parallel ranged downloads + parallel HLS, with the container decided
//! from the bytes on disk. YouTube watch pages are resolved to real media
//! URLs (Cookie / visitorData required in practice), and DASH video+audio
//! pairs are muxed into one standard MP4 with the pure-Rust muxer.

pub mod container;
pub mod engine;
pub mod error;
pub mod format;
pub mod hls;
pub mod remux;
pub mod youtube;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

pub use error::{Error, Result};
pub use format::MediaFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage { Probing, Downloading, Merging, Done }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed_bps: u64,
    pub stage: Stage,
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub threads: usize,
    pub timeout_secs: u64,
    /// Sent verbatim on every request. Use `Cookie:` for YouTube sessions.
    /// `x-uracle-*` keys are consumed internally and never sent.
    pub headers: Vec<(String, String)>,
    pub overwrite: bool,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self { threads: 12, timeout_secs: 30, headers: Vec::new(), overwrite: false }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    pub path: PathBuf,
    pub format: MediaFormat,
    pub warning: Option<String>,
}

impl DownloadOutcome {
    pub fn mime(&self) -> &'static str { self.format.mime() }
}

#[derive(Debug, Clone)]
pub struct InspectInfo {
    pub suggested_name: String,
    pub is_hls: bool,
    pub format: MediaFormat,
    pub note: Option<String>,
}

fn temp_sibling(dest: &Path, tag: &str) -> PathBuf {
    let name = dest.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "uracle".into());
    dest.with_file_name(format!(".{}.{}", name, tag))
}

/// Download one raw URL without container normalisation. Used for DASH
/// video/audio segments that must be muxed together afterwards.
async fn fetch_raw<F>(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    opts: &DownloadOptions,
    cancel: Arc<AtomicBool>,
    cb: Arc<F>,
) -> Result<PathBuf>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let info = format::probe(client, url).await;
    let c = cb.clone();
    engine::download_direct(client, url, dest, opts, cancel, move |p| (*c)(p), &info).await
}

/// Download a DASH video stream + audio stream and mux them into ONE standard
/// MP4. This is the pure-Rust equivalent of `ffmpeg -c copy` in yt-dlp.
pub async fn download_media_pair<F>(
    video_url: &str,
    audio_url: &str,
    dest: &Path,
    opts: &DownloadOptions,
    cancel: Arc<AtomicBool>,
    on_progress: F,
) -> Result<DownloadOutcome>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let client = engine::build_client(opts)?;
    let cb = Arc::new(on_progress);
    if let Some(parent) = dest.parent() { tokio::fs::create_dir_all(parent).await?; }

    let vpath = temp_sibling(dest, "video.seg");
    let apath = temp_sibling(dest, "audio.seg");
    let mut seg_opts = opts.clone();
    seg_opts.overwrite = true;

    fetch_raw(&client, video_url, &vpath, &seg_opts, cancel.clone(), cb.clone()).await?;
    fetch_raw(&client, audio_url, &apath, &seg_opts, cancel.clone(), cb.clone()).await?;

    cb(Progress { downloaded: 0, total: None, speed_bps: 0, stage: Stage::Merging });
    let vdata = std::fs::read(&vpath)?;
    let adata = std::fs::read(&apath)?;

    let mut tracks = match remux::fmp4_bytes_to_tracks(&vdata) {
        Ok(t) => t,
        Err(e) => {
            let _ = std::fs::remove_file(&vpath);
            let _ = std::fs::remove_file(&apath);
            return Err(Error::Unsupported(format!(
                "DASH 视频流不是可解析的 fMP4（{}）。请改用 yt-dlp 导出的直链。", e
            )));
        }
    };
    match remux::fmp4_bytes_to_tracks(&adata) {
        Ok(a) => tracks.extend(a),
        Err(e) => {
            let _ = std::fs::remove_file(&vpath);
            let _ = std::fs::remove_file(&apath);
            return Err(Error::Unsupported(format!(
                "DASH 音轨不是可解析的 fMP4（{}）。将只保存无声视频，请改用 yt-dlp 直链。", e
            )));
        }
    }

    let out = dest.with_extension("mp4");
    remux::merge_tracks(&tracks, &out)?;
    let _ = std::fs::remove_file(&vpath);
    let _ = std::fs::remove_file(&apath);
    cb(Progress { downloaded: 0, total: None, speed_bps: 0, stage: Stage::Done });
    Ok(DownloadOutcome {
        path: out,
        format: MediaFormat::Mp4,
        warning: Some("DASH 分离音轨已在本地合併为单一 MP4（无转码）".to_string()),
    })
}

/// Download `url` into `dest`. Handles YouTube pages, HLS, direct links and
/// DASH pairs. `on_progress` may be called from worker threads.
pub async fn download<F>(
    url: &str,
    dest: &Path,
    opts: &DownloadOptions,
    cancel: Arc<AtomicBool>,
    on_progress: F,
) -> Result<DownloadOutcome>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    // Wrap once so every branch (DASH pair / HLS / direct) can share the
    // callback without moving it out of scope.
    let cb = Arc::new(on_progress);
    let (effective_url, resolved) = youtube::maybe_resolve(opts, url).await?;
    let effective = effective_url.as_str();

    if let Some(r) = &resolved {
        if let Some(audio) = &r.audio_url {
            let c = cb.clone();
            let mut outcome = download_media_pair(
                effective, audio, dest, opts, cancel.clone(),
                move |p| (*c)(p),
            ).await?;
            outcome.warning = r.note.clone().or(outcome.warning);
            return Ok(outcome);
        }
    }

    let client = engine::build_client(opts)?;
    let info = format::probe(&client, effective).await;
    let is_hls = hls::looks_like_hls(effective)
        || info.is_hls
        || resolved.as_ref().map(|r| r.is_hls).unwrap_or(false);

    let raw_path = if is_hls {
        let c = cb.clone();
        let (p, _) = hls::download_hls(
            &client, effective, dest, opts, cancel, move |p| (*c)(p),
        ).await?;
        p
    } else {
        let c = cb.clone();
        engine::download_direct(
            &client, effective, dest, opts, cancel, move |p| (*c)(p), &info,
        ).await?
    };

    // Always decide the container from the bytes on disk, never from the URL,
    // the requested suffix or a HEAD probe that may be wrong.
    let (final_path, final_fmt, remuxed, sniff_warning) =
        container::normalise_download(&raw_path, dest, info.content_type.as_deref())?;
    if remuxed { container::validate_mp4_file(&final_path)?; }
    let warning = sniff_warning.or_else(|| resolved.and_then(|r| r.note));
    Ok(DownloadOutcome { path: final_path, format: final_fmt, warning })
}

/// Inspect a link without downloading — powers the "new task" filename field.
pub async fn inspect(url: &str, opts: &DownloadOptions) -> Result<InspectInfo> {
    let (effective_url, resolved) = youtube::maybe_resolve(opts, url).await?;
    if let Some(r) = resolved {
        return Ok(InspectInfo {
            suggested_name: format::safe_filename(&r.title, "mp4"),
            is_hls: r.is_hls,
            format: MediaFormat::Mp4,
            note: r.note,
        });
    }
    let client = engine::build_client(opts)?;
    let info = format::probe(&client, &effective_url).await;
    let is_hls = hls::looks_like_hls(&effective_url) || info.is_hls;
    let fmt = if is_hls { MediaFormat::Mp4 } else { info.format.unwrap_or(MediaFormat::Bin) };
    Ok(InspectInfo {
        suggested_name: format::suggested_filename(&effective_url, &info),
        is_hls,
        format: fmt,
        note: None,
    })
}

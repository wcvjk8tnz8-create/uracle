//! uracle-core: the platform-independent download engine.
//!
//! Design goals: fast (parallel ranged segments + parallel HLS segments),
//! resumable, and honest: the container is decided from the bytes on disk,
//! not from the URL, the requested filename or a HEAD probe. No DRM, no auth
//! bypass, no scraping of private content.

pub mod container;
pub mod engine;
pub mod error;
pub mod format;
pub mod hls;
pub mod remux;
pub mod youtube;

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub use error::{Error, Result};
pub use format::MediaFormat;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Probing,
    Downloading,
    Merging,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Progress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub speed_bps: u64,
    pub stage: Stage,
}

#[derive(Debug, Clone)]
pub struct DownloadOptions {
    /// Concurrent range requests. Clamped to 1..=32.
    pub threads: usize,
    pub timeout_secs: u64,
    pub headers: Vec<(String, String)>,
    pub overwrite: bool,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            threads: 12,
            timeout_secs: 30,
            headers: Vec::new(),
            overwrite: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadOutcome {
    /// Actual path on disk (may differ from the requested one: extension fixed).
    pub path: PathBuf,
    pub format: MediaFormat,
    /// Non-fatal note, e.g. "this was an HTML page, not a video".
    pub warning: Option<String>,
}

impl DownloadOutcome {
    pub fn mime(&self) -> &'static str {
        self.format.mime()
    }
}

#[derive(Debug, Clone)]
pub struct InspectInfo {
    pub suggested_name: String,
    pub is_hls: bool,
    pub format: MediaFormat,
    /// Human-readable note for the UI (YouTube resolution result, etc.).
    pub note: Option<String>,
}

/// Download `url` into `dest`. `on_progress` may be called from worker threads.
pub async fn download<F>(
    url: &str,
    dest: &Path,
    opts: &DownloadOptions,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_progress: F,
) -> Result<DownloadOutcome>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let client = engine::build_client(opts)?;

    // A YouTube watch page is HTML, not media. Resolve it to a real
    // googlevideo / HLS URL before doing anything else.
    let (effective_url, resolved) = youtube::maybe_resolve(opts, url).await?;
    let effective = effective_url.as_str();
    let info = format::probe(&client, effective).await;
    let is_hls = hls::looks_like_hls(effective) || info.is_hls || resolved.as_ref().map(|r| r.is_hls).unwrap_or(false);

    let (raw_path, hint_ct) = if is_hls {
        let (p, _) = hls::download_hls(&client, effective, dest, opts, cancel, on_progress).await?;
        (p, info.content_type.clone())
    } else {
        let p = engine::download_direct(&client, effective, dest, opts, cancel, on_progress, &info).await?;
        (p, info.content_type.clone())
    };

    // Always decide the container from the bytes, never from the URL,
    // the requested suffix or a HEAD probe that may be wrong.
    let (final_path, final_fmt, remuxed, sniff_warning) =
        container::normalise_download(&raw_path, dest, hint_ct.as_deref())?;
    if remuxed {
        container::validate_mp4_file(&final_path)?;
    }
    let warning = sniff_warning.or_else(|| resolved.and_then(|r| r.note));
    Ok(DownloadOutcome { path: final_path, format: final_fmt, warning })
}

/// Inspect a link without downloading — powers the "new task" filename field.
pub async fn inspect(url: &str) -> Result<InspectInfo> {
    let opts = DownloadOptions::default();
    let (effective_url, resolved) = youtube::maybe_resolve(&opts, url).await?;
    if let Some(r) = resolved {
        return Ok(InspectInfo {
            suggested_name: format::safe_filename(&r.title, "mp4"),
            is_hls: r.is_hls,
            format: MediaFormat::Mp4,
            note: Some(
                r.note.unwrap_or_else(|| "YouTube 页面已解析出真实媒体地址".to_string()),
            ),
        });
    }
    let client = engine::build_client(&opts)?;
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

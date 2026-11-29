//! uracle-core: the platform-independent download engine.
//!
//! Design goals: fast (parallel ranged segments + parallel HLS segments),
//! resumable, and legal-by-design (no DRM, no auth bypass, no site scraping).
//! Every successful download returns the *real* container format so the UI
//! can show it and pick the right player.

pub mod engine;
pub mod error;
pub mod format;
pub mod hls;
pub mod remux;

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
}

impl DownloadOutcome {
    pub fn mime(&self) -> &'static str {
        self.format.mime()
    }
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
    let info = format::probe(&client, url).await;

    if hls::looks_like_hls(url) || info.is_hls {
        // HLS always lands as a standard, single-file MP4.
        let (path, fmt) = hls::download_hls(&client, url, dest, opts, cancel, on_progress).await?;
        Ok(DownloadOutcome { path, format: fmt })
    } else {
        let path = engine::download_direct(&client, url, dest, opts, cancel, on_progress, &info).await?;
        // A direct MPEG-TS link is also normalised to MP4.
        if info.format == Some(MediaFormat::Ts) {
            let mp4 = path.with_extension("mp4");
            remux::ts_file_to_mp4(&path, &mp4)?;
            let _ = std::fs::remove_file(&path);
            return Ok(DownloadOutcome { path: mp4, format: MediaFormat::Mp4 });
        }
        Ok(DownloadOutcome {
            path,
            format: info.format.unwrap_or(MediaFormat::Mp4),
        })
    }
}

/// Inspect a link without downloading — powers the "new task" filename field.
pub async fn inspect(url: &str) -> Result<(String, bool, MediaFormat)> {
    let client = engine::build_client(&DownloadOptions::default())?;
    let info = format::probe(&client, url).await;
    let hls = hls::looks_like_hls(url) || info.is_hls;
    let fmt = if hls {
        MediaFormat::Mp4
    } else {
        info.format.unwrap_or(MediaFormat::Mp4)
    };
    Ok((format::suggested_filename(url, &info), hls, fmt))
}

//! uracle-core: the platform-independent download engine.
//!
//! Design goals: fast (parallel ranged segments + parallel HLS segments),
//! resumable, and legal-by-design (no DRM, no auth bypass, no site scraping).

pub mod engine;
pub mod error;
pub mod hls;

use serde::{Deserialize, Serialize};
use std::path::Path;

pub use error::{Error, Result};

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

/// Download `url` into `dest`. `on_progress` may be called from worker threads.
pub async fn download<F>(
    url: &str,
    dest: &Path,
    opts: &DownloadOptions,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_progress: F,
) -> Result<()>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let client = engine::build_client(opts)?;
    if hls::looks_like_hls(url) || engine::content_type_is_hls(&client, url).await? {
        hls::download_hls(&client, url, dest, opts, cancel, on_progress).await
    } else {
        engine::download_direct(&client, url, dest, opts, cancel, on_progress).await
    }
}

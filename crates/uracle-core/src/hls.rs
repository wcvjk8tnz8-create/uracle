//! VOD HLS downloader.
//!
//! Detects the *actual* segment container and names the output accordingly:
//!   - MPEG-TS segments  -> `.ts`  (MPEG-TS, playable by ExoPlayer / VLC)
//!   - fMP4/CMAF segments -> `.mp4` (init.mp4 + moof/mdat, playable by
//!     AVPlayer straight away — no transcoding needed)
//! Encrypted / DRM and live playlists are explicitly rejected.

use crate::error::{Error, Result};
use crate::format::MediaFormat;
use crate::{DownloadOptions, Progress, Stage};
use futures::StreamExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncWriteExt;
use url::Url;

pub fn looks_like_hls(url: &str) -> bool {
    let lower = url.split('?').next().unwrap_or(url).to_ascii_lowercase();
    lower.ends_with(".m3u8") || lower.ends_with(".m3u")
}

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("uracle-{}-{}", std::process::id(), tag))
}

async fn fetch_text(client: &reqwest::Client, url: &Url) -> Result<String> {
    Ok(client
        .get(url.as_str())
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?)
}

/// Resolve master -> highest-bandwidth variant, collect segments and detect
/// the segment container. `#EXT-X-KEY` means DRM/encryption -> refuse.
async fn resolve_segments(
    client: &reqwest::Client,
    url: &str,
) -> Result<(Vec<Url>, bool, MediaFormat)> {
    let base = Url::parse(url)?;
    let body = fetch_text(client, &base).await?;
    let lines: Vec<&str> = body.lines().map(str::trim).filter(|l| !l.is_empty()).collect();

    let is_master = lines.iter().any(|l| l.starts_with("#EXT-X-STREAM-INF"));
    let playlist_url: Url;
    if is_master {
        let mut best: Option<(u64, Url)> = None;
        for (i, line) in lines.iter().enumerate() {
            if line.starts_with("#EXT-X-STREAM-INF") {
                let bw = line
                    .split("BANDWIDTH=")
                    .nth(1)
                    .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                if let Some(next) = lines.get(i + 1) {
                    if !next.starts_with('#') {
                        if let Ok(u) = base.join(next) {
                            if best.as_ref().map(|(b, _)| bw > *b).unwrap_or(true) {
                                best = Some((bw, u));
                            }
                        }
                    }
                }
            }
        }
        playlist_url = best
            .map(|(_, u)| u)
            .ok_or_else(|| Error::BadResponse("master playlist has no variants".into()))?;
    } else {
        playlist_url = base;
    }

    let media = fetch_text(client, &playlist_url).await?;
    let mut segments = Vec::new();
    let mut init_segment: Option<Url> = None;
    let mut ended = false;
    for line in media.lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        if line.starts_with("#EXT-X-KEY") || line.starts_with("#EXT-X-SESSION-KEY") {
            return Err(Error::EncryptedStream);
        }
        if line.starts_with("#EXT-X-ENDLIST") {
            ended = true;
        }
        if line.starts_with("#EXT-X-MAP") {
            if let Some(pos) = line.find("URI=\"") {
                let rest = &line[pos + 5..];
                if let Some(end) = rest.find('"') {
                    init_segment = playlist_url.join(&rest[..end]).ok();
                }
            }
        }
        if line.starts_with('#') {
            continue;
        }
        segments.push(playlist_url.join(line)?);
    }
    if segments.is_empty() {
        return Err(Error::BadResponse("playlist contains no segments".into()));
    }

    let container = if init_segment.is_some() {
        MediaFormat::Mp4
    } else {
        MediaFormat::Ts
    };
    if let Some(init) = init_segment {
        segments.insert(0, init);
    }
    Ok((segments, ended, container))
}

pub async fn download_hls<F>(
    client: &reqwest::Client,
    url: &str,
    requested_dest: &Path,
    opts: &DownloadOptions,
    cancel: Arc<AtomicBool>,
    on_progress: F,
) -> Result<(PathBuf, MediaFormat)>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    let cb = Arc::new(on_progress);
    cb(Progress { downloaded: 0, total: None, speed_bps: 0, stage: Stage::Probing });

    let (segments, ended, container) = resolve_segments(client, url).await?;
    if !ended {
        return Err(Error::LiveStream);
    }

    // The extension MUST match the bytes we are about to write.
    let dest = requested_dest.with_extension(container.extension());

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if dest.exists() && !opts.overwrite {
        return Err(Error::BadResponse(format!("destination already exists: {}", dest.display())));
    }

    let tag = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos().to_string())
        .unwrap_or_else(|_| "0".into());
    let dir = temp_dir(&tag);
    tokio::fs::create_dir_all(&dir).await?;

    let done = Arc::new(AtomicU64::new(0));
    let concurrency = opts.threads.clamp(1, 32);
    let ticker_cancel = cancel.clone();
    let ticker_done = done.clone();
    let ticker_cb = cb.clone();
    let ticker = tokio::spawn(async move {
        let mut last = 0u64;
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let now = ticker_done.load(Ordering::Relaxed);
            let speed = now.saturating_sub(last) * 5;
            last = now;
            ticker_cb(Progress { downloaded: now, total: None, speed_bps: speed, stage: Stage::Downloading });
            if ticker_cancel.load(Ordering::Relaxed) {
                break;
            }
        }
    });

    let tasks = futures::stream::iter(segments.iter().enumerate().map(|(i, seg)| {
        let client = client.clone();
        let dir = dir.clone();
        let cancel = cancel.clone();
        let done = done.clone();
        async move {
            let path = dir.join(format!("{:06}.seg", i));
            let mut file = tokio::fs::File::create(&path).await?;
            let resp = client.get(seg.as_str()).send().await?.error_for_status()?;
            let mut stream = resp.bytes_stream();
            while let Some(chunk) = stream.next().await {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let chunk = chunk?;
                file.write_all(&chunk[..]).await?;
                done.fetch_add(chunk.len() as u64, Ordering::Relaxed);
            }
            file.flush().await?;
            Ok::<(), Error>(())
        }
    }))
    .buffer_unordered(concurrency);

    let outcomes: Vec<Result<()>> = tasks.collect().await;
    for o in outcomes {
        o?;
    }

    // Remux into a real, ordinary MP4 — never hand the user a bare .ts or a
    // fragmented MP4 that half the players refuse to open.
    cb(Progress { downloaded: done.load(Ordering::Relaxed), total: None, speed_bps: 0, stage: Stage::Merging });
    let out = dest.with_extension("mp4");
    let pieces: Vec<PathBuf> = (0..segments.len())
        .map(|i| dir.join(format!("{:06}.seg", i)))
        .collect();

    match container {
        MediaFormat::Mp4 => {
            // pieces[0] is init.mp4, the rest are moof/mdat segments.
            crate::remux::fmp4_files_to_mp4(&pieces, &out)?;
        }
        _ => {
            // MPEG-TS segments are byte-concatenatable before demuxing.
            let concat = dir.join("concat.ts");
            let mut merged = tokio::fs::File::create(&concat).await?;
            for p in &pieces {
                let mut src = tokio::fs::File::open(p).await?;
                tokio::io::copy(&mut src, &mut merged).await?;
            }
            merged.flush().await?;
            crate::remux::ts_file_to_mp4(&concat, &out)?;
        }
    }
    let _ = tokio::fs::remove_dir_all(&dir).await;
    ticker.abort();

    cb(Progress { downloaded: done.load(Ordering::Relaxed), total: None, speed_bps: 0, stage: Stage::Done });
    Ok((out, MediaFormat::Mp4))
}

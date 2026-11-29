use crate::error::{Error, Result};
use crate::format::{self, Probe};
use crate::{DownloadOptions, Progress, Stage};
use futures::StreamExt;
use reqwest::header::{
    HeaderMap, HeaderName, HeaderValue, CONTENT_LENGTH, CONTENT_RANGE, CONTENT_TYPE, RANGE,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

pub fn build_client(opts: &DownloadOptions) -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    for (k, v) in &opts.headers {
        headers.insert(
            HeaderName::from_bytes(k.as_bytes())?,
            HeaderValue::from_str(v)?,
        );
    }
    Ok(reqwest::Client::builder()
        .user_agent(concat!("uracle/", env!("CARGO_PKG_VERSION")))
        .default_headers(headers)
        .timeout(Duration::from_secs(opts.timeout_secs))
        .connect_timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(64)
        .build()?)
}

pub async fn content_type_is_hls(client: &reqwest::Client, url: &str) -> Result<bool> {
    let resp = client.head(url).send().await?;
    let hit = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            let v = v.to_ascii_lowercase();
            v.contains("mpegurl") || v.contains("application/x-mpegurl")
        })
        .unwrap_or(false);
    Ok(hit)
}

fn part_path(dest: &Path, i: usize) -> PathBuf {
    let name = dest
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".into());
    dest.with_file_name(format!(".{}.u{:03}", name, i))
}

fn parse_total(length: Option<u64>, content_range: Option<&str>) -> Option<u64> {
    if let Some(cr) = content_range {
        if let Some((_, total)) = cr.rsplit_once('/') {
            if let Ok(n) = total.trim().parse::<u64>() {
                return Some(n);
            }
        }
    }
    length
}

pub async fn download_direct<F>(
    client: &reqwest::Client,
    url: &str,
    requested_dest: &Path,
    opts: &DownloadOptions,
    cancel: Arc<AtomicBool>,
    on_progress: F,
    probe: &Probe,
) -> Result<PathBuf>
where
    F: Fn(Progress) + Send + Sync + 'static,
{
    // Never leave a file with no extension (or a .php / .bin label on a video).
    let dest = format::normalise_direct_dest(requested_dest, probe);
    let cb = Arc::new(on_progress);
    cb(Progress { downloaded: 0, total: None, speed_bps: 0, stage: Stage::Probing });

    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    if dest.exists() && !opts.overwrite {
        return Err(Error::BadResponse(format!(
            "destination already exists: {} (set overwrite=true)",
            dest.display()
        )));
    }

    // One byte probe tells us whether the server supports ranges and the real size.
    let probe_resp = client.get(url).header(RANGE, "bytes=0-0").send().await?;
    let ranged = probe_resp.status() == reqwest::StatusCode::PARTIAL_CONTENT;
    let length = probe_resp
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    let total = parse_total(
        length,
        probe_resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok()),
    );
    drop(probe_resp);

    let downloaded = Arc::new(AtomicU64::new(0));
    let threads = opts.threads.clamp(1, 32);

    let ticker_cancel = cancel.clone();
    let ticker_total = total;
    let ticker_done = downloaded.clone();
    let ticker_cb = cb.clone();
    let ticker = tokio::spawn(async move {
        let mut last = 0u64;
        let mut last_at = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let now = ticker_done.load(Ordering::Relaxed);
            let dt = last_at.elapsed().as_secs_f64().max(0.001);
            let speed = ((now.saturating_sub(last)) as f64 / dt) as u64;
            last = now;
            last_at = Instant::now();
            ticker_cb(Progress {
                downloaded: now,
                total: ticker_total,
                speed_bps: speed,
                stage: Stage::Downloading,
            });
            if ticker_cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(t) = ticker_total {
                if now >= t {
                    break;
                }
            }
        }
    });

    if ranged && total.map(|t| t > 0).unwrap_or(false) {
        let total = total.unwrap();
        let per = (total / threads as u64).max(1);
        let mut ranges = Vec::with_capacity(threads);
        for i in 0..threads {
            let start = i as u64 * per;
            if start >= total {
                break;
            }
            let end = if i + 1 == threads { total - 1 } else { ((i + 1) as u64 * per - 1).min(total - 1) };
            ranges.push((i, start, end));
        }

        let tasks = futures::stream::iter(ranges.into_iter().map(|(i, start, end)| {
            let client = client.clone();
            let url = url.to_string();
            let cancel = cancel.clone();
            let done = downloaded.clone();
            let dest = dest.clone();
            async move {
                let expected = end - start + 1;
                let p = part_path(&dest, i);
                if let Ok(meta) = tokio::fs::metadata(&p).await {
                    if meta.len() == expected {
                        done.fetch_add(expected, Ordering::Relaxed);
                        return Ok::<(), Error>(());
                    }
                }
                let mut file = tokio::fs::File::create(&p).await?;
                let resp = client
                    .get(&url)
                    .header(RANGE, format!("bytes={}-{}", start, end))
                    .send()
                    .await?
                    .error_for_status()?;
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
                Ok(())
            }
        }))
        .buffer_unordered(threads);

        let outcomes: Vec<Result<()>> = tasks.collect().await;
        for o in outcomes {
            o?;
        }

        cb(Progress { downloaded: total, total: Some(total), speed_bps: 0, stage: Stage::Merging });
        let mut out = tokio::fs::File::create(&dest).await?;
        for i in 0..threads {
            let p = part_path(&dest, i);
            if !p.exists() {
                continue;
            }
            let mut src = tokio::fs::File::open(&p).await?;
            tokio::io::copy(&mut src, &mut out).await?;
            let _ = tokio::fs::remove_file(&p).await;
        }
        out.flush().await?;
    } else {
        let mut file = tokio::fs::File::create(&dest).await?;
        let mut stream = client.get(url).send().await?.error_for_status()?.bytes_stream();
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err(Error::Cancelled);
            }
            let chunk = chunk?;
            file.write_all(&chunk[..]).await?;
            downloaded.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        }
        file.flush().await?;
    }

    cb(Progress {
        downloaded: downloaded.load(Ordering::Relaxed),
        total,
        speed_bps: 0,
        stage: Stage::Done,
    });
    ticker.abort();
    Ok(dest)
}

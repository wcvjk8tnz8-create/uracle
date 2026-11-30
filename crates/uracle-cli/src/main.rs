use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uracle_core::{format, DownloadOptions};

fn usage() -> ! {
    eprintln!(concat!(
        "usage: uracle <URL> [options]\n",
        "       uracle --ytdlp <YouTube-URL> [options]\n",
        "\n",
        "  -o, --output PATH      output filename (extension is auto-corrected)\n",
        "  -t, --threads N        parallel connections 1..32 (default 12)\n",
        "      --overwrite        replace existing file\n",
        "      --cookie STR       your own browser Cookie for youtube.com\n",
        "      --po-token STR     optional YouTube po token\n",
        "      --header K=V       extra request header (repeatable)\n",
        "      --audio-url URL    separate DASH audio stream to mux in\n",
        "      --ytdlp URL        call local yt-dlp -j to resolve the real URL\n",
        "\n",
        "YouTube: anonymous player clients are bot-gated. Pass --cookie with\n",
        "your own logged-in browser Cookie, or use --ytdlp (needs yt-dlp installed).\n"
    ));
    std::process::exit(2);
}

/// Let yt-dlp do the JS/po-token puzzle; we only take the resolved URLs and
/// do the fast parallel download + MP4 muxing.
fn ytdlp_resolve(page_url: &str) -> Result<(String, Option<String>, String, String), String> {
    let out = Command::new("yt-dlp")
        .args([
            "-j", "--no-playlist", "--no-warnings",
            "-f", "bv*[ext=mp4]+ba[ext=m4a]/bv*+ba/b[ext=mp4]/b",
            page_url,
        ])
        .output()
        .map_err(|e| format!("cannot run yt-dlp: {} (install yt-dlp or paste a direct URL)", e))?;
    if !out.status.success() {
        return Err(format!(
            "yt-dlp failed: {}",
            String::from_utf8_lossy(&out.stderr).trim().chars().take(400).collect::<String>()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // yt-dlp -j prints one JSON object (possibly multi-line-pretty) per line.
    let v: serde_json::Value = serde_json::from_str(text.trim())
        .map_err(|e| format!("cannot parse yt-dlp JSON: {}", e))?;
    let title = v.get("title").and_then(|x| x.as_str()).unwrap_or("uracle-download").to_string();
    let ext = v.get("ext").and_then(|x| x.as_str()).unwrap_or("mp4").to_string();

    let downloads = v.get("requested_downloads").and_then(|x| x.as_array());
    if let Some(list) = downloads {
        let mut video: Option<String> = None;
        let mut audio: Option<String> = None;
        for d in list {
            let u = d.get("url").and_then(|x| x.as_str()).unwrap_or("").to_string();
            if u.is_empty() { continue; }
            let vcodec = d.get("vcodec").and_then(|x| x.as_str()).unwrap_or("none");
            if vcodec != "none" && video.is_none() { video = Some(u); }
            else if audio.is_none() { audio = Some(u); }
        }
        if let Some(v) = video { return Ok((v, audio, title, ext)); }
    }
    let u = v.get("url").and_then(|x| x.as_str())
        .ok_or_else(|| "yt-dlp JSON has no usable media URL".to_string())?;
    Ok((u.to_string(), None, title, ext))
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") { usage(); }

    let mut url: Option<String> = None;
    let mut ytdlp_url: Option<String> = None;
    let mut audio_url: Option<String> = None;
    let mut out = PathBuf::from("download.mp4");
    let mut opts = DownloadOptions::default();
    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        match a {
            "-o" | "--output" => { if i + 1 < args.len() { out = PathBuf::from(&args[i + 1]); i += 1; } }
            "-t" | "--threads" => { if i + 1 < args.len() { opts.threads = args[i + 1].parse().unwrap_or(12); i += 1; } }
            "--overwrite" => opts.overwrite = true,
            "--cookie" => {
                if i + 1 < args.len() {
                    opts.headers.push(("Cookie".to_string(), args[i + 1].clone()));
                    i += 1;
                }
            }
            "--po-token" => {
                if i + 1 < args.len() {
                    opts.headers.push(("x-uracle-po-token".to_string(), args[i + 1].clone()));
                    i += 1;
                }
            }
            "--header" => {
                if i + 1 < args.len() {
                    if let Some((k, v)) = args[i + 1].split_once('=') {
                        opts.headers.push((k.trim().to_string(), v.trim().to_string()));
                    }
                    i += 1;
                }
            }
            "--audio-url" => { if i + 1 < args.len() { audio_url = Some(args[i + 1].clone()); i += 1; } }
            "--ytdlp" => { if i + 1 < args.len() { ytdlp_url = Some(args[i + 1].clone()); i += 1; } }
            other if other.starts_with('-') => eprintln!("ignored arg: {}", other),
            other => { if url.is_none() { url = Some(other.to_string()); } }
        }
        i += 1;
    }

    // --ytdlp: resolve with the real tool, then let Rust do the fast download.
    if let Some(page) = ytdlp_url {
        match ytdlp_resolve(&page) {
            Ok((v, a, title, ext)) => {
                url = Some(v);
                if a.is_some() { audio_url = a; }
                if out == PathBuf::from("download.mp4") {
                    out = PathBuf::from(format::safe_filename(&title, &ext));
                }
                eprintln!("yt-dlp resolved -> {} (audio: {})", title,
                          if audio_url.is_some() { "separate" } else { "muxed" });
            }
            Err(e) => { eprintln!("error: {}", e); std::process::exit(1); }
        }
    }

    let url = match url {
        Some(u) => u,
        None => usage(),
    };

    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            c.store(true, Ordering::Relaxed);
            eprintln!("\ncancelling...");
        }
    });

    let progress = |p: uracle_core::Progress| {
        let mb = p.downloaded as f64 / 1_048_576.0;
        let pct = p.total
            .map(|t| format!(" {:.1}%", mb * 100.0 / (t as f64 / 1_048_576.0).max(1.0)))
            .unwrap_or_default();
        eprint!("\r{:?}  {:.2} MB  {:.2} MB/s{}   ",
                p.stage, mb, p.speed_bps as f64 / 1_048_576.0, pct);
    };

    let cb = Arc::new(progress);
    let result = if let Some(a) = audio_url {
        // DASH video+audio from yt-dlp / manual input -> one standard MP4.
        let c1 = cb.clone();
        uracle_core::download_media_pair(
            &url, &a, &out, &opts, cancel, move |p| (*c1)(p),
        ).await
    } else {
        let c1 = cb.clone();
        uracle_core::download(&url, &out, &opts, cancel, move |p| (*c1)(p)).await
    };

    match result {
        Ok(o) => {
            eprintln!("\nsaved -> {}  [{}]", o.path.display(), o.format.label());
            if let Some(w) = o.warning { eprintln!("note: {}", w); }
        }
        Err(e) => { eprintln!("\nerror: {}", e); std::process::exit(1); }
    }
}

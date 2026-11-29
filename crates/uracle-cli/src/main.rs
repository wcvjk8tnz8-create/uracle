use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use uracle_core::{DownloadOptions, MediaFormat};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    let mut args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("usage: uracle <URL> [-o output] [-t threads] [--overwrite] [--no-remux]");
        std::process::exit(2);
    }
    let url = args.remove(0);
    let mut out = PathBuf::from("download.bin");
    let mut opts = DownloadOptions::default();
    let mut remux = true;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-o" | "--output" => { if i + 1 < args.len() { out = PathBuf::from(&args[i + 1]); i += 1; } }
            "-t" | "--threads" => { if i + 1 < args.len() { opts.threads = args[i + 1].parse().unwrap_or(12); i += 1; } }
            "--overwrite" => opts.overwrite = true,
            "--no-remux" => remux = false,
            other => eprintln!("ignored arg: {}", other),
        }
        i += 1;
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            c.store(true, std::sync::atomic::Ordering::Relaxed);
            eprintln!("\ncancelling...");
        }
    });

    match uracle_core::download(&url, &out, &opts, cancel, |p| {
        let mb = p.downloaded as f64 / 1_048_576.0;
        let pct = p.total.map(|t| format!(" {:.1}%", mb * 100.0 / (t as f64 / 1_048_576.0).max(1.0))).unwrap_or_default();
        eprint!("\r{:?}  {:.2} MB  {:.2} MB/s{}   ", p.stage, mb, p.speed_bps as f64 / 1_048_576.0, pct);
    })
    .await
    {
        Ok(o) => {
            eprintln!("\nsaved -> {}  [{}]", o.path.display(), o.format.label());
            // FluxDown-style managed post-processing: remux MPEG-TS to MP4
            // when ffmpeg is available, so the file plays everywhere.
            if remux && o.format == MediaFormat::Ts {
                let mp4 = o.path.with_extension("mp4");
                match std::process::Command::new("ffmpeg")
                    .args(["-y", "-loglevel", "error", "-i"])
                    .arg(&o.path)
                    .args(["-c", "copy", "-movflags", "+faststart"])
                    .arg(&mp4)
                    .status()
                {
                    Ok(s) if s.success() => {
                        let _ = std::fs::remove_file(&o.path);
                        eprintln!("remuxed -> {}", mp4.display());
                    }
                    Ok(_) => eprintln!("ffmpeg failed; kept {}", o.path.display()),
                    Err(_) => eprintln!("ffmpeg not found; kept {} (MPEG-TS)", o.path.display()),
                }
            }
        }
        Err(e) => { eprintln!("\nerror: {}", e); std::process::exit(1); }
    }
}

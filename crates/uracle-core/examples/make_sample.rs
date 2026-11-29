//! Generates a small synthetic TS -> standard MP4 file for CI container checks.
//! Usage: cargo run -p uracle-core --example make_sample -- /tmp/sample.mp4

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "/tmp/uracle-sample.mp4".to_string());
    let ts = uracle_core::remux::synthetic_sample_ts();
    let mp4 = uracle_core::remux::ts_bytes_to_mp4(&ts)
        .expect("synthetic TS must remux");
    uracle_core::remux::validate_mp4(&mp4).expect("generated MP4 must be valid");
    std::fs::write(&out, &mp4).expect("write sample");
    println!("wrote {} ({} bytes)", out, mp4.len());
}

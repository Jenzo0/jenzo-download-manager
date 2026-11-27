//! Command-line downloader for benchmarks and manual testing.
//!
//! ```text
//! cargo run --release -p jenzo-engine --example jenzo-get -- <url> [-c N] [-o DIR]
//!     [--limit RATE] [--sha256 HEX | --sha512 HEX | --blake3 HEX]
//!     [--metalink FILE] [--bind IP_OR_IFACE] [--no-adaptive] [--json]
//!     [--http2|--http3] [--hls|--dash] [--no-remux]
//! ```
//! `--http3` needs `--features http3` and `RUSTFLAGS="--cfg reqwest_unstable"`.
//! `RATE` accepts K/M/G suffixes (bytes per second, binary multiples).

use std::net::IpAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use jenzo_engine::{
    ChecksumAlgo, DownloadEvent, DownloadHandle, DownloadRequest, Engine, EngineConfig,
    ExpectedChecksum, HttpPreference, MediaKind, MediaRequest, Url, parse_metalink,
    resolve_local_address,
};

struct Args {
    url: Option<Url>,
    metalink: Option<PathBuf>,
    connections: u8,
    dir: PathBuf,
    limit: u64,
    checksum: Option<ExpectedChecksum>,
    http: HttpPreference,
    media: Option<MediaKind>,
    remux: bool,
    adaptive: bool,
    bind: Option<IpAddr>,
    json: bool,
}

fn parse_rate(s: &str) -> Result<u64, String> {
    let s = s.trim();
    let (num, mult) = match s.chars().last().map(|c| c.to_ascii_uppercase()) {
        Some('K') => (&s[..s.len() - 1], 1u64 << 10),
        Some('M') => (&s[..s.len() - 1], 1 << 20),
        Some('G') => (&s[..s.len() - 1], 1 << 30),
        _ => (s, 1),
    };
    num.parse::<f64>()
        .map(|n| (n * mult as f64) as u64)
        .map_err(|_| format!("bad rate {s:?}"))
}

fn parse_args() -> Result<Args, String> {
    let usage = "usage: jenzo-get (<url> | --metalink FILE) [-c N] [-o DIR] [--limit RATE] [--sha256 HEX | --sha512 HEX | --blake3 HEX] [--bind IP_OR_IFACE] [--no-adaptive] [--json] [--http2|--http3] [--hls|--dash] [--no-remux]";
    let mut a = Args {
        url: None,
        metalink: None,
        connections: 8,
        dir: PathBuf::from("."),
        limit: 0,
        checksum: None,
        http: HttpPreference::Http1Only,
        media: None,
        remux: true,
        adaptive: true,
        bind: None,
        json: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| {
            it.next()
                .ok_or_else(|| format!("{name} needs a value\n{usage}"))
        };
        match arg.as_str() {
            "-c" | "--connections" => a.connections = value("-c")?.parse().map_err(|_| "bad -c")?,
            "-o" | "--output" => a.dir = PathBuf::from(value("-o")?),
            "--limit" => a.limit = parse_rate(&value("--limit")?)?,
            "--sha256" => {
                a.checksum = Some(ExpectedChecksum {
                    algo: ChecksumAlgo::Sha256,
                    hex: value("--sha256")?,
                });
            }
            "--sha512" => {
                a.checksum = Some(ExpectedChecksum {
                    algo: ChecksumAlgo::Sha512,
                    hex: value("--sha512")?,
                });
            }
            "--blake3" => {
                a.checksum = Some(ExpectedChecksum {
                    algo: ChecksumAlgo::Blake3,
                    hex: value("--blake3")?,
                });
            }
            "--metalink" => a.metalink = Some(PathBuf::from(value("--metalink")?)),
            "--bind" => {
                let spec = value("--bind")?;
                a.bind = Some(resolve_local_address(&spec).map_err(|e| e.to_string())?);
            }
            "--no-adaptive" => a.adaptive = false,
            "--json" => a.json = true,
            "--http2" => a.http = HttpPreference::Auto,
            "--http3" => a.http = HttpPreference::Http3Experimental,
            "--hls" => a.media = Some(MediaKind::Hls),
            "--dash" => a.media = Some(MediaKind::Dash),
            "--no-remux" => a.remux = false,
            "-h" | "--help" => return Err(usage.into()),
            s if s.starts_with('-') => return Err(format!("unknown option {s}\n{usage}")),
            s => a.url = Some(Url::parse(s).map_err(|e| format!("bad URL: {e}"))?),
        }
    }
    if a.url.is_none() && a.metalink.is_none() {
        return Err(usage.into());
    }
    Ok(a)
}

fn human(bytes: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    format!("{v:.2} {}", UNITS[u])
}

async fn progress(
    h: DownloadHandle,
    quiet: bool,
    peak_speed: Arc<AtomicU64>,
    peak_conns: Arc<AtomicU32>,
) {
    let mut events = h.events();
    let printer = h.clone();
    let ps = peak_speed.clone();
    let pc = peak_conns.clone();
    let ticker = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let s = printer.snapshot();
            ps.fetch_max(s.speed, Ordering::Relaxed);
            pc.fetch_max(s.active_connections, Ordering::Relaxed);
            if !quiet {
                let pct = s
                    .total
                    .filter(|t| *t > 0)
                    .map(|t| format!("{:5.1}%", s.downloaded as f64 * 100.0 / t as f64));
                eprint!(
                    "\r{:?} {} {} / {}  {}/s  conns {}/{}  eta {}      ",
                    s.state,
                    pct.unwrap_or_else(|| "  ?  ".into()),
                    human(s.downloaded as f64),
                    s.total.map_or("?".into(), |t| human(t as f64)),
                    human(s.speed as f64),
                    s.active_connections,
                    s.target_connections,
                    s.eta.map_or("?".into(), |e| format!("{}s", e.as_secs())),
                );
            }
        }
    });
    while let Ok(ev) = events.recv().await {
        match ev {
            DownloadEvent::Probed(p) if !quiet => eprintln!(
                "\nprobed: {} size={:?} resumable={} final_url={}",
                p.file_name, p.size, p.resumable, p.final_url
            ),
            DownloadEvent::ServerLimitDetected { connections } if !quiet => {
                eprintln!("\nserver connection limit detected: {connections}")
            }
            DownloadEvent::Retrying {
                reason,
                attempt,
                delay,
            } if !quiet => {
                eprintln!("\nretry #{attempt} in {delay:?}: {reason}")
            }
            DownloadEvent::Completed(_) | DownloadEvent::Failed { .. } => break,
            _ => {}
        }
    }
    ticker.abort();
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let cfg = EngineConfig {
        adaptive_connections: args.adaptive,
        local_address: args.bind,
        ..EngineConfig::default()
    };
    let engine = Engine::new(cfg);
    let started = Instant::now();
    let handle = match (&args.metalink, args.media) {
        (Some(path), _) => {
            let xml = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("failed to read metalink {}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            };
            let doc = match parse_metalink(&xml) {
                Ok(d) => d,
                Err(e) => {
                    eprintln!("invalid metalink: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let Some(mut req) = doc.files[0].to_download_request(&args.dir) else {
                eprintln!("metalink file entry has no supported URLs");
                return ExitCode::FAILURE;
            };
            req.connections = args.connections;
            req.speed_limit = args.limit;
            req.http = args.http;
            if let Some(c) = args.checksum {
                req.checksum = Some(c);
            }
            req.local_address = args.bind;
            engine.start(req, None, vec![])
        }
        (None, Some(kind)) => {
            let mut req = MediaRequest::new(args.url.clone().expect("validated"), &args.dir);
            req.kind = kind;
            req.connections = args.connections;
            req.speed_limit = args.limit;
            req.remux = args.remux;
            engine.start_media(req, None, vec![])
        }
        (None, None) => {
            let mut req = DownloadRequest::new(args.url.clone().expect("validated"), &args.dir);
            req.connections = args.connections;
            req.speed_limit = args.limit;
            req.http = args.http;
            req.checksum = args.checksum;
            req.local_address = args.bind;
            engine.start(req, None, vec![])
        }
    };
    let peak_speed = Arc::new(AtomicU64::new(0));
    let peak_conns = Arc::new(AtomicU32::new(0));
    let watcher = tokio::spawn(progress(
        handle.clone(),
        args.json,
        peak_speed.clone(),
        peak_conns.clone(),
    ));
    let result = handle.wait().await;
    let _ = watcher.await;
    if !args.json {
        eprintln!();
    }
    match result {
        Ok(done) => {
            let secs = started.elapsed().as_secs_f64();
            let avg_bps = if secs > 0.0 {
                (done.transferred as f64 / secs) as u64
            } else {
                0
            };
            if args.json {
                let out = serde_json::json!({
                    "ok": true,
                    "path": done.path.display().to_string(),
                    "size": done.size,
                    "transferred": done.transferred,
                    "elapsed_secs": secs,
                    "avg_bps": avg_bps,
                    "peak_bps": peak_speed.load(Ordering::Relaxed).max(avg_bps),
                    "peak_connections": peak_conns.load(Ordering::Relaxed),
                    "requested_connections": args.connections,
                    "adaptive": args.adaptive,
                    "checksum_ok": done.checksum_ok,
                });
                println!("{out}");
            } else {
                println!(
                    "saved {} ({})",
                    done.path.display(),
                    human(done.size as f64)
                );
                println!(
                    "time {secs:.2}s, average {}/s ({:.1} Mbit/s), connections requested {}",
                    human(done.transferred as f64 / secs),
                    done.transferred as f64 * 8.0 / secs / 1e6,
                    args.connections
                );
                if let Some(ok) = done.checksum_ok {
                    println!("checksum verified: {ok}");
                }
                if let Some(w) = done.warning {
                    println!("note: {w}");
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            if args.json {
                let out = serde_json::json!({
                    "ok": false,
                    "error": e.to_string(),
                    "user_message": e.user_message(),
                });
                println!("{out}");
            } else {
                eprintln!("failed: {e} — {}", e.user_message());
            }
            ExitCode::FAILURE
        }
    }
}

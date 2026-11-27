//! HTTP(S) downloads.

pub(crate) mod auth;
pub(crate) mod client;
pub(crate) mod download;
pub(crate) mod fetcher;
pub(crate) mod remote;

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use url::Url;

use crate::error::EngineError;
use crate::request::HttpMethod;
use crate::segmented::table::WorkerId;
use auth::AuthState;
use client::ClientSpec;

/// Initial bench duration for a failing mirror (doubles on consecutive failures up to 5 min).
const MIRROR_BENCH_BASE: Duration = Duration::from_secs(30);
/// Maximum bench duration for a failing mirror.
const MIRROR_BENCH_MAX: Duration = Duration::from_secs(300);
/// Primary temporary bench duration when healthy validated mirrors exist and primary repeatedly fails.
const PRIMARY_FAILOVER_BENCH: Duration = Duration::from_secs(15);
/// EWMA smoothing factor for per-source latency and throughput updates.
const SOURCE_EWMA_ALPHA: f64 = 0.30;

/// Which source a URL came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceRef {
    Primary,
    Mirror(usize),
}

#[derive(Debug, Default, Clone)]
struct SourceMetrics {
    /// Smoothed TTFB latency in milliseconds (`0.0` = not yet measured).
    latency_ms: f64,
    /// Smoothed transfer speed in bytes/sec (`0.0` = not yet measured).
    throughput_bps: f64,
    /// Number of completed stream throughput samples.
    samples: u32,
    /// Active streams currently pulling bytes from this source.
    active: usize,
    /// Consecutive failures (resets on any successful response).
    failures: u32,
    benched_until: Option<Instant>,
}

impl SourceMetrics {
    fn is_benched(&self, now: Instant) -> bool {
        self.benched_until.is_some_and(|t| now < t)
    }

    fn record_latency(&mut self, rtt: Duration) {
        let ms = (rtt.as_secs_f64() * 1000.0).max(0.1);
        if self.latency_ms <= 0.0 {
            self.latency_ms = ms;
        } else {
            self.latency_ms += SOURCE_EWMA_ALPHA * (ms - self.latency_ms);
        }
        self.failures = 0;
    }

    fn record_transfer(&mut self, bytes: u64, elapsed: Duration) {
        if bytes < 16 * 1024 || elapsed < Duration::from_millis(2) {
            return;
        }
        let bps = bytes as f64 / elapsed.as_secs_f64();
        if self.throughput_bps <= 0.0 {
            self.throughput_bps = bps;
        } else {
            self.throughput_bps += SOURCE_EWMA_ALPHA * (bps - self.throughput_bps);
        }
        self.samples = self.samples.saturating_add(1);
        self.failures = 0;
    }

    /// Higher score = preferred source. Divides base performance by `(1 + active)` so multiple
    /// concurrent workers spread proportionally to each mirror's measured throughput.
    fn score(&self) -> f64 {
        let base = if self.throughput_bps > 0.0 {
            // Mild latency tie-breaker alongside real measured throughput.
            let lat_factor = 1.0 / (1.0 + (self.latency_ms / 2000.0));
            self.throughput_bps * lat_factor
        } else if self.latency_ms > 0.0 {
            // Before throughput data arrives, favor lower TTFB latency.
            10_000_000.0 / (self.latency_ms + 5.0)
        } else {
            1_000_000.0
        };
        let penalty = 1.0 / (1.0 + self.failures as f64);
        (base * penalty) / (1.0 + self.active as f64)
    }
}

#[derive(Debug)]
struct Mirror {
    url: Url,
    final_url: Option<Url>,
    validated: bool,
    metrics: SourceMetrics,
}

#[derive(Debug)]
struct SourcesInner {
    original: Url,
    final_url: Option<Url>,
    primary: SourceMetrics,
    primary_first_byte: Option<u8>,
    mirrors: Vec<Mirror>,
}

/// Primary URL (+ its redirect target) and validated mirrors; workers are routed using EWMA
/// latency/throughput ranking with automatic load-balancing and failure benching.
#[derive(Debug)]
pub(crate) struct Sources {
    inner: Mutex<SourcesInner>,
}

impl Sources {
    pub(crate) fn new(original: Url, final_url: Option<Url>, mirrors: &[Url]) -> Self {
        Self {
            inner: Mutex::new(SourcesInner {
                original,
                final_url,
                primary: SourceMetrics::default(),
                primary_first_byte: None,
                mirrors: mirrors
                    .iter()
                    .map(|u| Mirror {
                        url: u.clone(),
                        final_url: None,
                        validated: false,
                        metrics: SourceMetrics::default(),
                    })
                    .collect(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SourcesInner> {
        self.inner.lock().expect("sources lock")
    }

    fn metrics_mut(g: &mut SourcesInner, src: SourceRef) -> Option<&mut SourceMetrics> {
        match src {
            SourceRef::Primary => Some(&mut g.primary),
            SourceRef::Mirror(i) => g.mirrors.get_mut(i).map(|m| &mut m.metrics),
        }
    }

    /// Picks the highest-ranked usable source for a worker: `(source, url, url_is_redirect_target)`.
    pub(crate) fn pick(&self, worker: WorkerId) -> (SourceRef, Url, bool) {
        let g = self.lock();
        let now = Instant::now();
        let mut candidates: Vec<(SourceRef, &SourceMetrics)> =
            Vec::with_capacity(g.mirrors.len() + 1);

        let usable_mirrors: Vec<(usize, &Mirror)> = g
            .mirrors
            .iter()
            .enumerate()
            .filter(|(_, m)| m.validated && !m.metrics.is_benched(now))
            .collect();

        // Include Primary unless it is temporarily benched AND at least one healthy mirror exists.
        if !g.primary.is_benched(now) || usable_mirrors.is_empty() {
            candidates.push((SourceRef::Primary, &g.primary));
        }
        for (i, m) in usable_mirrors {
            candidates.push((SourceRef::Mirror(i), &m.metrics));
        }

        let chosen = if candidates.len() == 1 {
            candidates[0].0
        } else {
            let any_measured = candidates
                .iter()
                .any(|(_, m)| m.throughput_bps > 0.0 || m.latency_ms > 0.0 || m.active > 0);
            if !any_measured {
                // Before any telemetry exists, spread workers deterministically across all sources.
                candidates[worker as usize % candidates.len()].0
            } else if let Some((unexplored, _)) = candidates
                .iter()
                .find(|(_, m)| m.samples == 0 && m.active == 0)
            {
                // Newly validated mirror gets a single exploration request so its true throughput
                // is measured immediately instead of starving behind Primary.
                *unexplored
            } else {
                // Rank by EWMA score / (1 + active); break near-ties via worker slot.
                let best_score = candidates
                    .iter()
                    .map(|(_, m)| m.score())
                    .fold(f64::NEG_INFINITY, f64::max);
                let tied: Vec<SourceRef> = candidates
                    .iter()
                    .filter(|(_, m)| m.score() >= best_score * 0.98)
                    .map(|(s, _)| *s)
                    .collect();
                tied[worker as usize % tied.len()]
            }
        };

        match chosen {
            SourceRef::Primary => match &g.final_url {
                Some(f) => (SourceRef::Primary, f.clone(), true),
                None => (SourceRef::Primary, g.original.clone(), false),
            },
            SourceRef::Mirror(i) => {
                let m = &g.mirrors[i];
                match &m.final_url {
                    Some(f) => (SourceRef::Mirror(i), f.clone(), true),
                    None => (SourceRef::Mirror(i), m.url.clone(), false),
                }
            }
        }
    }

    pub(crate) fn original(&self) -> Url {
        self.lock().original.clone()
    }

    pub(crate) fn final_url(&self) -> Option<Url> {
        self.lock().final_url.clone()
    }

    /// Records the redirect target of a source (only when it differs from the source URL).
    pub(crate) fn on_redirected(&self, src: SourceRef, final_url: &Url) {
        let mut g = self.lock();
        match src {
            SourceRef::Primary => {
                if *final_url != g.original {
                    g.final_url = Some(final_url.clone());
                }
            }
            SourceRef::Mirror(i) => {
                if let Some(m) = g.mirrors.get_mut(i)
                    && *final_url != m.url
                {
                    m.final_url = Some(final_url.clone());
                }
            }
        }
    }

    /// Forgets an expired redirect target so the next request goes to the original URL.
    pub(crate) fn drop_final(&self, src: SourceRef) {
        let mut g = self.lock();
        match src {
            SourceRef::Primary => g.final_url = None,
            SourceRef::Mirror(i) => {
                if let Some(m) = g.mirrors.get_mut(i) {
                    m.final_url = None;
                }
            }
        }
    }

    /// Marks an active stream opened on `src` (must be paired with [`Sources::release_stream`]).
    pub(crate) fn acquire_stream(&self, src: SourceRef) {
        let mut g = self.lock();
        if let Some(m) = Self::metrics_mut(&mut g, src) {
            m.active = m.active.saturating_add(1);
        }
    }

    /// Releases an active stream on `src` and updates its EWMA throughput.
    pub(crate) fn release_stream(&self, src: SourceRef, bytes: u64, elapsed: Duration) {
        let mut g = self.lock();
        if let Some(m) = Self::metrics_mut(&mut g, src) {
            m.active = m.active.saturating_sub(1);
            m.record_transfer(bytes, elapsed);
        }
    }

    /// Records a measured TTFB latency for `src`.
    pub(crate) fn record_latency(&self, src: SourceRef, rtt: Duration) {
        let mut g = self.lock();
        if let Some(m) = Self::metrics_mut(&mut g, src) {
            m.record_latency(rtt);
        }
    }

    /// Takes a failing mirror (or degraded primary when healthy mirrors exist) out of rotation.
    pub(crate) fn bench(&self, src: SourceRef) {
        let mut g = self.lock();
        let now = Instant::now();
        match src {
            SourceRef::Mirror(i) => {
                if let Some(m) = g.mirrors.get_mut(i) {
                    let shift = m.metrics.failures.min(4);
                    m.metrics.failures = m.metrics.failures.saturating_add(1);
                    let wait = MIRROR_BENCH_BASE
                        .saturating_mul(1u32 << shift)
                        .min(MIRROR_BENCH_MAX);
                    m.metrics.benched_until = Some(now + wait);
                }
            }
            SourceRef::Primary => {
                g.primary.failures = g.primary.failures.saturating_add(1);
                let has_healthy_mirror = g
                    .mirrors
                    .iter()
                    .any(|m| m.validated && !m.metrics.is_benched(now));
                if has_healthy_mirror && g.primary.failures >= 2 {
                    g.primary.benched_until = Some(now + PRIMARY_FAILOVER_BENCH);
                }
            }
        }
    }

    /// Records the primary file's first byte (offset 0) for mirror byte-parity verification.
    pub(crate) fn set_primary_first_byte(&self, byte: u8) {
        let mut g = self.lock();
        if g.primary_first_byte.is_none() {
            g.primary_first_byte = Some(byte);
        }
    }

    /// Returns the primary file's first byte if known.
    pub(crate) fn primary_first_byte(&self) -> Option<u8> {
        self.lock().primary_first_byte
    }

    /// Marks a mirror as validated (same size and byte parity as primary) with optional initial
    /// measured probe latency.
    #[cfg(test)]
    pub(crate) fn validate_mirror(&self, i: usize, final_url: Option<Url>) {
        self.validate_mirror_with_latency(i, final_url, None);
    }

    /// Marks a mirror as validated and seeds its EWMA latency from the validation probe.
    pub(crate) fn validate_mirror_with_latency(
        &self,
        i: usize,
        final_url: Option<Url>,
        rtt: Option<Duration>,
    ) {
        if let Some(m) = self.lock().mirrors.get_mut(i) {
            m.validated = true;
            m.final_url = final_url.filter(|f| *f != m.url);
            if let Some(rtt) = rtt {
                m.metrics.record_latency(rtt);
            }
        }
    }

    pub(crate) fn mirror_urls(&self) -> Vec<Url> {
        self.lock().mirrors.iter().map(|m| m.url.clone()).collect()
    }

    /// Whether `url` is on the site of the download's own link or of one of its mirrors (not
    /// on a server one of them redirected to).
    pub(crate) fn is_own_site(&self, url: &Url) -> bool {
        let g = self.lock();
        let origin = url.origin();
        g.original.origin() == origin || g.mirrors.iter().any(|m| m.url.origin() == origin)
    }

    /// Replaces the primary URL (change_url).
    pub(crate) fn replace_primary(&self, url: Url, final_url: Option<Url>) {
        let mut g = self.lock();
        g.final_url = final_url.filter(|f| *f != url);
        g.original = url;
        g.primary = SourceMetrics::default();
    }
}

/// Validators every ranged response must match.
#[derive(Debug, Clone, Default)]
pub(crate) struct Validators {
    pub total: Option<u64>,
    pub etag: Option<String>,
    /// Byte ranges work (multi-connection mode).
    pub ranged: bool,
}

/// Per-download HTTP context shared by its fetchers.
pub(crate) struct HttpCtx {
    pub spec: ClientSpec,
    pub method: HttpMethod,
    pub body: Option<String>,
    pub headers: HeaderMap,
    pub auth: AuthState,
    pub sources: Sources,
    pub validators: Mutex<Validators>,
    /// A successful response was received (403/410 afterwards mean an expired link).
    pub probed: AtomicBool,
    /// See [`crate::DownloadRequest::expect_file`].
    pub expect_file: bool,
    pub source_generation: Arc<AtomicU64>,
    /// See [`crate::DownloadRequest::window`].
    pub window: Option<(u64, u64)>,
}

impl HttpCtx {
    pub(crate) fn validators(&self) -> Validators {
        self.validators.lock().expect("validators lock").clone()
    }

    pub(crate) fn set_validators(&self, v: Validators) {
        *self.validators.lock().expect("validators lock") = v;
    }

    pub(crate) fn mark_probed(&self) {
        self.probed.store(true, Ordering::Release);
    }

    pub(crate) fn was_probed(&self) -> bool {
        self.probed.load(Ordering::Acquire)
    }
}

/// Builds the static request headers (custom headers, cookies, referer, identity encoding).
pub(crate) fn base_headers(
    custom: &[(String, String)],
    cookies: Option<&str>,
    referer: Option<&str>,
) -> Result<HeaderMap, EngineError> {
    let mut h = HeaderMap::new();
    let invalid = |m: String| EngineError::InvalidUrl {
        message: format!("header {m}"),
    };
    for (k, v) in custom {
        if k.contains(['\r', '\n', '\0']) || v.contains(['\r', '\n', '\0']) {
            return Err(invalid(k.clone()));
        }
        let name = HeaderName::from_bytes(k.trim().as_bytes()).map_err(|_| invalid(k.clone()))?;
        // Hop-by-hop / engine-managed headers are ignored.
        if matches!(
            name.as_str(),
            "range"
                | "if-range"
                | "accept-encoding"
                | "host"
                | "content-length"
                | "connection"
                | "proxy-connection"
                | "keep-alive"
                | "te"
                | "upgrade"
                | "transfer-encoding"
        ) {
            continue;
        }
        h.append(
            name,
            HeaderValue::from_str(v.trim()).map_err(|_| invalid(k.clone()))?,
        );
    }
    if let Some(c) = cookies.filter(|c| !c.is_empty()) {
        if c.contains(['\r', '\n', '\0']) {
            return Err(invalid("Cookie".into()));
        }
        h.insert(
            reqwest::header::COOKIE,
            HeaderValue::from_str(c).map_err(|_| invalid("Cookie".into()))?,
        );
    }
    if let Some(r) = referer.filter(|r| !r.is_empty()) {
        if r.contains(['\r', '\n', '\0']) {
            return Err(invalid("Referer".into()));
        }
        h.insert(
            reqwest::header::REFERER,
            HeaderValue::from_str(r).map_err(|_| invalid("Referer".into()))?,
        );
    }
    // Ranges apply to the encoded representation; never let a proxy/server compress.
    h.insert(
        reqwest::header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    if !h.contains_key(reqwest::header::ACCEPT) {
        h.insert(reqwest::header::ACCEPT, HeaderValue::from_static("*/*"));
    }
    Ok(h)
}

/// `Content-Range: bytes a-b/total` → `(a, b, total)`; total `None` for `*`.
pub(crate) fn parse_content_range(v: &str) -> Option<(u64, u64, Option<u64>)> {
    let rest = v.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (a, b) = range.trim().split_once('-')?;
    let (a, b): (u64, u64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    if b < a {
        return None;
    }
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().ok()?),
    };
    Some((a, b, total))
}

/// `Content-Range: bytes */total` of a 416 response.
pub(crate) fn parse_unsatisfied_range(v: &str) -> Option<u64> {
    v.trim()
        .strip_prefix("bytes")?
        .trim_start()
        .strip_prefix("*/")?
        .trim()
        .parse()
        .ok()
}

/// A strong (non-weak) ETag usable for `If-Range`.
pub(crate) fn strong_etag(etag: Option<&str>) -> Option<&str> {
    etag.filter(|e| !e.starts_with("W/") && e.starts_with('"'))
}

/// `Retry-After` in seconds (HTTP-date values are ignored).
pub(crate) fn retry_after(h: &HeaderMap) -> Option<Duration> {
    h.get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()
        .map(Duration::from_secs)
}

pub(crate) fn header_string(h: &HeaderMap, name: reqwest::header::HeaderName) -> Option<String> {
    h.get(name)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_parsing() {
        assert_eq!(
            parse_content_range("bytes 0-99/1000"),
            Some((0, 99, Some(1000)))
        );
        assert_eq!(parse_content_range("bytes 5-5/*"), Some((5, 5, None)));
        assert_eq!(parse_content_range("bytes 9-5/10"), None);
        assert_eq!(parse_content_range("items 0-1/2"), None);
        assert_eq!(parse_unsatisfied_range("bytes */0"), Some(0));
        assert_eq!(parse_unsatisfied_range("bytes */77"), Some(77));
        assert_eq!(strong_etag(Some("\"a\"")), Some("\"a\""));
        assert_eq!(strong_etag(Some("W/\"a\"")), None);
    }

    #[test]
    fn headers_and_sources() {
        let h = base_headers(
            &[
                ("X-Test".into(), "1".into()),
                ("Range".into(), "bytes=1-".into()),
            ],
            Some("a=b"),
            Some("http://ref/"),
        )
        .unwrap();
        assert_eq!(h["x-test"], "1");
        assert!(!h.contains_key("range"));
        assert_eq!(h["cookie"], "a=b");
        assert_eq!(h["accept-encoding"], "identity");
        assert!(base_headers(&[("bad header".into(), "x".into())], None, None).is_err());
        assert!(base_headers(&[("X-Inj".into(), "ok\r\nEvil: 1".into())], None, None).is_err());
        assert!(base_headers(&[], Some("a=1\r\nX-Bad: 1"), None).is_err());
        assert!(base_headers(&[], None, Some("https://a\nEvil: 1")).is_err());

        let p = Url::parse("http://p/a").unwrap();
        let m = Url::parse("http://m/a").unwrap();
        let s = Sources::new(p.clone(), None, std::slice::from_ref(&m));
        // Unvalidated mirrors are not used.
        assert_eq!(s.pick(1).0, SourceRef::Primary);
        s.validate_mirror(0, None);
        assert_eq!(s.pick(0).0, SourceRef::Primary);
        assert_eq!(s.pick(1), (SourceRef::Mirror(0), m.clone(), false));
        s.bench(SourceRef::Mirror(0));
        assert_eq!(s.pick(1).0, SourceRef::Primary);
        let f = Url::parse("http://cdn/a?sig=1").unwrap();
        s.on_redirected(SourceRef::Primary, &f);
        assert_eq!(s.pick(0), (SourceRef::Primary, f, true));
        s.drop_final(SourceRef::Primary);
        assert_eq!(s.pick(0), (SourceRef::Primary, p, false));
    }

    #[test]
    fn ranked_mirrors_prefer_higher_ewma_throughput_and_failover() {
        let p = Url::parse("https://primary.example/file.bin").unwrap();
        let slow = Url::parse("https://slow.example/file.bin").unwrap();
        let fast = Url::parse("https://fast.example/file.bin").unwrap();
        let s = Sources::new(p, None, &[slow, fast]);
        s.validate_mirror_with_latency(0, None, Some(Duration::from_millis(250)));
        s.validate_mirror_with_latency(1, None, Some(Duration::from_millis(15)));

        // Seed real throughput samples on all three sources.
        s.record_latency(SourceRef::Primary, Duration::from_millis(80));
        s.release_stream(SourceRef::Primary, 2 * (1 << 20), Duration::from_secs(1)); // 2 MiB/s
        s.release_stream(SourceRef::Mirror(0), 512 * 1024, Duration::from_secs(1)); // 0.5 MiB/s
        s.release_stream(SourceRef::Mirror(1), 20 * (1 << 20), Duration::from_secs(1)); // 20 MiB/s

        // Fastest mirror (20 MiB/s) should be chosen first!
        assert_eq!(s.pick(0).0, SourceRef::Mirror(1));

        // Even with 1 active worker on Mirror(1) (effective 10 MiB/s), it still beats Primary (2 MiB/s).
        s.acquire_stream(SourceRef::Mirror(1));
        assert_eq!(s.pick(1).0, SourceRef::Mirror(1));

        // If Mirror(1) is benched, Primary (2 MiB/s) beats Slow Mirror(0) (0.5 MiB/s).
        s.bench(SourceRef::Mirror(1));
        assert_eq!(s.pick(2).0, SourceRef::Primary);

        // If Primary fails twice consecutively, failover automatically routes to Mirror(0).
        s.bench(SourceRef::Primary);
        s.bench(SourceRef::Primary);
        assert_eq!(s.pick(3).0, SourceRef::Mirror(0));
    }
}

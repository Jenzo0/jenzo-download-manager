//! Automation Center: unified download rules, time-window bandwidth schedules,
//! pure-Rust RSS/Atom feed auto-downloader, SSRF-hardened post-download webhooks,
//! and bounded execution history log.

use std::collections::{HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, anyhow};
use chrono::{Datelike, NaiveDateTime, NaiveTime};
use quick_xml::{Reader, XmlVersion, events::Event};
use regex::RegexBuilder;
use serde::{Deserialize, Serialize};
use url::Url;

const MAX_REGEX_SIZE: usize = 64 * 1024;
const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
const MAX_LOG_ENTRIES: usize = 200;
const WEBHOOK_TIMEOUT: Duration = Duration::from_secs(10);

/// Unified automation rule matching incoming downloads by domain, extension, filename regex, or size.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// Match URL host (exact or subdomain suffix, e.g. `github.com`). Empty = any host.
    pub domains: Vec<String>,
    /// Match file extensions (case-insensitive, without leading dot). Empty = any extension.
    pub extensions: Vec<String>,
    /// Optional safe regex matched against filename (bounded to 64 KiB compiled size).
    pub filename_regex: Option<String>,
    /// Optional inclusive minimum file size in bytes.
    pub min_size_bytes: Option<u64>,
    /// Optional inclusive maximum file size in bytes.
    pub max_size_bytes: Option<u64>,
    // --- Actions ---
    pub save_dir: Option<PathBuf>,
    pub category: Option<String>,
    pub queue_id: Option<String>,
    pub connections: Option<u8>,
    pub speed_limit_bps: Option<u64>,
    pub auto_extract: Option<bool>,
    /// Optional HTTPS webhook fired when a matching download finishes.
    pub webhook_url: Option<String>,
}

/// Time-window global bandwidth schedule (supports overnight wrap such as `23:00` → `07:00`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct BandwidthSchedule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// `HH:MM` 24-hour local time.
    pub start_time: String,
    /// `HH:MM` 24-hour local time.
    pub end_time: String,
    /// ISO weekdays `1..=7` (Mon..Sun); empty = every day.
    pub days: Vec<u8>,
    /// Speed limit in bytes/sec during this window (`0` = unlimited).
    pub speed_limit_bps: u64,
}

/// Periodic RSS 2.0 / Atom feed subscription rule.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct RssFeedRule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    pub feed_url: String,
    /// Optional safe regex filter applied to item title or URL.
    pub filter_regex: Option<String>,
    pub save_dir: Option<PathBuf>,
    pub queue_id: Option<String>,
    /// Poll interval in minutes (clamped to `[5, 1440]`).
    pub poll_interval_mins: u32,
    pub auto_start: bool,
}

/// Top-level Automation settings stored inside [`crate::settings::Settings`].
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct AutomationSettings {
    pub rules: Vec<AutomationRule>,
    pub bandwidth_schedules: Vec<BandwidthSchedule>,
    pub rss_feeds: Vec<RssFeedRule>,
    /// Optional global post-download webhook URL (HTTPS only unless explicitly allowed).
    pub default_webhook_url: String,
    /// Security guard: keep `false` unless intentionally calling a local/LAN webhook receiver.
    pub allow_private_webhooks: bool,
    /// Security guard: keep `false` unless intentionally polling a private/LAN RSS feed.
    pub allow_private_rss: bool,
}

/// Inputs tested against [`AutomationRule`]s when a download is added.
#[derive(Debug, Clone)]
pub struct RuleInput<'a> {
    pub url: &'a str,
    pub file_name: &'a str,
    pub size: Option<u64>,
}

/// Result of matching the first enabled [`AutomationRule`].
#[derive(Debug, Clone, PartialEq)]
pub struct RuleMatch {
    pub rule_id: String,
    pub rule_name: String,
    pub save_dir: Option<PathBuf>,
    pub category: Option<String>,
    pub queue_id: Option<String>,
    pub connections: Option<u8>,
    pub speed_limit_bps: Option<u64>,
    pub auto_extract: Option<bool>,
    pub webhook_url: Option<String>,
}

/// Evaluates rules in order and returns the first matching enabled rule.
pub fn evaluate_rules(rules: &[AutomationRule], input: &RuleInput<'_>) -> Option<RuleMatch> {
    let host = Url::parse(input.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .unwrap_or_default();
    let ext = std::path::Path::new(input.file_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    for r in rules {
        if !r.enabled {
            continue;
        }
        if !r.domains.is_empty() {
            let domain_ok = r.domains.iter().any(|d| {
                let d = d.trim().to_ascii_lowercase();
                !d.is_empty() && (host == d || host.ends_with(&format!(".{d}")))
            });
            if !domain_ok {
                continue;
            }
        }
        if !r.extensions.is_empty() {
            let ext_ok = r
                .extensions
                .iter()
                .any(|e| e.trim().trim_start_matches('.').eq_ignore_ascii_case(&ext));
            if !ext_ok {
                continue;
            }
        }
        if let Some(min_sz) = r.min_size_bytes
            && input.size.is_none_or(|sz| sz < min_sz)
        {
            continue;
        }
        if let Some(max_sz) = r.max_size_bytes
            && input.size.is_none_or(|sz| sz > max_sz)
        {
            continue;
        }
        if let Some(ref pat) = r.filename_regex
            && !pat.trim().is_empty()
        {
            let Ok(re) = RegexBuilder::new(pat)
                .case_insensitive(true)
                .size_limit(MAX_REGEX_SIZE)
                .build()
            else {
                continue;
            };
            if !re.is_match(input.file_name) {
                continue;
            }
        }
        return Some(RuleMatch {
            rule_id: r.id.clone(),
            rule_name: r.name.clone(),
            save_dir: r.save_dir.clone(),
            category: r.category.clone(),
            queue_id: r.queue_id.clone(),
            connections: r.connections,
            speed_limit_bps: r.speed_limit_bps,
            auto_extract: r.auto_extract,
            webhook_url: r.webhook_url.clone().filter(|s| !s.trim().is_empty()),
        });
    }
    None
}

/// Returns the active scheduled speed limit (bytes/s, `0` = unlimited) for `now`, or `None`
/// if no bandwidth schedule window matches right now.
pub fn active_bandwidth_limit(
    schedules: &[BandwidthSchedule],
    now: NaiveDateTime,
) -> Option<(String, u64)> {
    let time = now.time();
    let day = now.date().weekday().number_from_monday() as u8;
    let prev_day = if day == 1 { 7 } else { day - 1 };

    for s in schedules {
        if !s.enabled {
            continue;
        }
        let (Some(start), Some(end)) = (parse_hhmm(&s.start_time), parse_hhmm(&s.end_time)) else {
            continue;
        };
        let day_ok = |d: u8| s.days.is_empty() || s.days.contains(&d);
        let in_window = if start <= end {
            day_ok(day) && time >= start && time < end
        } else {
            // Overnight window (e.g. 23:00 → 07:00): after `start` belongs to today, before `end`
            // belongs to the window that started yesterday.
            (day_ok(day) && time >= start) || (day_ok(prev_day) && time < end)
        };
        if in_window {
            return Some((s.name.clone(), s.speed_limit_bps));
        }
    }
    None
}

fn parse_hhmm(s: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s.trim(), "%H:%M:%S"))
        .ok()
}

/// One entry parsed from an RSS 2.0 or Atom XML feed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedEntry {
    pub guid: String,
    pub title: String,
    pub url: String,
}

/// Pure-Rust RSS 2.0 & Atom parser (bounded at 2 MiB; accepts only `http`/`https`/`magnet` URLs).
pub fn parse_feed_xml(xml: &[u8]) -> Result<Vec<FeedEntry>> {
    if xml.len() > MAX_FEED_BYTES {
        return Err(anyhow!(
            "Feed exceeds maximum allowed size ({MAX_FEED_BYTES} bytes)"
        ));
    }
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(true);

    let mut entries = Vec::new();
    let mut in_item = false;
    let mut title = String::new();
    let mut guid = String::new();
    let mut link = String::new();
    let mut enclosure = String::new();
    let mut tag = String::new();
    let mut buf = String::new();

    let allowed_url = |raw: &str| -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.starts_with("magnet:?") {
            return Some(trimmed.to_string());
        }
        let u = Url::parse(trimmed).ok()?;
        matches!(u.scheme(), "http" | "https").then(|| u.to_string())
    };

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = local_lower(e.name().as_ref());
                if local == "item" || local == "entry" {
                    in_item = true;
                    title.clear();
                    guid.clear();
                    link.clear();
                    enclosure.clear();
                } else if in_item {
                    if local == "enclosure" {
                        for attr in e.attributes().flatten() {
                            if local_lower(attr.key.as_ref()) == "url" {
                                let v = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .unwrap_or(attr.value);
                                if let Some(u) = allowed_url(&v) {
                                    enclosure = u;
                                }
                            }
                        }
                    } else if local == "link" {
                        let mut href = None;
                        let mut rel = String::new();
                        for attr in e.attributes().flatten() {
                            let k = local_lower(attr.key.as_ref());
                            let v = attr
                                .normalized_value(XmlVersion::Implicit1_0)
                                .unwrap_or(attr.value);
                            if k == "href" {
                                href = allowed_url(&v);
                            } else if k == "rel" {
                                rel = v.trim().to_ascii_lowercase();
                            }
                        }
                        if let Some(u) = href {
                            if rel == "enclosure" {
                                enclosure = u;
                            } else if link.is_empty() {
                                link = u;
                            }
                        }
                    }
                    tag = local;
                    buf.clear();
                }
            }
            Ok(Event::Empty(e)) if in_item => {
                let local = local_lower(e.name().as_ref());
                if local == "enclosure" {
                    for attr in e.attributes().flatten() {
                        if local_lower(attr.key.as_ref()) == "url" {
                            let v = attr
                                .normalized_value(XmlVersion::Implicit1_0)
                                .unwrap_or(attr.value);
                            if let Some(u) = allowed_url(&v) {
                                enclosure = u;
                            }
                        }
                    }
                } else if local == "link" {
                    let mut href = None;
                    let mut rel = String::new();
                    for attr in e.attributes().flatten() {
                        let k = local_lower(attr.key.as_ref());
                        let v = attr
                            .normalized_value(XmlVersion::Implicit1_0)
                            .unwrap_or(attr.value);
                        if k == "href" {
                            href = allowed_url(&v);
                        } else if k == "rel" {
                            rel = v.trim().to_ascii_lowercase();
                        }
                    }
                    if let Some(u) = href {
                        if rel == "enclosure" {
                            enclosure = u;
                        } else if link.is_empty() {
                            link = u;
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_item && !tag.is_empty() => buf.push_str(e.as_ref()),
            Ok(Event::CData(e)) if in_item && !tag.is_empty() => buf.push_str(e.as_ref()),
            Ok(Event::GeneralRef(e)) if in_item && !tag.is_empty() => {
                if let Ok(Some(ch)) = e.resolve_char_ref() {
                    buf.push(ch);
                } else {
                    match e.as_ref() {
                        "amp" => buf.push('&'),
                        "lt" => buf.push('<'),
                        "gt" => buf.push('>'),
                        "quot" => buf.push('"'),
                        "apos" => buf.push('\''),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = local_lower(e.name().as_ref());
                if in_item && local == tag {
                    match local.as_str() {
                        "title" => title = buf.trim().to_string(),
                        "guid" | "id" => guid = buf.trim().to_string(),
                        "link" if link.is_empty() => {
                            if let Some(u) = allowed_url(&buf) {
                                link = u;
                            }
                        }
                        _ => {}
                    }
                    tag.clear();
                    buf.clear();
                } else if local == "item" || local == "entry" {
                    in_item = false;
                    let target = if !enclosure.is_empty() {
                        enclosure.clone()
                    } else {
                        link.clone()
                    };
                    if !target.is_empty() {
                        let id = if guid.is_empty() {
                            target.clone()
                        } else {
                            guid.clone()
                        };
                        entries.push(FeedEntry {
                            guid: id,
                            title: title.clone(),
                            url: target,
                        });
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(anyhow!("Invalid RSS/Atom XML: {e}")),
            _ => {}
        }
    }
    Ok(entries)
}

fn local_lower(raw: &str) -> String {
    let local = raw.rsplit_once(':').map_or(raw, |(_, rhs)| rhs);
    local.to_ascii_lowercase()
}

/// Filters parsed feed entries using the rule's optional regex and deduplicates against `seen`.
pub fn select_new_feed_entries(
    rule: &RssFeedRule,
    entries: Vec<FeedEntry>,
    seen: &mut HashSet<String>,
) -> Result<Vec<FeedEntry>> {
    let regex = match rule.filter_regex.as_deref().map(str::trim) {
        Some(pat) if !pat.is_empty() => Some(
            RegexBuilder::new(pat)
                .case_insensitive(true)
                .size_limit(MAX_REGEX_SIZE)
                .build()
                .map_err(|e| anyhow!("Invalid RSS filter regex: {e}"))?,
        ),
        _ => None,
    };
    let mut matched = Vec::new();
    for entry in entries {
        if let Some(ref re) = regex
            && !re.is_match(&entry.title)
            && !re.is_match(&entry.url)
        {
            continue;
        }
        if seen.insert(entry.guid.clone()) {
            matched.push(entry);
        }
    }
    Ok(matched)
}

/// Validates a webhook target URL against SSRF (blocks non-HTTPS, loopback, RFC1918 private,
/// link-local/cloud metadata `169.254.169.254`, and IPv6 ULA/link-local unless explicitly allowed).
pub fn validate_webhook_url(raw: &str, allow_private: bool) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|e| anyhow!("Invalid webhook URL: {e}"))?;
    match url.scheme() {
        "https" => {}
        "http" if allow_private => {}
        s => {
            return Err(anyhow!(
                "Webhook URL must use https:// (got {s}://; enable allowPrivateWebhooks for local HTTP)"
            ));
        }
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(anyhow!("Webhook URL must not embed credentials"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("Webhook URL missing host"))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if !allow_private {
        if host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host == "metadata.google.internal"
        {
            return Err(anyhow!(
                "Webhook blocked by SSRF guard: private/local host {host}"
            ));
        }
        if let Ok(ip) = host.parse::<IpAddr>()
            && is_private_or_metadata_ip(ip)
        {
            return Err(anyhow!(
                "Webhook blocked by SSRF guard: non-public IP address {ip}"
            ));
        }
    }
    Ok(url)
}

/// Validates a download or RSS feed URL for automated/API surfaces against SSRF
/// (blocks non-HTTP(S)/FTP(S) schemes, loopback, RFC1918 private ranges, CGNAT,
/// link-local / cloud metadata `169.254.169.254`, and IPv6 ULA/link-local unless allowed).
pub fn validate_public_download_url(raw: &str, allow_private: bool) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|e| anyhow!("Invalid URL: {e}"))?;
    if !matches!(url.scheme(), "http" | "https" | "ftp" | "ftps") {
        return Err(anyhow!("Unsupported URL scheme: {}", url.scheme()));
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("URL missing host"))?
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if !allow_private {
        if host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host == "metadata.google.internal"
            || host == "metadata.goog"
        {
            return Err(anyhow!("Blocked by SSRF guard: private/local host {host}"));
        }
        if let Ok(ip) = host.parse::<IpAddr>()
            && is_private_or_metadata_ip(ip)
        {
            return Err(anyhow!("Blocked by SSRF guard: non-public IP address {ip}"));
        }
    }
    Ok(url)
}

/// Resolves `url`'s hostname and rejects it if any DNS record points to a private/loopback/metadata IP.
/// When `strict_dns` is `false` (e.g. offline queueing without starting immediately), DNS lookup
/// failures are ignored while any resolved private IP is still strictly rejected.
pub async fn verify_url_dns_not_private(
    url: &Url,
    allow_private: bool,
    strict_dns: bool,
) -> Result<()> {
    if allow_private {
        return Ok(());
    }
    let Some(host) = url.host_str() else {
        return Err(anyhow!("URL missing host"));
    };
    let port = url.port_or_known_default().unwrap_or(80);
    match tokio::net::lookup_host((host, port)).await {
        Ok(addrs) => {
            for addr in addrs {
                if is_private_or_metadata_ip(addr.ip()) {
                    return Err(anyhow!(
                        "Blocked by SSRF guard: {host} resolved to non-public IP {}",
                        addr.ip()
                    ));
                }
            }
            Ok(())
        }
        Err(e) if strict_dns => Err(anyhow!("DNS lookup failed for {host}: {e}")),
        Err(_) => Ok(()),
    }
}

pub(crate) fn is_private_or_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_private_v4(v4),
        IpAddr::V6(v6) => is_private_v6(v6),
    }
}

fn is_private_v4(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (a == 100 && (64..=127).contains(&b)) // CGNAT 100.64.0.0/10
        || a == 0
}

fn is_private_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_private_v4(v4);
    }
    let seg0 = ip.segments()[0];
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (seg0 & 0xfe00) == 0xfc00 // fc00::/7 ULA
        || (seg0 & 0xffc0) == 0xfe80 // fe80::/10 link-local
}

/// Sanitized payload posted to a post-download webhook (never contains cookies, auth, or tokens).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookPayload {
    pub event: String,
    pub item_id: String,
    pub file_name: String,
    pub status: String,
    pub size: Option<u64>,
    pub category: String,
    pub timestamp_ms: i64,
}

/// Fires a post-download webhook with SSRF protection, DNS IP re-verification, no redirects,
/// and a strict 10-second timeout.
pub async fn dispatch_webhook(
    raw_url: &str,
    allow_private: bool,
    payload: &WebhookPayload,
) -> Result<u16> {
    let url = validate_webhook_url(raw_url, allow_private)?;
    // Re-verify resolved DNS records before connecting to defeat DNS-rebinding SSRF.
    if !allow_private
        && let Some(host) = url.host_str()
        && let Some(port) = url.port_or_known_default()
    {
        let addrs = tokio::net::lookup_host((host, port))
            .await
            .map_err(|e| anyhow!("Webhook DNS lookup failed: {e}"))?;
        for addr in addrs {
            if is_private_or_metadata_ip(addr.ip()) {
                return Err(anyhow!(
                    "Webhook blocked by SSRF guard: {host} resolved to non-public IP {}",
                    addr.ip()
                ));
            }
        }
    }
    let client = reqwest::Client::builder()
        .timeout(WEBHOOK_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!("Jenzo-Webhook/{}", crate::APP_VERSION))
        .build()?;
    let resp = client.post(url).json(payload).send().await?;
    let status = resp.status().as_u16();
    if !resp.status().is_success() {
        return Err(anyhow!("Webhook returned HTTP {status}"));
    }
    Ok(status)
}

/// One entry in the bounded automation execution history log.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AutomationLogEntry {
    pub timestamp_ms: i64,
    /// `rule`, `schedule`, `rss`, or `webhook`.
    pub kind: String,
    pub rule_name: String,
    pub target: String,
    pub success: bool,
    pub detail: String,
}

/// Bounded in-memory execution history ring buffer.
#[derive(Debug, Default)]
pub struct AutomationLog {
    entries: VecDeque<AutomationLogEntry>,
}

impl AutomationLog {
    pub fn record(&mut self, entry: AutomationLogEntry) {
        if self.entries.len() >= MAX_LOG_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    pub fn list(&self) -> Vec<AutomationLogEntry> {
        self.entries.iter().rev().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_automation_rules_with_domain_ext_size_and_regex() {
        let rules = vec![AutomationRule {
            id: "r1".into(),
            name: "Nightly Linux ISOs".into(),
            enabled: true,
            domains: vec!["debian.org".into()],
            extensions: vec!["iso".into()],
            filename_regex: Some(r"debian-\d+\.\d+".into()),
            min_size_bytes: Some(100 << 20),
            max_size_bytes: None,
            save_dir: Some(PathBuf::from("/isos")),
            category: Some("iso".into()),
            queue_id: Some("night".into()),
            connections: Some(16),
            speed_limit_bps: Some(0),
            auto_extract: Some(false),
            webhook_url: Some("https://hooks.example.com/jdm".into()),
        }];

        let m = evaluate_rules(
            &rules,
            &RuleInput {
                url: "https://cdimage.debian.org/iso/debian-13.7.iso",
                file_name: "debian-13.7.iso",
                size: Some(700 << 20),
            },
        )
        .unwrap();
        assert_eq!(m.rule_id, "r1");
        assert_eq!(m.connections, Some(16));
        assert_eq!(m.save_dir, Some(PathBuf::from("/isos")));

        // Too small → does not match.
        assert!(
            evaluate_rules(
                &rules,
                &RuleInput {
                    url: "https://cdimage.debian.org/iso/debian-13.7.iso",
                    file_name: "debian-13.7.iso",
                    size: Some(1 << 20),
                },
            )
            .is_none()
        );
    }

    #[test]
    fn evaluates_overnight_bandwidth_schedules() {
        let scheds = vec![BandwidthSchedule {
            id: "s1".into(),
            name: "Night Uncapped".into(),
            enabled: true,
            start_time: "23:00".into(),
            end_time: "07:00".into(),
            days: vec![],
            speed_limit_bps: 0,
        }];
        let dt = |s: &str| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap();
        assert_eq!(
            active_bandwidth_limit(&scheds, dt("2026-11-27 23:30")),
            Some(("Night Uncapped".into(), 0))
        );
        assert_eq!(
            active_bandwidth_limit(&scheds, dt("2026-11-28 03:15")),
            Some(("Night Uncapped".into(), 0))
        );
        assert_eq!(
            active_bandwidth_limit(&scheds, dt("2026-11-28 12:00")),
            None
        );
    }

    #[test]
    fn parses_rss_and_atom_and_deduplicates() {
        let rss = br#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <item>
    <title>Release v2.0 Linux x64</title>
    <guid>rel-2.0</guid>
    <enclosure url="https://dl.example.com/app-2.0.tar.gz?a=1&amp;b=2" type="application/gzip"/>
  </item>
  <item>
    <title>Unsafe file link</title>
    <guid>bad-1</guid>
    <enclosure url="file:///etc/passwd"/>
  </item>
</channel></rss>"#;
        let items = parse_feed_xml(rss).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].url,
            "https://dl.example.com/app-2.0.tar.gz?a=1&b=2"
        );

        let rule = RssFeedRule {
            id: "f1".into(),
            name: "Linux".into(),
            enabled: true,
            feed_url: "https://dl.example.com/feed.xml".into(),
            filter_regex: Some("linux".into()),
            ..Default::default()
        };
        let mut seen = HashSet::new();
        let first = select_new_feed_entries(&rule, items.clone(), &mut seen).unwrap();
        assert_eq!(first.len(), 1);
        let second = select_new_feed_entries(&rule, items, &mut seen).unwrap();
        assert!(second.is_empty(), "seen GUID must not queue twice");
    }

    #[test]
    fn webhook_ssrf_guard_blocks_private_and_metadata_targets() {
        assert!(validate_webhook_url("https://hooks.example.com/jdm", false).is_ok());
        assert!(validate_webhook_url("http://hooks.example.com/jdm", false).is_err());
        assert!(validate_webhook_url("https://127.0.0.1/hook", false).is_err());
        assert!(validate_webhook_url("https://169.254.169.254/latest/meta-data", false).is_err());
        assert!(validate_webhook_url("https://192.168.1.10/hook", false).is_err());
        assert!(validate_webhook_url("https://[::1]/hook", false).is_err());
        assert!(validate_webhook_url("https://localhost/hook", false).is_err());
        // Explicit opt-in allows local receiver.
        assert!(validate_webhook_url("http://127.0.0.1:8080/hook", true).is_ok());
    }
}

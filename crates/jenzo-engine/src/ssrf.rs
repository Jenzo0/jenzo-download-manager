//! Engine-layer SSRF (Server-Side Request Forgery) and DNS-rebinding protection.
//!
//! Enforced across initial requests, HTTP redirects (all hops), HLS/DASH segments & AES-128 key
//! URIs, and connect-time DNS resolution via [`SsrfGuardResolver`].

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::EngineError;

/// Policy governing whether a download may connect to private, loopback, link-local, or cloud
/// metadata IP addresses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SsrfPolicy {
    /// Default for user-initiated desktop downloads:
    /// * Always blocks cloud metadata endpoints (`169.254.169.254`, `169.254.170.2`,
    ///   `metadata.google.internal`, `fd00:ec2::254`).
    /// * Allows direct LAN/NAS/localhost URLs when explicitly requested as the initial URL.
    /// * Blocks any redirect, DNS resolution, HLS/DASH segment, or AES-128 key URI that transitions
    ///   from a public internet origin to a private, loopback, link-local, CGNAT, or ULA address.
    #[default]
    NoCrossOriginToPrivate,
    /// Strict public-only enforcement for automated/untrusted entry points (Local API, MCP, RSS,
    /// Metalink, AI Model Registries): blocks every private, loopback, link-local, CGNAT, ULA, and
    /// cloud metadata address on initial requests, redirects, sub-resources, and DNS resolution.
    StrictPublic,
    /// Explicitly disables private-IP blocking (only when the user opts into private-network
    /// access via settings or inside local test harnesses).
    AllowAll,
}

/// Returns `true` if `ip` is a cloud instance metadata address (AWS/GCP/Azure IMDS / ECS).
pub fn is_cloud_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4 == Ipv4Addr::new(169, 254, 169, 254) || v4 == Ipv4Addr::new(169, 254, 170, 2)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_cloud_metadata_ip(IpAddr::V4(v4));
            }
            // AWS EC2 IPv6 IMDS: fd00:ec2::254
            v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254]
        }
    }
}

/// Returns `true` if `ip` is loopback, RFC1918 private, link-local (including cloud metadata),
/// CGNAT (`100.64.0.0/10`), unspecified, broadcast, multicast, or IPv6 ULA/link-local.
pub fn is_private_or_metadata_ip(ip: IpAddr) -> bool {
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

fn normalized_host(url: &Url) -> Option<String> {
    url.host_str().map(|h| {
        h.trim_start_matches('[')
            .trim_end_matches(']')
            .trim_end_matches('.')
            .to_ascii_lowercase()
    })
}

fn is_metadata_hostname(host: &str) -> bool {
    host == "metadata.google.internal" || host == "metadata.goog" || host == "metadata"
}

fn is_local_hostname(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || is_metadata_hostname(host)
}

/// Returns `true` if `url`'s host is a local hostname or literal private/loopback IP.
pub fn url_host_is_private(url: &Url) -> bool {
    let Some(host) = normalized_host(url) else {
        return false;
    };
    if is_local_hostname(&host) {
        return true;
    }
    host.parse::<IpAddr>().is_ok_and(is_private_or_metadata_ip)
}

/// Validates a URL against `policy` before issuing an HTTP request, redirect, or media fetch.
pub fn check_url(url: &Url, policy: SsrfPolicy, origin_is_private: bool) -> Result<(), String> {
    if policy == SsrfPolicy::AllowAll {
        return Ok(());
    }
    if !matches!(url.scheme(), "http" | "https" | "ftp" | "ftps") {
        return Err(format!(
            "SSRF guard blocked unsupported scheme: {}",
            url.scheme()
        ));
    }
    let Some(host) = normalized_host(url) else {
        return Err("SSRF guard blocked URL without host".into());
    };
    if is_metadata_hostname(&host) {
        return Err(format!("SSRF guard blocked cloud metadata host: {host}"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_cloud_metadata_ip(ip) {
            return Err(format!("SSRF guard blocked cloud metadata IP: {ip}"));
        }
        let block_private = match policy {
            SsrfPolicy::StrictPublic => true,
            SsrfPolicy::NoCrossOriginToPrivate => !origin_is_private,
            SsrfPolicy::AllowAll => false,
        };
        if block_private && is_private_or_metadata_ip(ip) {
            return Err(format!("SSRF guard blocked non-public IP address: {ip}"));
        }
        return Ok(());
    }
    let block_private = match policy {
        SsrfPolicy::StrictPublic => true,
        SsrfPolicy::NoCrossOriginToPrivate => !origin_is_private,
        SsrfPolicy::AllowAll => false,
    };
    if block_private && is_local_hostname(&host) {
        return Err(format!("SSRF guard blocked private/local host: {host}"));
    }
    Ok(())
}

/// Convenience wrapper returning [`EngineError::InvalidUrl`] when `url` violates `policy`.
pub fn check_url_engine(
    url: &Url,
    policy: SsrfPolicy,
    origin_is_private: bool,
) -> Result<(), EngineError> {
    check_url(url, policy, origin_is_private).map_err(|message| EngineError::InvalidUrl { message })
}

/// Validates a single resolved IP address during connect-time DNS resolution.
pub fn check_resolved_ip(
    ip: IpAddr,
    host: &str,
    policy: SsrfPolicy,
    origin_is_private: bool,
) -> Result<(), String> {
    if policy == SsrfPolicy::AllowAll {
        return Ok(());
    }
    if is_cloud_metadata_ip(ip) {
        return Err(format!(
            "SSRF guard blocked {host}: resolved to cloud metadata IP {ip}"
        ));
    }
    let block_private = match policy {
        SsrfPolicy::StrictPublic => true,
        SsrfPolicy::NoCrossOriginToPrivate => !origin_is_private,
        SsrfPolicy::AllowAll => false,
    };
    if block_private && is_private_or_metadata_ip(ip) {
        return Err(format!(
            "SSRF guard blocked {host}: resolved to non-public IP {ip}"
        ));
    }
    Ok(())
}

/// Connect-time DNS resolver enforcing [`SsrfPolicy`] right before TCP connection establishment
/// (defeats DNS-rebinding TOCTOU attacks).
#[derive(Debug, Clone, Copy)]
pub struct SsrfGuardResolver {
    policy: SsrfPolicy,
    origin_is_private: bool,
}

impl SsrfGuardResolver {
    /// Creates a resolver enforcing `policy` for a request whose initial origin privacy is
    /// `origin_is_private`.
    pub fn new(policy: SsrfPolicy, origin_is_private: bool) -> Self {
        Self {
            policy,
            origin_is_private,
        }
    }

    /// Creates a strict public-only resolver suitable for API, RSS, webhook, and model clients.
    pub fn strict_public() -> Self {
        Self::new(SsrfPolicy::StrictPublic, false)
    }
}

impl Resolve for SsrfGuardResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let policy = self.policy;
        let origin_is_private = self.origin_is_private;
        let host = name.as_str().to_string();
        Box::pin(async move {
            let lowered = host.trim_end_matches('.').to_ascii_lowercase();
            if policy != SsrfPolicy::AllowAll && is_metadata_hostname(&lowered) {
                return Err(Box::new(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("SSRF guard blocked cloud metadata host: {host}"),
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error + Send + Sync>)?
                .collect();
            for addr in &addrs {
                if let Err(msg) = check_resolved_ip(addr.ip(), &host, policy, origin_is_private) {
                    return Err(
                        Box::new(io::Error::new(io::ErrorKind::PermissionDenied, msg))
                            as Box<dyn std::error::Error + Send + Sync>,
                    );
                }
            }
            let iter: Addrs = Box::new(addrs.into_iter());
            Ok(iter)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cloud_metadata_under_default_and_strict_policies() {
        for raw in [
            "http://169.254.169.254/latest/meta-data/",
            "http://169.254.170.2/v2/credentials",
            "http://metadata.google.internal/computeMetadata/v1/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://[::ffff:169.254.169.254]/",
        ] {
            let u = Url::parse(raw).unwrap();
            assert!(
                check_url(&u, SsrfPolicy::NoCrossOriginToPrivate, true).is_err(),
                "default policy must block metadata even from private origin: {raw}"
            );
            assert!(
                check_url(&u, SsrfPolicy::StrictPublic, false).is_err(),
                "strict policy must block metadata: {raw}"
            );
        }
    }

    #[test]
    fn blocks_public_to_private_transition_while_allowing_manual_lan() {
        let lan = Url::parse("http://192.168.1.50/nas/file.iso").unwrap();
        let loopback = Url::parse("http://127.0.0.1:8080/admin").unwrap();
        // Public origin redirecting to private/loopback -> BLOCKED
        assert!(check_url(&lan, SsrfPolicy::NoCrossOriginToPrivate, false).is_err());
        assert!(check_url(&loopback, SsrfPolicy::NoCrossOriginToPrivate, false).is_err());
        // StrictPublic -> ALWAYS BLOCKED
        assert!(check_url(&lan, SsrfPolicy::StrictPublic, true).is_err());
        assert!(check_url(&loopback, SsrfPolicy::StrictPublic, true).is_err());
        // Manual LAN download initiated directly by user -> ALLOWED
        assert!(check_url(&lan, SsrfPolicy::NoCrossOriginToPrivate, true).is_ok());
        assert!(check_url(&loopback, SsrfPolicy::NoCrossOriginToPrivate, true).is_ok());
    }
}

//! Network interface discovery and optional local source-IP binding.
//!
//! Binding a download to a specific local IP address controls the source address used for
//! outgoing HTTP sockets (`reqwest::ClientBuilder::local_address`).
//!
//! **Operating-system limitations:** source-address binding does *not* bypass OS routing tables,
//! firewall rules, or full-tunnel VPNs, and does not provide multi-NIC link aggregation.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
use serde::{Deserialize, Serialize};

use crate::error::EngineError;

/// Summary of an active OS network interface usable for explicit source-IP binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkInterfaceInfo {
    /// OS interface name (e.g. `"Ethernet"`, `"Wi-Fi"`, `"eth0"`, `"en0"`).
    pub name: String,
    /// Assigned IPv4 addresses.
    pub ipv4: Vec<Ipv4Addr>,
    /// Assigned IPv6 addresses (excluding link-local `fe80::` addresses).
    pub ipv6: Vec<Ipv6Addr>,
    /// `true` if all assigned addresses are loopback.
    pub is_loopback: bool,
}

/// Lists network interfaces on this machine that have at least one assigned IP address.
///
/// Non-loopback interfaces are returned before loopback interfaces, sorted by name.
pub fn list_network_interfaces() -> Vec<NetworkInterfaceInfo> {
    let ifaces = NetworkInterface::show().unwrap_or_default();
    let mut out = Vec::new();
    for iface in ifaces {
        let mut ipv4 = Vec::new();
        let mut ipv6 = Vec::new();
        for addr in iface.addr {
            match addr {
                Addr::V4(v4) if !v4.ip.is_unspecified() => ipv4.push(v4.ip),
                Addr::V6(v6) if !v6.ip.is_unspecified() && !is_link_local_v6(v6.ip) => {
                    ipv6.push(v6.ip);
                }
                _ => {}
            }
        }
        if ipv4.is_empty() && ipv6.is_empty() {
            continue;
        }
        let is_loopback =
            ipv4.iter().all(|ip| ip.is_loopback()) && ipv6.iter().all(|ip| ip.is_loopback());
        out.push(NetworkInterfaceInfo {
            name: iface.name,
            ipv4,
            ipv6,
            is_loopback,
        });
    }
    // Sandboxed Linux may allow loopback but deny interface enumeration.
    if out.is_empty() && std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).is_ok() {
        out.push(NetworkInterfaceInfo {
            name: "127.0.0.1".into(),
            ipv4: vec![Ipv4Addr::LOCALHOST],
            ipv6: vec![],
            is_loopback: true,
        });
    }
    out.sort_by(|a, b| {
        a.is_loopback
            .cmp(&b.is_loopback)
            .then_with(|| a.name.cmp(&b.name))
    });
    out
}

/// Resolves an interface specifier (either an IP literal like `"192.168.1.50"` or an OS
/// interface name like `"Wi-Fi"` / `"Ethernet"` / `"eth0"`) into a concrete [`IpAddr`].
///
/// Prefers IPv4 over IPv6 when resolving by interface name for maximum server compatibility.
pub fn resolve_local_address(spec: &str) -> Result<IpAddr, EngineError> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return Err(EngineError::InvalidUrl {
            message: "empty network interface specification".into(),
        });
    }
    if let Ok(ip) = trimmed.parse::<IpAddr>() {
        return Ok(ip);
    }
    let ifaces = list_network_interfaces();
    if let Some(found) = ifaces.iter().find(|i| i.name.eq_ignore_ascii_case(trimmed)) {
        if let Some(v4) = found.ipv4.first() {
            return Ok(IpAddr::V4(*v4));
        }
        if let Some(v6) = found.ipv6.first() {
            return Ok(IpAddr::V6(*v6));
        }
    }
    Err(EngineError::InvalidUrl {
        message: format!("unknown network interface or IP address: {trimmed}"),
    })
}

fn is_link_local_v6(ip: Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ip_literals_and_rejects_unknown_names() {
        assert_eq!(
            resolve_local_address("127.0.0.1").unwrap(),
            IpAddr::V4(Ipv4Addr::LOCALHOST)
        );
        assert_eq!(
            resolve_local_address("::1").unwrap(),
            IpAddr::V6(Ipv6Addr::LOCALHOST)
        );
        assert!(resolve_local_address("").is_err());
        assert!(resolve_local_address("nonexistent-nic-99999").is_err());
    }

    #[test]
    fn enumerates_interfaces_without_panicking() {
        let ifaces = list_network_interfaces();
        // Every OS with networking enabled exposes at least loopback or a primary NIC.
        assert!(!ifaces.is_empty());
    }
}

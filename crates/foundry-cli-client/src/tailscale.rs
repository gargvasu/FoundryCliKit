//! Optional bounded local Tailscale Self-node metadata discovery.
//!
//! Privacy invariants:
//! - Extracts ONLY local `Self` node IPv4, IPv6, and MagicDNS name.
//! - NEVER retains or transmits peer lists, other users, auth keys, or raw JSON output.
//! - No sudo, no shell interpolation, bounded timeout & output, graceful failure.

use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_TAILSCALE_OUTPUT_BYTES: usize = 512 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(2);

/// Minimal sanitized Tailscale Self-node metadata (untrusted descriptive metadata).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailscaleSelfInfo {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ipv4: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ipv6: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dns_name: Option<String>,
}

/// Parses ONLY the `Self` node from `tailscale status --json`, ignoring peers entirely.
#[must_use]
pub fn parse_tailscale_self_json(raw: &str) -> Option<TailscaleSelfInfo> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let self_node = val.get("Self")?;
    let mut ipv4 = Vec::new();
    let mut ipv6 = Vec::new();
    if let Some(ips) = self_node.get("TailscaleIPs").and_then(Value::as_array) {
        for ip in ips.iter().filter_map(Value::as_str).take(4) {
            if ip.contains(':') {
                if ipv6.len() < 2 {
                    ipv6.push(ip.to_owned());
                }
            } else if ipv4.len() < 2 {
                ipv4.push(ip.to_owned());
            }
        }
    }
    let dns_name = self_node
        .get("DNSName")
        .and_then(Value::as_str)
        .map(|s| s.trim_end_matches('.'))
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .map(str::to_owned);
    if ipv4.is_empty() && ipv6.is_empty() && dns_name.is_none() {
        return None;
    }
    Some(TailscaleSelfInfo {
        ipv4,
        ipv6,
        dns_name,
    })
}

/// Runs `tailscale status --json` with a strict timeout and extracts only `Self` info.
/// Returns `None` gracefully if `tailscale` is missing, stopped, timed out, or errors.
pub async fn discover_tailscale_self() -> Option<TailscaleSelfInfo> {
    let child = tokio::process::Command::new("tailscale")
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let output = tokio::time::timeout(DEFAULT_TIMEOUT, child.wait_with_output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() || output.stdout.len() > MAX_TAILSCALE_OUTPUT_BYTES {
        return None;
    }
    let raw = std::str::from_utf8(&output.stdout).ok()?;
    parse_tailscale_self_json(raw)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn extracts_only_self_node_and_ignores_peers() {
        let sample = r#"{
            "Self": {
                "TailscaleIPs": ["100.64.0.10", "fd7a:115c:a1e0::10"],
                "DNSName": "synthetic-host.example.ts.net."
            },
            "Peer": {
                "secret-peer": {
                    "HostName": "must-never-be-collected",
                    "TailscaleIPs": ["100.64.0.99"]
                }
            }
        }"#;
        let info = parse_tailscale_self_json(sample).unwrap();
        assert_eq!(info.ipv4, vec!["100.64.0.10"]);
        assert_eq!(info.ipv6, vec!["fd7a:115c:a1e0::10"]);
        assert_eq!(
            info.dns_name.as_deref(),
            Some("synthetic-host.example.ts.net")
        );
        let serialized = serde_json::to_string(&info).unwrap();
        assert!(!serialized.contains("must-never-be-collected"));
    }
}

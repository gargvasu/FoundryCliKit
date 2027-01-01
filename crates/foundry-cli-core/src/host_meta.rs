//! Bounded best-effort host metadata discovery, privacy policy, and duration/expiration helpers.
//!
//! Never collects hardware serial numbers, MAC addresses, OS usernames, or environment dumps.

use serde::{Deserialize, Serialize};

use crate::error::CliError;

/// Default threshold for non-intrusive stderr expiration warnings (7 days).
pub const DEFAULT_EXPIRY_WARNING_SECS: u64 = 7 * 86_400;

/// Persisted privacy policy controlling optional identifying host and network metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivacyMode {
    /// Report bounded hostname/OS/arch and optional network metadata.
    #[default]
    Standard,
    /// Suppress client-reported network metadata (keep basic host metadata).
    NoNetworkMetadata,
    /// Suppress all optional identifying host and network metadata.
    Private,
}

/// Best-effort descriptive host metadata (untrusted, never an authentication factor).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    pub os: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    pub arch: String,
}

fn clean_field(raw: &str, max_len: usize) -> Option<String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Discovers bounded host metadata respecting `privacy` and optional `device_name` override.
#[must_use]
pub fn discover_host_metadata(privacy: PrivacyMode, device_name: Option<&str>) -> HostMetadata {
    if privacy == PrivacyMode::Private {
        return HostMetadata {
            hostname: device_name.and_then(|s| clean_field(s, 80)),
            os: std::env::consts::OS.to_owned(),
            os_version: None,
            arch: std::env::consts::ARCH.to_owned(),
        };
    }
    let hostname = device_name
        .and_then(|s| clean_field(s, 80))
        .or_else(read_local_hostname);
    let os_version = read_os_version();
    HostMetadata {
        hostname,
        os: std::env::consts::OS.to_owned(),
        os_version,
        arch: std::env::consts::ARCH.to_owned(),
    }
}

fn read_local_hostname() -> Option<String> {
    if let Ok(raw) = std::fs::read_to_string("/etc/hostname")
        && let Some(clean) = clean_field(&raw, 64)
    {
        return Some(clean);
    }
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .and_then(|s| clean_field(&s, 64))
}

fn read_os_version() -> Option<String> {
    let content = std::fs::read_to_string("/etc/os-release").ok()?;
    content
        .lines()
        .find_map(|line| line.strip_prefix("VERSION_ID="))
        .map(|v| v.trim_matches('"'))
        .and_then(|v| clean_field(v, 32))
}

/// Parses human duration strings such as `7d`, `30d`, `90d`, `365d`, `12h`, `30m`.
///
/// # Errors
/// Returns [`CliError::Usage`] on empty, malformed, zero, or out-of-bounds values.
pub fn parse_duration_secs(raw: &str) -> Result<u64, CliError> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() < 2 {
        return Err(CliError::Usage(format!(
            "invalid duration '{raw}' (expected e.g. 7d, 30d, 90d, 12h)"
        )));
    }
    let (num_s, mult) = match s.as_bytes().last() {
        Some(b'd') => (&s[..s.len() - 1], 86_400u64),
        Some(b'h') => (&s[..s.len() - 1], 3_600u64),
        Some(b'm') => (&s[..s.len() - 1], 60u64),
        Some(b's') => (&s[..s.len() - 1], 1u64),
        _ => {
            return Err(CliError::Usage(format!(
                "invalid duration unit in '{raw}' (use d, h, m, or s)"
            )));
        }
    };
    let n: u64 = num_s
        .parse()
        .map_err(|_| CliError::Usage(format!("invalid duration number in '{raw}'")))?;
    if n == 0 {
        return Err(CliError::Usage("duration must be greater than zero".into()));
    }
    n.checked_mul(mult)
        .ok_or_else(|| CliError::Usage(format!("duration overflow: '{raw}'")))
}

/// Formats a non-intrusive expiration warning if `expires_at_ms` is within `threshold_secs` of `now_ms`.
/// Returns `None` when not expiring soon or when `expires_at_ms` is `None`.
#[must_use]
pub fn format_expiry_warning(
    expires_at_ms: Option<u64>,
    now_ms: u64,
    threshold_secs: u64,
) -> Option<String> {
    let exp = expires_at_ms?;
    if now_ms >= exp {
        return Some("Credential has expired. Run login again to reauthenticate.".to_owned());
    }
    let remaining_secs = (exp - now_ms) / 1000;
    if remaining_secs <= threshold_secs {
        let days = remaining_secs.div_ceil(86_400);
        return Some(format!(
            "Credential expires in ~{days} day(s). Run login to renew before it expires."
        ));
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations_and_formats_warnings() {
        assert_eq!(parse_duration_secs("7d").unwrap(), 7 * 86_400);
        assert_eq!(parse_duration_secs("90D").unwrap(), 90 * 86_400);
        assert_eq!(parse_duration_secs("12h").unwrap(), 12 * 3_600);
        assert!(parse_duration_secs("0d").is_err());
        assert!(parse_duration_secs("bad").is_err());

        let now = 1_000_000_000_000u64;
        assert!(format_expiry_warning(None, now, DEFAULT_EXPIRY_WARNING_SECS).is_none());
        assert!(
            format_expiry_warning(
                Some(now + 30 * 86_400_000),
                now,
                DEFAULT_EXPIRY_WARNING_SECS
            )
            .is_none()
        );
        let warn =
            format_expiry_warning(Some(now + 3 * 86_400_000), now, DEFAULT_EXPIRY_WARNING_SECS)
                .unwrap();
        assert!(warn.contains("3 day(s)"));
        let expired =
            format_expiry_warning(Some(now - 1000), now, DEFAULT_EXPIRY_WARNING_SECS).unwrap();
        assert!(expired.contains("expired"));
    }

    #[test]
    fn private_mode_suppresses_optional_host_metadata() {
        let meta = discover_host_metadata(PrivacyMode::Private, None);
        assert!(meta.hostname.is_none());
        assert!(meta.os_version.is_none());
    }
}

//! FoundryKit M11 compatibility discovery evaluation and per-profile TTL cache.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliCompatibility {
    #[serde(default)]
    pub minimum_version: Option<String>,
    #[serde(default)]
    pub recommended_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibilityResponse {
    pub schema_version: u32,
    pub application: String,
    pub server_version: String,
    pub supported_api_versions: Vec<String>,
    pub preferred_api_version: String,
    pub cli: CliCompatibility,
    #[serde(default)]
    pub clients: BTreeMap<String, CliCompatibility>,
    pub capabilities: Vec<String>,
    pub foundrykit_version: String,
    pub openapi_sha256: String,
    #[serde(default)]
    pub release_url: Option<String>,
    #[serde(default)]
    pub upgrade_instructions: Option<String>,
}

impl CompatibilityResponse {
    #[must_use]
    pub fn has_capability(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

/// Advisory compatibility classification (never triggers automatic updates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompatibilityStatus {
    Compatible,
    Outdated,
    PartiallyCompatible,
    Incompatible,
    Unknown,
}

fn parse_semver_triple(v: &str) -> Option<(u64, u64, u64)> {
    let base = v.split(['-', '+']).next()?;
    let mut parts = base.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

/// Compares client version and required capabilities against server compatibility metadata.
#[must_use]
pub fn evaluate_compatibility(
    resp: &CompatibilityResponse,
    expected_app: &str,
    client_version: &str,
    required_capabilities: &[&str],
) -> CompatibilityStatus {
    if resp.application != expected_app {
        return CompatibilityStatus::Incompatible;
    }
    let Some(cur) = parse_semver_triple(client_version) else {
        return CompatibilityStatus::Unknown;
    };
    if let Some(min_s) = &resp.cli.minimum_version
        && let Some(min) = parse_semver_triple(min_s)
        && cur < min
    {
        return CompatibilityStatus::Incompatible;
    }
    if required_capabilities
        .iter()
        .any(|cap| !resp.has_capability(cap))
    {
        return CompatibilityStatus::PartiallyCompatible;
    }
    if let Some(rec_s) = &resp.cli.recommended_version
        && let Some(rec) = parse_semver_triple(rec_s)
        && cur < rec
    {
        return CompatibilityStatus::Outdated;
    }
    CompatibilityStatus::Compatible
}

/// Bounded in-memory per-profile compatibility cache.
#[derive(Debug, Default)]
pub struct CompatibilityCache {
    ttl: Duration,
    entries: BTreeMap<String, (Instant, CompatibilityResponse)>,
}

impl CompatibilityCache {
    #[must_use]
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            entries: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn get(&self, profile: &str, now: Instant) -> Option<&CompatibilityResponse> {
        let (at, resp) = self.entries.get(profile)?;
        (now.saturating_duration_since(*at) < self.ttl).then_some(resp)
    }

    pub fn insert(
        &mut self,
        profile: impl Into<String>,
        resp: CompatibilityResponse,
        now: Instant,
    ) {
        self.entries.insert(profile.into(), (now, resp));
    }

    pub fn invalidate(&mut self, profile: &str) {
        self.entries.remove(profile);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sample() -> CompatibilityResponse {
        CompatibilityResponse {
            schema_version: 1,
            application: "dayplan".into(),
            server_version: "0.2.0".into(),
            supported_api_versions: vec!["v1".into()],
            preferred_api_version: "v1".into(),
            cli: CliCompatibility {
                minimum_version: Some("0.2.0".into()),
                recommended_version: Some("0.3.0".into()),
            },
            clients: BTreeMap::new(),
            capabilities: vec!["tasks.read".into(), "tasks.write".into()],
            foundrykit_version: "0.1.0".into(),
            openapi_sha256: "abc".into(),
            release_url: None,
            upgrade_instructions: None,
        }
    }

    #[test]
    fn classifies_compatibility_and_caches_with_ttl() {
        let s = sample();
        assert_eq!(
            evaluate_compatibility(&s, "other", "0.3.0", &[]),
            CompatibilityStatus::Incompatible
        );
        assert_eq!(
            evaluate_compatibility(&s, "dayplan", "0.1.0", &[]),
            CompatibilityStatus::Incompatible
        );
        assert_eq!(
            evaluate_compatibility(&s, "dayplan", "0.2.5", &["tasks.read"]),
            CompatibilityStatus::Outdated
        );
        assert_eq!(
            evaluate_compatibility(&s, "dayplan", "0.3.0", &["missing.cap"]),
            CompatibilityStatus::PartiallyCompatible
        );
        assert_eq!(
            evaluate_compatibility(&s, "dayplan", "0.3.0", &["tasks.read"]),
            CompatibilityStatus::Compatible
        );

        let now = Instant::now();
        let mut cache = CompatibilityCache::new(Duration::from_secs(60));
        cache.insert("home", s, now);
        assert!(cache.get("home", now + Duration::from_secs(10)).is_some());
        assert!(cache.get("home", now + Duration::from_secs(61)).is_none());
    }
}

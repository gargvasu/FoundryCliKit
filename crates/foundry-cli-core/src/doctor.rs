//! Reusable local/network diagnostic (`doctor`) framework.

use serde::{Deserialize, Serialize};

/// Diagnostic outcome severity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skip,
}

/// Clearly separates offline local checks from backend network checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckScope {
    Local,
    Network,
}

/// Single diagnostic check item (must never contain secrets or tokens).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub name: String,
    pub scope: CheckScope,
    pub status: CheckStatus,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
}

/// Aggregated diagnostic report.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn push(&mut self, check: DoctorCheck) {
        self.checks.push(check);
    }

    #[must_use]
    pub fn has_failures(&self) -> bool {
        self.checks.iter().any(|c| c.status == CheckStatus::Fail)
    }

    #[must_use]
    pub fn render_human(&self) -> String {
        let mut out = String::new();
        for c in &self.checks {
            let tag = match c.status {
                CheckStatus::Pass => "PASS",
                CheckStatus::Warn => "WARN",
                CheckStatus::Fail => "FAIL",
                CheckStatus::Skip => "SKIP",
            };
            let scope = match c.scope {
                CheckScope::Local => "local",
                CheckScope::Network => "network",
            };
            out.push_str(&format!("[{tag}] ({scope}) {}: {}\n", c.name, c.summary));
            if let Some(rem) = &c.remediation {
                out.push_str(&format!("       -> {rem}\n"));
            }
        }
        out
    }
}

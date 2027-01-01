//! Opt-in phase-level performance profiler (disabled by default, zero credentials logged).

use std::time::Instant;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseTiming {
    pub phase: String,
    pub duration_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_timing: Option<String>,
}

/// Lightweight phase timer written to stderr or JSON only when explicitly enabled.
#[derive(Debug, Clone)]
pub struct PerfProfiler {
    enabled: bool,
    started: Instant,
    phases: Vec<PhaseTiming>,
}

impl PerfProfiler {
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            started: Instant::now(),
            phases: Vec::new(),
        }
    }

    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn record(
        &mut self,
        phase: impl Into<String>,
        duration_ms: f64,
        server_timing: Option<String>,
    ) {
        if !self.enabled {
            return;
        }
        self.phases.push(PhaseTiming {
            phase: phase.into(),
            duration_ms,
            server_timing,
        });
    }

    pub fn measure<T, F: FnOnce() -> T>(&mut self, phase: impl Into<String>, f: F) -> T {
        if !self.enabled {
            return f();
        }
        let t0 = Instant::now();
        let out = f();
        self.record(phase, t0.elapsed().as_secs_f64() * 1000.0, None);
        out
    }

    #[must_use]
    pub fn total_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    #[must_use]
    pub fn render_human(&self) -> String {
        if !self.enabled {
            return String::new();
        }
        let mut out = String::new();
        for p in &self.phases {
            out.push_str(&format!("[timing] {}: {:.2}ms", p.phase, p.duration_ms));
            if let Some(st) = &p.server_timing {
                out.push_str(&format!(" (server: {st})"));
            }
            out.push('\n');
        }
        out.push_str(&format!("[timing] total: {:.2}ms\n", self.total_ms()));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_is_noop_when_disabled_and_records_when_enabled() {
        let mut off = PerfProfiler::new(false);
        off.record("startup", 1.5, None);
        assert!(off.render_human().is_empty());

        let mut on = PerfProfiler::new(true);
        on.measure("work", || 1 + 1);
        on.record("api", 2.5, Some("app;dur=0.42".into()));
        let text = on.render_human();
        assert!(text.contains("[timing] work:"));
        assert!(text.contains("server: app;dur=0.42"));
    }
}

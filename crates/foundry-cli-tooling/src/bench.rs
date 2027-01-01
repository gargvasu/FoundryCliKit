//! Lightweight benchmark runner producing min/max/mean/p50/p95/p99, JSON/CSV, and baseline diffs.

use std::time::Instant;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchReport {
    pub name: String,
    pub iterations: usize,
    pub warmup: usize,
    pub errors: usize,
    pub min_ms: f64,
    pub max_ms: f64,
    pub mean_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub ops_per_sec: f64,
    pub os: String,
    pub arch: String,
}

impl BenchReport {
    #[must_use]
    pub fn to_csv_row(&self) -> String {
        format!(
            "{},{},{},{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.1}",
            self.name,
            self.iterations,
            self.warmup,
            self.errors,
            self.min_ms,
            self.max_ms,
            self.mean_ms,
            self.p50_ms,
            self.p95_ms,
            self.p99_ms,
            self.ops_per_sec
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchComparison {
    pub name: String,
    pub baseline_p95_ms: f64,
    pub current_p95_ms: f64,
    pub delta_pct: f64,
    pub within_budget: bool,
}

/// Executes `op` with `warmup` discarded iterations and `iterations` measured samples.
pub fn run_bench<F: FnMut() -> bool>(
    name: impl Into<String>,
    warmup: usize,
    iterations: usize,
    mut op: F,
) -> BenchReport {
    for _ in 0..warmup {
        let _ = op();
    }
    let mut samples = Vec::with_capacity(iterations);
    let mut errors = 0usize;
    let total_t0 = Instant::now();
    for _ in 0..iterations {
        let t0 = Instant::now();
        if !op() {
            errors += 1;
        }
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let total_secs = total_t0.elapsed().as_secs_f64().max(f64::EPSILON);
    samples.sort_by(f64::total_cmp);
    let n = samples.len().max(1);
    let min_ms = samples.first().copied().unwrap_or(0.0);
    let max_ms = samples.last().copied().unwrap_or(0.0);
    let mean_ms = samples.iter().sum::<f64>() / n as f64;
    let pct = |p: usize| samples.get((n - 1) * p / 100).copied().unwrap_or(0.0);
    BenchReport {
        name: name.into(),
        iterations,
        warmup,
        errors,
        min_ms,
        max_ms,
        mean_ms,
        p50_ms: pct(50),
        p95_ms: pct(95),
        p99_ms: pct(99),
        ops_per_sec: iterations as f64 / total_secs,
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
    }
}

/// Compares `current` p95 against `baseline` p95 with an allowed percentage regression budget.
#[must_use]
pub fn compare_baseline(
    baseline: &BenchReport,
    current: &BenchReport,
    max_regression_pct: f64,
) -> BenchComparison {
    let base = baseline.p95_ms.max(0.001);
    let delta_pct = ((current.p95_ms - base) / base) * 100.0;
    BenchComparison {
        name: current.name.clone(),
        baseline_p95_ms: baseline.p95_ms,
        current_p95_ms: current.p95_ms,
        delta_pct,
        within_budget: delta_pct <= max_regression_pct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bench_report_and_baseline_compare_work() {
        let r = run_bench("noop", 2, 10, || true);
        assert_eq!(r.iterations, 10);
        assert_eq!(r.errors, 0);
        assert!(r.ops_per_sec > 0.0);
        let cmp = compare_baseline(&r, &r, 10.0);
        assert!(cmp.within_budget);
    }
}

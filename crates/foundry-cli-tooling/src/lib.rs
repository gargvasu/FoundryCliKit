//! Opt-in timing profiler, benchmark runner (p50/p95/p99 + baseline compare),
//! clap command-tree documentation generator, and shell completion utilities.

pub mod bench;
pub mod docs;
pub mod profiler;
pub mod shell;

pub use bench::{BenchComparison, BenchReport, compare_baseline, run_bench};
pub use docs::{CommandDoc, generate_json_docs, generate_markdown_docs};
pub use profiler::{PerfProfiler, PhaseTiming};
pub use shell::{
    ShellInstallPlan, ShellKind, completion_status, generate_completion, install_completion,
    uninstall_completion,
};

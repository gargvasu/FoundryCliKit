//! Deterministic showcase of FoundryCliKit's reusable UI, visualization, profiling,
//! benchmarking, documentation, and completion components.

#![allow(clippy::print_stdout, clippy::print_stderr, reason = "CLI executable")]

use std::process::ExitCode;

use clap::{CommandFactory, Parser, Subcommand};
use foundry_cli_core::{CliError, GlobalFlags, TabularData, to_pretty_json, write_stdout_safe};
use foundry_cli_tooling::{
    PerfProfiler, ShellKind, generate_completion, generate_markdown_docs, run_bench,
};
use foundry_cli_ui::{
    TerminalCaps, Theme, render_banner, render_bar_chart, render_gauge, render_markdown_basic,
    render_panel, render_qr_code, render_sparkline,
};

#[derive(Debug, Parser)]
#[command(
    name = "showcase-cli",
    version,
    about = "FoundryCliKit UI, chart, benchmark, and docs showcase"
)]
struct Cli {
    #[command(flatten)]
    global: GlobalFlags,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Render deterministic banner, panel, bar chart, sparkline, gauge, markdown, and QR code.
    Demo,
    /// Render sample tabular data in the requested --format.
    Table,
    /// Run a local synthetic render benchmark.
    Bench {
        #[arg(long, default_value_t = 100)]
        iterations: usize,
    },
    /// Generate Markdown docs from this CLI's command tree.
    Docs,
    /// Generate shell completions.
    Completions { shell: ShellKind },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut profiler = PerfProfiler::new(cli.global.timing);
    let res = run(cli, &mut profiler);
    if profiler.is_enabled() {
        eprint!("{}", profiler.render_human());
    }
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            err.exit_code().into_process_code()
        }
    }
}

fn run(cli: Cli, profiler: &mut PerfProfiler) -> Result<(), CliError> {
    let mut out = std::io::stdout();
    let caps = TerminalCaps::detect(cli.global.no_color);
    let theme = Theme::Default;
    match cli.command {
        Commands::Demo => {
            let mut s = String::new();
            s.push_str(&render_banner(
                "FoundryCliKit",
                Some("Deterministic terminal showcase"),
            ));
            s.push('\n');
            s.push_str(&render_panel(
                "Status",
                "Single-owner BYOB CLI toolkit",
                caps,
                theme,
            ));
            s.push('\n');
            s.push_str(&render_bar_chart(
                &[
                    ("core", 12.0),
                    ("client", 48.0),
                    ("ui", 18.0),
                    ("mcp", 22.0),
                ],
                20,
                caps,
            ));
            s.push('\n');
            s.push_str(&format!(
                "Sparkline: {}\n",
                render_sparkline(&[2.0, 5.0, 3.0, 8.0, 6.0, 9.0, 4.0], caps)
            ));
            s.push_str(&format!("{}\n\n", render_gauge("Coverage", 86.5, 20, caps)));
            s.push_str(&render_markdown_basic(
                "# Notes\n## Highlights\n- Clean stdout\n- No silent plaintext fallback",
                caps,
                theme,
            ));
            if let Some(qr) = render_qr_code("https://example.com/device", caps.unicode) {
                s.push('\n');
                s.push_str(&qr);
                s.push('\n');
            }
            write_stdout_safe(&mut out, &s)?;
        }
        Commands::Table => {
            let t = TabularData::new(
                vec!["crate".into(), "role".into(), "network".into()],
                vec![
                    vec![
                        "foundry-cli-core".into(),
                        "config & output".into(),
                        "no".into(),
                    ],
                    vec![
                        "foundry-cli-client".into(),
                        "auth & compat".into(),
                        "yes".into(),
                    ],
                    vec![
                        "foundry-cli-mcp".into(),
                        "local stdio MCP".into(),
                        "optional".into(),
                    ],
                ],
            );
            write_stdout_safe(&mut out, &t.render(cli.global.format)?)?;
        }
        Commands::Bench { iterations } => {
            let report = profiler.measure("bench_run", || {
                run_bench("sparkline_render", 10, iterations, || {
                    !render_sparkline(&[1.0, 2.0, 3.0, 4.0, 5.0], TerminalCaps::plain()).is_empty()
                })
            });
            write_stdout_safe(&mut out, &to_pretty_json(&report)?)?;
        }
        Commands::Docs => {
            write_stdout_safe(&mut out, &generate_markdown_docs(&Cli::command()))?;
        }
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            write_stdout_safe(
                &mut out,
                &generate_completion(&mut cmd, "showcase-cli", shell),
            )?;
        }
    }
    Ok(())
}

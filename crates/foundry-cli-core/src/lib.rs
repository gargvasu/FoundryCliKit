//! Core CLI infrastructure for FoundryCliKit applications.

pub mod config;
pub mod doctor;
pub mod error;
pub mod host_meta;
pub mod metadata;
pub mod output;

use clap::Args;

pub use config::{
    AppConfig, CONFIG_SCHEMA_VERSION, ProfileConfig, default_config_path, validate_backend_url,
};
pub use doctor::{CheckScope, CheckStatus, DoctorCheck, DoctorReport};
pub use error::{CliError, ExitCode};
pub use host_meta::{
    DEFAULT_EXPIRY_WARNING_SECS, HostMetadata, PrivacyMode, discover_host_metadata,
    format_expiry_warning, parse_duration_secs,
};
pub use metadata::{ClientMetadata, ClientType, generate_installation_id, sanitize_terminal_text};
pub use output::{
    OutputFormat, TabularData, csv_escape, md_escape, to_pretty_json, write_stdout_safe,
};

/// Reusable global CLI flags that apps can flatten into their root `clap::Parser`.
#[derive(Debug, Clone, Args, Default)]
pub struct GlobalFlags {
    /// Named backend connection profile override.
    #[arg(long, global = true, env = "FOUNDRY_PROFILE")]
    pub profile: Option<String>,

    /// Output format for command results.
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Table)]
    pub format: OutputFormat,

    /// Suppress non-essential output.
    #[arg(long, short, global = true)]
    pub quiet: bool,

    /// Increase diagnostic verbosity on stderr.
    #[arg(long, short, global = true)]
    pub verbose: bool,

    /// Disable ANSI color output.
    #[arg(long, global = true, env = "NO_COLOR")]
    pub no_color: bool,

    /// Refuse interactive prompts (for scripts and CI).
    #[arg(long, global = true)]
    pub non_interactive: bool,

    /// Emit opt-in command timing diagnostics to stderr.
    #[arg(long, global = true)]
    pub timing: bool,
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn config_https_enforcement_and_profile_lifecycle() {
        let mut cfg = AppConfig::default();
        assert!(cfg.add_profile("bad", "http://example.com", false).is_err());
        assert!(cfg.add_profile("bad", "http://example.com", true).is_err());
        assert!(
            cfg.add_profile("creds", "https://user:pw@example.com", false)
                .is_err()
        );
        cfg.add_profile("dev", "http://127.0.0.1:8080/", true)
            .unwrap();
        assert_eq!(cfg.profiles["dev"].url, "http://127.0.0.1:8080");
        cfg.add_profile("prod", "https://app.example.com/", false)
            .unwrap();
        cfg.use_profile("prod").unwrap();
        cfg.rename_profile("prod", "home").unwrap();
        assert_eq!(cfg.active_profile.as_deref(), Some("home"));
        cfg.validate().unwrap();

        let dir = std::env::temp_dir().join(format!("fck-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        cfg.save(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        assert_eq!(loaded, cfg);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn output_formats_and_ansi_sanitization() {
        let table = TabularData::new(
            vec!["id".into(), "title".into()],
            vec![vec!["t1".into(), "Hello, \x1b[31mWorld\x1b[0m|ok".into()]],
        );
        let csv = table.render(OutputFormat::Csv).unwrap();
        assert!(csv.contains("\"Hello, World|ok\""));
        let md = table.render(OutputFormat::Markdown).unwrap();
        assert!(md.contains("Hello, World\\|ok"));
        let json = table.render(OutputFormat::Json).unwrap();
        assert!(json.contains("\"id\": \"t1\""));
        let quiet = table.render(OutputFormat::Quiet).unwrap();
        assert_eq!(quiet, "t1\n");
        let tbl = table.render(OutputFormat::Table).unwrap();
        assert!(!tbl.contains("\x1b["));
    }

    #[test]
    fn doctor_report_and_exit_codes() {
        assert_eq!(CliError::Auth("nope".into()).exit_code(), ExitCode::Auth);
        let mut r = DoctorReport::default();
        r.push(DoctorCheck {
            name: "config".into(),
            scope: CheckScope::Local,
            status: CheckStatus::Pass,
            summary: "ok".into(),
            remediation: None,
        });
        assert!(!r.has_failures());
        assert!(r.render_human().contains("[PASS] (local) config: ok"));
    }

    #[test]
    fn config_rejects_symlinks_and_supports_concurrent_atomic_writes() {
        let dir = std::env::temp_dir().join(format!("fck-cfg-conc-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");

        let handles: Vec<_> = (0..4)
            .map(|i| {
                let p = path.clone();
                std::thread::spawn(move || {
                    let mut cfg = AppConfig::default();
                    cfg.add_profile(&format!("p{i}"), "https://app.example.com", false)
                        .unwrap();
                    cfg.save(&p).unwrap();
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let loaded = AppConfig::load(&path).unwrap();
        loaded.validate().unwrap();
        assert!(
            loaded
                .redacted_toml()
                .unwrap()
                .contains("schema_version = 1")
        );

        #[cfg(unix)]
        {
            let link = dir.join("link.toml");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(AppConfig::load(&link).is_err());
            assert!(loaded.save(&link).is_err());
        }

        // Multiline control & ANSI escape sanitization
        let dirty = "line1\x1b[31mred\x1b[0m\r\n\x07line2";
        let clean = sanitize_terminal_text(dirty);
        assert!(!clean.contains('\x1b'));
        assert!(!clean.contains('\x07'));
        assert!(!clean.contains('\r'));
        std::fs::remove_dir_all(dir).ok();
    }
}

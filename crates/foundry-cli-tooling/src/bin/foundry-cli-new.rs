//! Standalone generator creating an independent FoundryCliKit CLI executable crate.

#![allow(clippy::print_stdout, clippy::print_stderr, reason = "generator CLI")]

use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, ValueEnum};

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Profile {
    Local,
    Backend,
    Rich,
    Mcp,
}

#[derive(Debug, Parser)]
#[command(
    name = "foundry-cli-new",
    about = "Generate an independent FoundryCliKit CLI app"
)]
struct Args {
    /// Application slug (lowercase ASCII, digits, '-', '_').
    slug: String,
    /// Output directory (defaults to ./<slug>).
    #[arg(long)]
    dir: Option<PathBuf>,
    /// Feature profile to scaffold.
    #[arg(long, value_enum, default_value_t = Profile::Local)]
    profile: Profile,
    /// Local path dependency to FoundryCliKit (for development).
    #[arg(long)]
    foundry_cli_path: Option<PathBuf>,
    /// Remote Git repository URL for pinned external dependency.
    #[arg(long)]
    foundry_cli_git: Option<String>,
    /// Explicit Git commit SHA or tag (required with --foundry-cli-git).
    #[arg(long)]
    foundry_cli_rev: Option<String>,
}

fn dep_spec(crate_name: &str, args: &Args) -> Result<String, String> {
    if let (Some(git), Some(rev)) = (&args.foundry_cli_git, &args.foundry_cli_rev) {
        return Ok(format!(
            "{crate_name} = {{ git = \"{git}\", rev = \"{rev}\" }}"
        ));
    }
    if args.foundry_cli_git.is_some() {
        return Err("--foundry-cli-rev is required with --foundry-cli-git".into());
    }
    if let Some(p) = &args.foundry_cli_path {
        return Ok(format!(
            "{crate_name} = {{ path = \"{}/crates/{crate_name}\" }}",
            p.display()
        ));
    }
    Err("specify either --foundry-cli-path or (--foundry-cli-git + --foundry-cli-rev)".into())
}

fn run(args: &Args) -> Result<(), String> {
    let valid_slug = !args.slug.is_empty()
        && args
            .slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'));
    if !valid_slug {
        return Err("slug must contain only lowercase ASCII, digits, '-', or '_'".into());
    }
    let out = args
        .dir
        .clone()
        .unwrap_or_else(|| PathBuf::from(&args.slug));
    if out.exists() {
        return Err(format!("destination already exists: {}", out.display()));
    }
    let mut deps = vec![dep_spec("foundry-cli-core", args)?];
    match args.profile {
        Profile::Local => {}
        Profile::Backend => {
            deps.push(dep_spec("foundry-cli-secrets", args)?);
            deps.push(dep_spec("foundry-cli-client", args)?);
        }
        Profile::Rich => {
            deps.push(dep_spec("foundry-cli-ui", args)?);
            deps.push(dep_spec("foundry-cli-tooling", args)?);
        }
        Profile::Mcp => {
            deps.push(dep_spec("foundry-cli-secrets", args)?);
            deps.push(dep_spec("foundry-cli-client", args)?);
            deps.push(dep_spec("foundry-cli-mcp", args)?);
        }
    }

    fs::create_dir_all(out.join("src")).map_err(|e| e.to_string())?;
    let cargo_toml = format!(
        "[package]\nname = \"{slug}\"\nversion = \"0.1.0\"\nedition = \"2024\"\nrust-version = \"1.100\"\npublish = false\nlicense = \"PolyForm-Noncommercial-1.0.0\"\n\n[dependencies]\nclap = {{ version = \"4\", features = [\"derive\", \"env\"] }}\n{deps}\n\n[lints.rust]\nunsafe_code = \"forbid\"\n",
        slug = args.slug,
        deps = deps.join("\n"),
    );
    fs::write(out.join("Cargo.toml"), cargo_toml).map_err(|e| e.to_string())?;
    fs::write(
        out.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.100.0\"\nprofile = \"minimal\"\ncomponents = [\"clippy\", \"rustfmt\"]\n",
    )
    .map_err(|e| e.to_string())?;

    let main_rs = format!(
        "use clap::Parser;\nuse foundry_cli_core::{{GlobalFlags, TabularData, write_stdout_safe}};\n\n#[derive(Debug, Parser)]\n#[command(name = \"{slug}\", about = \"Generated FoundryCliKit application\")]\nstruct Cli {{\n    #[command(flatten)]\n    global: GlobalFlags,\n}}\n\nfn main() {{\n    let cli = Cli::parse();\n    let table = TabularData::new(\n        vec![\"app\".into(), \"status\".into()],\n        vec![vec![\"{slug}\".into(), \"ok\".into()]],\n    );\n    if let Ok(rendered) = table.render(cli.global.format) {{\n        let mut out = std::io::stdout();\n        drop(write_stdout_safe(&mut out, &rendered));\n    }}\n}}\n\n#[cfg(test)]\nmod tests {{\n    use super::*;\n    use foundry_cli_core::OutputFormat;\n\n    #[test]\n    fn renders_json_output() {{\n        let t = TabularData::new(vec![\"k\".into()], vec![vec![\"v\".into()]]);\n        assert!(t.render(OutputFormat::Json).is_ok());\n    }}\n}}\n",
        slug = args.slug
    );
    fs::write(out.join("src/main.rs"), main_rs).map_err(|e| e.to_string())?;
    println!(
        "foundry-cli-new: created '{}' at {}",
        args.slug,
        out.display()
    );
    Ok(())
}

fn main() -> ExitCode {
    let args = Args::parse();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("foundry-cli-new: error: {err}");
            ExitCode::FAILURE
        }
    }
}

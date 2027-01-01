//! Reference FoundryKit-connected CLI and local stdio MCP server built on FoundryCliKit.

#![allow(clippy::print_stdout, clippy::print_stderr, reason = "CLI executable")]

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{CommandFactory, Parser, Subcommand};
use foundry_cli_client::{HttpClient, evaluate_compatibility};
use foundry_cli_core::{
    AppConfig, CliError, ClientMetadata, ClientType, GlobalFlags, TabularData, default_config_path,
    to_pretty_json, write_stdout_safe,
};
use foundry_cli_mcp::{McpServer, ToolSpec, generate_claude_config};
use foundry_cli_secrets::{CredentialKey, EnvProvider, SecretProvider};
use foundry_cli_tooling::{PerfProfiler, ShellKind, generate_completion, generate_markdown_docs};
use serde_json::json;

const APP_SLUG: &str = "reference-cli";

#[derive(Debug, Parser)]
#[command(
    name = "reference-cli",
    version,
    about = "FoundryKit-connected reference CLI + local stdio MCP"
)]
struct Cli {
    #[command(flatten)]
    global: GlobalFlags,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect backend compatibility metadata.
    Compatibility {
        #[arg(long)]
        url: String,
        #[arg(long)]
        allow_insecure_loopback: bool,
        #[arg(long, default_value = "reference-cli")]
        expected_app: String,
    },
    /// Inspect authenticated credential identity via env token.
    Whoami {
        #[arg(long)]
        url: String,
        #[arg(long)]
        allow_insecure_loopback: bool,
        #[arg(long, default_value = "FOUNDRY_TOKEN")]
        token_env: String,
    },
    /// Run or configure the local stdio MCP server.
    Mcp {
        #[command(subcommand)]
        action: McpAction,
    },
    /// Show generated installation metadata (no hostnames/usernames).
    DeviceInfo,
    /// Generate Markdown docs from the live command tree.
    Docs,
    /// Generate shell completions.
    Completions { shell: ShellKind },
}

#[derive(Debug, Subcommand)]
enum McpAction {
    /// Serve local stdio MCP JSON-RPC 2.0.
    Serve {
        #[arg(long)]
        stdio: bool,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        url: Option<String>,
        #[arg(long)]
        allow_insecure_loopback: bool,
        #[arg(long, default_value = "FOUNDRY_TOKEN")]
        token_env: String,
    },
    /// Print secret-free Claude Desktop MCP config snippet.
    Config {
        #[arg(long)]
        profile: Option<String>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut profiler = PerfProfiler::new(cli.global.timing);
    let res = run(cli, &mut profiler).await;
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

async fn run(cli: Cli, profiler: &mut PerfProfiler) -> Result<(), CliError> {
    let mut stdout = std::io::stdout();
    match cli.command {
        Commands::Compatibility {
            url,
            allow_insecure_loopback,
            expected_app,
        } => {
            let client = HttpClient::new(&url, allow_insecure_loopback)?;
            let resp = client.fetch_compatibility().await?;
            let status =
                evaluate_compatibility(&resp, &expected_app, env!("CARGO_PKG_VERSION"), &[]);
            let out = to_pretty_json(&json!({ "status": status, "compatibility": resp }))?;
            write_stdout_safe(&mut stdout, &out)?;
        }
        Commands::Whoami {
            url,
            allow_insecure_loopback,
            token_env,
        } => {
            let provider = EnvProvider {
                var_name: token_env,
            };
            let key = CredentialKey::new(APP_SLUG, &url, "env");
            let cred = provider
                .load(&key)?
                .ok_or_else(|| CliError::Auth("token env var not set".into()))?;
            let client = HttpClient::new(&url, allow_insecure_loopback)?;
            let who = client.whoami(&cred.token).await?;
            write_stdout_safe(&mut stdout, &to_pretty_json(&who)?)?;
        }
        Commands::Mcp { action } => match action {
            McpAction::Serve {
                read_only,
                url,
                allow_insecure_loopback,
                token_env,
                ..
            } => {
                let mut srv = McpServer::new(APP_SLUG, env!("CARGO_PKG_VERSION"))
                    .with_read_only(read_only)
                    .with_timeout(Duration::from_secs(15));
                srv.register_tool(
                    ToolSpec {
                        name: "device_info".into(),
                        description: "Return anonymous installation metadata (no secrets)".into(),
                        input_schema: json!({ "type": "object", "properties": {} }),
                        read_only: true,
                        required_scopes: vec![],
                    },
                    Arc::new(|_| {
                        Box::pin(async {
                            let cfg = AppConfig::default();
                            let meta = ClientMetadata::new(
                                cfg.installation_id,
                                APP_SLUG,
                                env!("CARGO_PKG_VERSION"),
                                ClientType::LocalMcp,
                            );
                            serde_json::to_value(meta).map_err(|e| e.to_string())
                        })
                    }),
                );
                if let Some(url) = url {
                    let client = Arc::new(HttpClient::new(&url, allow_insecure_loopback)?);
                    let url_for_key = url;
                    let token_env_name = token_env;
                    srv.register_tool(
                        ToolSpec {
                            name: "backend_whoami".into(),
                            description: "Inspect authenticated backend credential identity".into(),
                            input_schema: json!({ "type": "object", "properties": {} }),
                            read_only: true,
                            required_scopes: vec![],
                        },
                        Arc::new(move |_| {
                            let client = Arc::clone(&client);
                            let url_for_key = url_for_key.clone();
                            let token_env_name = token_env_name.clone();
                            Box::pin(async move {
                                let provider = EnvProvider {
                                    var_name: token_env_name,
                                };
                                let key = CredentialKey::new(APP_SLUG, &url_for_key, "env");
                                let cred = provider
                                    .load(&key)
                                    .map_err(|e| e.to_string())?
                                    .ok_or_else(|| "token env var not set".to_owned())?;
                                let who = client
                                    .whoami(&cred.token)
                                    .await
                                    .map_err(|e| e.to_string())?;
                                serde_json::to_value(who).map_err(|e| e.to_string())
                            })
                        }),
                    );
                }
                srv.serve_stdio().await?;
            }
            McpAction::Config { profile } => {
                let snippet = generate_claude_config(APP_SLUG, APP_SLUG, profile.as_deref());
                write_stdout_safe(&mut stdout, &to_pretty_json(&snippet)?)?;
            }
        },
        Commands::DeviceInfo => {
            let cfg_path = default_config_path(APP_SLUG);
            let cfg = profiler.measure("config_load", || AppConfig::load(&cfg_path))?;
            let meta = ClientMetadata::new(
                cfg.installation_id,
                APP_SLUG,
                env!("CARGO_PKG_VERSION"),
                ClientType::InteractiveCli,
            );
            let table = TabularData::new(
                vec!["field".into(), "value".into()],
                vec![
                    vec!["installation_id".into(), meta.installation_id],
                    vec!["platform".into(), meta.platform],
                    vec!["arch".into(), meta.arch],
                    vec!["framework_version".into(), meta.framework_version],
                ],
            );
            write_stdout_safe(&mut stdout, &table.render(cli.global.format)?)?;
        }
        Commands::Docs => {
            let md = generate_markdown_docs(&Cli::command());
            write_stdout_safe(&mut stdout, &md)?;
        }
        Commands::Completions { shell } => {
            let mut cmd = Cli::command();
            let script = generate_completion(&mut cmd, APP_SLUG, shell);
            write_stdout_safe(&mut stdout, &script)?;
        }
    }
    Ok(())
}

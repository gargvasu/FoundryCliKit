//! Generates GitHub-compatible Markdown and JSON documentation directly from a `clap::Command`.

use clap::Command;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandDoc {
    pub name: String,
    pub about: String,
    pub flags: Vec<String>,
    pub subcommands: Vec<CommandDoc>,
}

/// Walks a `clap::Command` tree recursively into structured metadata.
#[must_use]
pub fn collect_command_doc(cmd: &Command) -> CommandDoc {
    let flags = cmd
        .get_arguments()
        .filter(|a| !a.is_hide_set() && a.get_id() != "help" && a.get_id() != "version")
        .map(|a| {
            a.get_long()
                .map_or_else(|| a.get_id().to_string(), |l| format!("--{l}"))
        })
        .collect();
    let subcommands = cmd
        .get_subcommands()
        .filter(|s| !s.is_hide_set() && s.get_name() != "help")
        .map(collect_command_doc)
        .collect();
    CommandDoc {
        name: cmd.get_name().to_owned(),
        about: cmd
            .get_about()
            .map(std::string::ToString::to_string)
            .unwrap_or_default(),
        flags,
        subcommands,
    }
}

/// Renders recursive GitHub-compatible Markdown docs from a `clap::Command`.
#[must_use]
pub fn generate_markdown_docs(cmd: &Command) -> String {
    let doc = collect_command_doc(cmd);
    let mut out = String::new();
    render_md(&doc, 1, &mut out);
    out
}

fn render_md(doc: &CommandDoc, depth: usize, out: &mut String) {
    let hashes = "#".repeat(depth.min(6));
    out.push_str(&format!("{hashes} `{}`\n\n", doc.name));
    if !doc.about.is_empty() {
        out.push_str(&format!("{}\n\n", doc.about));
    }
    if !doc.flags.is_empty() {
        out.push_str("Flags: ");
        out.push_str(
            &doc.flags
                .iter()
                .map(|f| format!("`{f}`"))
                .collect::<Vec<_>>()
                .join(", "),
        );
        out.push_str("\n\n");
    }
    for sub in &doc.subcommands {
        render_md(sub, depth + 1, out);
    }
}

/// Renders JSON documentation metadata from a `clap::Command`.
///
/// # Errors
/// Returns serialization error string on failure.
pub fn generate_json_docs(cmd: &Command) -> Result<String, String> {
    let doc = collect_command_doc(cmd);
    serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn generates_markdown_and_json_from_clap_tree() {
        let cmd = Command::new("demo")
            .about("Demo CLI")
            .subcommand(Command::new("ping").about("Check health"));
        let md = generate_markdown_docs(&cmd);
        assert!(md.contains("# `demo`"));
        assert!(md.contains("## `ping`"));
        let json = generate_json_docs(&cmd).unwrap();
        assert!(json.contains("\"name\": \"demo\""));
    }
}

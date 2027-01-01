//! Compiled binary E2E tests for `reference-cli` (CLI output, docs, completions,
//! secret-free MCP config, and live stdio JSON-RPC 2.0 MCP round-trip).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::process::{Command, Stdio};

#[test]
fn reference_cli_binary_supports_device_info_docs_completions_and_mcp_stdio() {
    let bin = env!("CARGO_BIN_EXE_reference-cli");

    let dev = Command::new(bin)
        .args(["device-info", "--format", "json"])
        .output()
        .unwrap();
    assert!(dev.status.success());
    let dev_json: serde_json::Value = serde_json::from_slice(&dev.stdout).unwrap();
    assert!(
        dev_json
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["field"] == "installation_id")
    );

    let docs = Command::new(bin).args(["docs"]).output().unwrap();
    assert!(docs.status.success());
    let docs_str = String::from_utf8(docs.stdout).unwrap();
    assert!(docs_str.contains("# `reference-cli`"));
    assert!(docs_str.contains("`mcp`"));

    let comp = Command::new(bin)
        .args(["completions", "zsh"])
        .output()
        .unwrap();
    assert!(comp.status.success());
    assert!(String::from_utf8(comp.stdout).unwrap().contains("#compdef"));

    let cfg = Command::new(bin)
        .args(["mcp", "config", "--profile", "mcp"])
        .output()
        .unwrap();
    assert!(cfg.status.success());
    let cfg_str = String::from_utf8(cfg.stdout).unwrap();
    assert!(!cfg_str.contains("token"));
    assert!(!cfg_str.contains("Bearer"));

    // Live stdio MCP JSON-RPC 2.0 round-trip
    let mut child = Command::new(bin)
        .args(["mcp", "serve", "--stdio", "--read-only"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":1,"method":"initialize"}}"#).unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
        )
        .unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":2,"method":"ping"}}"#).unwrap();
        writeln!(stdin, r#"{{"jsonrpc":"2.0","id":3,"method":"tools/list"}}"#).unwrap();
        writeln!(
            stdin,
            r#"{{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{{"name":"device_info","arguments":{{}}}}}}"#
        )
        .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(out.stderr.is_empty());
    let stdout = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[2]["result"]["tools"][0]["name"], "device_info");
    assert_eq!(lines[3]["result"]["isError"], false);
}

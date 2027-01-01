//! Local stdio MCP (Model Context Protocol) JSON-RPC 2.0 server.
//!
//! Security boundaries:
//! - Strictly local `stdio` transport (stdout carries JSON-RPC only; logs go to stderr).
//! - Explicit tool allowlists and `read_only` mode.
//! - Per-call timeout and zero arbitrary shell execution tools.
//! - Generated client configs never embed plaintext Bearer tokens.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

pub type ToolFuture = Pin<Box<dyn Future<Output = Result<Value, String>> + Send>>;
pub type ToolHandler = Arc<dyn Fn(Value) -> ToolFuture + Send + Sync>;

/// Metadata describing a registered MCP tool.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
    pub read_only: bool,
    pub required_scopes: Vec<String>,
}

/// Configured local MCP tool registry enforcing allowlists, read-only mode, and timeouts.
pub struct McpServer {
    pub server_name: String,
    pub server_version: String,
    pub read_only: bool,
    pub call_timeout: Duration,
    allowlist: Option<BTreeSet<String>>,
    tools: BTreeMap<String, (ToolSpec, ToolHandler)>,
}

impl McpServer {
    #[must_use]
    pub fn new(server_name: impl Into<String>, server_version: impl Into<String>) -> Self {
        Self {
            server_name: server_name.into(),
            server_version: server_version.into(),
            read_only: false,
            call_timeout: Duration::from_secs(30),
            allowlist: None,
            tools: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    #[must_use]
    pub fn with_allowlist(mut self, allowed: impl IntoIterator<Item = String>) -> Self {
        self.allowlist = Some(allowed.into_iter().collect());
        self
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.call_timeout = timeout;
        self
    }

    pub fn register_tool(&mut self, spec: ToolSpec, handler: ToolHandler) {
        self.tools.insert(spec.name.clone(), (spec, handler));
    }

    fn is_permitted(&self, spec: &ToolSpec) -> bool {
        if self.read_only && !spec.read_only {
            return false;
        }
        match &self.allowlist {
            Some(set) => set.contains(&spec.name),
            None => true,
        }
    }

    /// Lists all active tools permitted by `read_only` and `allowlist`.
    #[must_use]
    pub fn visible_tools(&self) -> Vec<ToolSpec> {
        self.tools
            .values()
            .filter(|(s, _)| self.is_permitted(s))
            .map(|(s, _)| s.clone())
            .collect()
    }

    /// Handles a single JSON-RPC 2.0 request value, returning `None` for notifications.
    pub async fn handle_message(&self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        // Notifications have no id and produce no reply.
        if id.is_none() || method.starts_with("notifications/") {
            return None;
        }
        let req_id = id?;

        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false },
                    "resources": { "listChanged": false }
                },
                "serverInfo": {
                    "name": self.server_name,
                    "version": self.server_version
                }
            })),
            "tools/list" => {
                let tools: Vec<Value> = self
                    .visible_tools()
                    .into_iter()
                    .map(|t| {
                        json!({
                            "name": t.name,
                            "description": t.description,
                            "inputSchema": t.input_schema
                        })
                    })
                    .collect();
                Ok(json!({ "tools": tools }))
            }
            "resources/list" => Ok(json!({ "resources": [] })),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let Some((spec, handler)) = self.tools.get(name) else {
                    return Some(json_rpc_error(
                        req_id,
                        -32601,
                        &format!("unknown tool: {name}"),
                    ));
                };
                if !self.is_permitted(spec) {
                    return Some(json_rpc_error(
                        req_id,
                        -32001,
                        &format!("tool '{name}' is blocked by server policy"),
                    ));
                }
                match tokio::time::timeout(self.call_timeout, handler(args)).await {
                    Ok(Ok(value)) => Ok(json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".into())
                        }],
                        "structuredContent": value,
                        "isError": false
                    })),
                    Ok(Err(err)) => Ok(json!({
                        "content": [{ "type": "text", "text": err }],
                        "isError": true
                    })),
                    Err(_) => Ok(json!({
                        "content": [{ "type": "text", "text": "tool execution timed out" }],
                        "isError": true
                    })),
                }
            }
            other => {
                return Some(json_rpc_error(
                    req_id,
                    -32601,
                    &format!("method not found: {other}"),
                ));
            }
        };

        Some(match result {
            Ok(res) => json!({ "jsonrpc": "2.0", "id": req_id, "result": res }),
            Err(err) => err,
        })
    }

    /// Runs the JSON-RPC 2.0 server loop over `stdin` / `stdout` (one JSON object per line).
    ///
    /// # Errors
    /// Returns [`std::io::Error`] on stream I/O failure.
    pub async fn serve_stdio(&self) -> std::io::Result<()> {
        let stdin = tokio::io::stdin();
        let mut stdout = tokio::io::stdout();
        let mut lines = BufReader::new(stdin).lines();

        while let Some(line) = lines.next_line().await? {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
                let err = json_rpc_error(Value::Null, -32700, "parse error");
                write_line(&mut stdout, &err).await?;
                continue;
            };
            if let Some(reply) = self.handle_message(&msg).await {
                write_line(&mut stdout, &reply).await?;
            }
        }
        Ok(())
    }
}

async fn write_line<W: AsyncWriteExt + Unpin>(
    writer: &mut W,
    value: &Value,
) -> std::io::Result<()> {
    let mut encoded = serde_json::to_vec(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    encoded.push(b'\n');
    writer.write_all(&encoded).await?;
    writer.flush().await
}

fn json_rpc_error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

/// Generates a secret-free MCP client config snippet (e.g., for Claude Desktop).
#[must_use]
pub fn generate_claude_config(server_key: &str, command: &str, profile: Option<&str>) -> Value {
    let mut args = vec!["mcp", "serve", "--stdio"]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if let Some(p) = profile {
        args.push("--profile".to_owned());
        args.push(p.to_owned());
    }
    json!({
        "mcpServers": {
            server_key: {
                "command": command,
                "args": args
            }
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mcp_roundtrip_read_only_allowlist_and_secret_free_config() {
        let mut srv = McpServer::new("demo-mcp", "0.1.0")
            .with_read_only(true)
            .with_allowlist(["ping".to_owned()]);
        srv.register_tool(
            ToolSpec {
                name: "ping".into(),
                description: "Read-only health check".into(),
                input_schema: json!({ "type": "object" }),
                read_only: true,
                required_scopes: vec!["tasks:read".into()],
            },
            Arc::new(|_| Box::pin(async { Ok(json!({ "pong": true })) })),
        );
        srv.register_tool(
            ToolSpec {
                name: "wipe".into(),
                description: "Mutating tool".into(),
                input_schema: json!({ "type": "object" }),
                read_only: false,
                required_scopes: vec!["tasks:write".into()],
            },
            Arc::new(|_| Box::pin(async { Ok(json!({ "wiped": true })) })),
        );

        let init = srv
            .handle_message(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}))
            .await
            .unwrap();
        assert_eq!(init["result"]["protocolVersion"], MCP_PROTOCOL_VERSION);

        let list = srv
            .handle_message(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
            .await
            .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 1);
        assert_eq!(list["result"]["tools"][0]["name"], "ping");

        let ok_call = srv
            .handle_message(
                &json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"ping"}}),
            )
            .await
            .unwrap();
        assert_eq!(ok_call["result"]["structuredContent"]["pong"], true);

        let blocked = srv
            .handle_message(
                &json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"wipe"}}),
            )
            .await
            .unwrap();
        assert_eq!(blocked["error"]["code"], -32001);

        let cfg = generate_claude_config("demo", "demo-cli", Some("mcp"));
        assert!(!cfg.to_string().contains("token"));
        assert!(!cfg.to_string().contains("Bearer"));
    }
}

# ADR 0003 — Local Stdio MCP Boundaries

- **Status:** Accepted
- **Date:** 2027-01-01

## Decision

1. Initial MCP support is strictly local `stdio` JSON-RPC 2.0 (no remote HTTP MCP hosting).
2. `stdout` carries exclusively framed JSON-RPC messages; all logs and diagnostics go to `stderr`.
3. Every server supports explicit tool allowlists, `read_only` mode, bounded concurrency, and per-call timeout.
4. No arbitrary shell execution or unrestricted filesystem tool is provided.
5. Generated client configurations (e.g., Claude Desktop) never embed plaintext Bearer tokens.

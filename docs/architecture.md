# FoundryCliKit Architecture

FoundryCliKit is organized into **6 cohesive crates** (consolidating related capabilities instead of creating unnecessary micro-crates) so a minimal local CLI never pulls HTTP, TLS, authentication, MCP, or UI dependencies.

## Dependency Graph

```text
foundry-cli-core      (clap, serde, serde_json, toml, uuid, directories, unicode-width, thiserror)
  ├── foundry-cli-secrets  (zeroize, thiserror)
  ├── foundry-cli-ui       (unicode-width, qrcode)
  ├── foundry-cli-client   (reqwest[rustls], tokio, sha2, base64, getrandom, url, tracing) + secrets
  ├── foundry-cli-mcp      (serde_json, tokio, tracing)
  └── foundry-cli-tooling  (clap, clap_complete, serde_json)
```

## Design Principles

1. **Single-owner BYOB:** Every consuming app compiles to one standalone binary with optional backend profiles.
2. **No silent plaintext fallback:** `foundry-cli-secrets` requires explicit provider selection when OS keychain is unavailable.
3. **Shared app client for CLI & MCP:** Both CLI subcommands and MCP tools invoke the same typed client methods.
4. **Clean stdout discipline:** Machine-readable formats (`json`, `jsonl`, `csv`, `mcp stdio`) write exclusively to stdout; diagnostics, progress, and logs go to stderr.
5. **Advisory compatibility:** No auto-updates, binary downloads, or background version polling.

# ADR 0001 — Crate Boundaries and Consolidation

- **Status:** Accepted
- **Date:** 2027-01-01

## Decision

Consolidate FoundryCliKit into 6 cohesive crates rather than 9:
1. `foundry-cli-core` (CLI conventions, config, profiles, metadata, structured output, doctor)
2. `foundry-cli-secrets` (zeroized secrets & pluggable credential providers)
3. `foundry-cli-client` (safe HTTPS transport, PKCE/device auth, compatibility cache)
4. `foundry-cli-ui` (themes, tables, panels, charts, art, Markdown, QR codes)
5. `foundry-cli-mcp` (local stdio MCP JSON-RPC 2.0 server & config generator)
6. `foundry-cli-tooling` (profiler, benchmarks, docs generator, shell completions, `foundry-cli-new`)

## Consequences

- Minimal local CLIs depend only on `foundry-cli-core` (zero HTTP/TLS/MCP/UI bloat).
- Fewer crate boundaries reduce maintenance overhead for a single-owner toolkit.

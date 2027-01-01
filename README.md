# FoundryCliKit

Modular, security-first, cross-platform Rust toolkit for building single-owner BYOB CLI applications and local stdio MCP servers.

**FoundryCliKit is source-available software** licensed under the [PolyForm Noncommercial License 1.0.0](LICENSE) (not OSI-approved open-source software). See [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Crate Layout

| Crate | Purpose |
|---|---|
| `foundry-cli-core` | Clap conventions, stable exit codes, BYOB TOML config & profiles, random installation UUID & `ClientMetadata`, structured output (`table`/`text`/`json`/`jsonl`/`csv`/`markdown`/`quiet`), ANSI sanitization, `DoctorReport` |
| `foundry-cli-secrets` | `SecretString` (zeroized, redacted), `SecretProvider` trait, OS keychain (macOS), env, mounted file, and explicit `0600` headless file provider (zero silent plaintext fallback) |
| `foundry-cli-client` | HTTPS `reqwest` (rustls) transport (refuses cross-origin redirects, bounded bodies, `x-request-id`, `Server-Timing`, safe `Retry-After` retries), PKCE S256 & RFC 8628 device auth with atomic `ClientMetadata` & `slow_down`, `/api/compatibility` evaluator & TTL cache |
| `foundry-cli-ui` | `NO_COLOR`/TTY/`TERM=dumb` aware themes, tables, panels, status badges, Markdown rendering, ASCII banners, bar charts, sparklines, gauges, QR codes |
| `foundry-cli-mcp` | Local stdio MCP JSON-RPC 2.0 server (clean stdout, stderr logs), typed tool registry, allowlists, read-only mode, bounded concurrency & timeouts, secret-free client config generator |
| `foundry-cli-tooling` | Opt-in timing/profiling, benchmark runner (warmup/p50/p95/p99/JSON/CSV/baseline compare), clap docs-to-Markdown/JSON generator, shell completions + dry-run install, `foundry-cli-new` generator binary |

## Examples & Templates

- `examples/reference-cli` — FoundryKit-connected CLI + local stdio MCP server sharing one typed client
- `examples/showcase-cli` — Deterministic showcase of terminal UI, charts, art, structured output, profiling, benchmarks, docs, and completions
- `templates/cli-minimal` — Starter template consumed by `foundry-cli-new`

## Documentation

- [docs/requirements-matrix.md](docs/requirements-matrix.md) — P0/P1/P2 requirements completion matrix.
- [docs/reuse-assessment.md](docs/reuse-assessment.md) — M0 reuse audit of FoundryKit (`5446bff`) and DayPlan (`3564fe5`)
- [docs/architecture.md](docs/architecture.md) — Crate boundaries, dependency graph, and feature profiles
- [docs/security-threat-model.md](docs/security-threat-model.md) — Threat model and mandatory security invariants
- [docs/dayplan-adoption-plan.md](docs/dayplan-adoption-plan.md) — Plan for rebuilding DayPlan's CLI and adding local MCP on FoundryCliKit
- [docs/adr/](docs/adr/) — Architecture decision records

## Quick Start

```bash
make check
cargo run --example showcase-cli -- --help
```

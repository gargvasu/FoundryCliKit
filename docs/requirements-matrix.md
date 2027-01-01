# FoundryCliKit Requirements Matrix

| Area | Status | Notes / Evidence |
|---|---|---|
| Core CLI (`GlobalFlags`, `ExitCode`, `CliError`) | Implemented and tested | `foundry-cli-core` |
| BYOB TOML config, profiles, HTTPS-by-default, atomic `0600` writes, symlink refusal, concurrent save | Implemented and tested | `foundry-cli-core` unit + concurrency tests |
| Random UUID `installation_id` & `ClientMetadata` | Implemented and tested | Matches FoundryKit M11 wire contract |
| Structured output (`table`/`text`/`json`/`jsonl`/`csv`/`markdown`/`quiet`), ANSI/OSC sanitize, Unicode width, broken pipe | Implemented and tested | `foundry-cli-core` |
| `DoctorReport` (local vs network checks) | Implemented and tested | `foundry-cli-core` |
| Zeroized `SecretString`, `EnvProvider`, `MountedFileProvider`, `HeadlessFileProvider` (`0600`, symlink-safe) | Implemented and tested | `foundry-cli-secrets` |
| Native OS keychain (`keyring` macOS/Windows + Linux `secret-tool` stdin) | Implemented (macOS compiled; Linux/Windows runtime pending CI) | Zero `zbus` CVEs; explicit error with zero silent plaintext fallback |
| Safe HTTPS transport (`Policy::none()` redirect refusal, bounded body, `x-request-id`, `Server-Timing`, safe `Retry-After` GET-only retry) | Implemented and tested | `foundry-cli-client` `wiremock` suite |
| PKCE S256 & RFC 8628 device flow with atomic `ClientMetadata` & `slow_down` | Implemented and unit-tested | Live compiled-client vs FoundryKit server acceptance pending next pass |
| Compatibility discovery (`/api/compatibility` + `/api/v1/compatibility`) & TTL cache | Implemented and tested | `foundry-cli-client::compat` |
| Local stdio MCP JSON-RPC 2.0 (`initialize`, `ping`, `notifications/initialized`, `tools/list`, `tools/call`, allowlist, trusted `read_only`, `max_message_bytes`, concurrency semaphore, timeout, secret-free config) | Implemented and tested | Unit + compiled `reference-cli` stdio E2E |
| Rich terminal UI (panels, status badges, trees, horizontal/vertical bars, sparklines, gauges, line charts, histograms, calendar heatmaps, timelines, basic Markdown, QR codes, `NO_COLOR`/ASCII fallback) | Implemented and tested | `foundry-cli-ui` + `showcase-cli` |
| Opt-in `PerfProfiler` & `BenchReport` (warmup, min/max/mean/p50/p95/p99, CSV/JSON, baseline compare) | Implemented and tested | `foundry-cli-tooling` |
| Clap docs-to-Markdown/JSON & shell completions + safe dry-run install/status/uninstall | Implemented and tested | Temp-home install/status/uninstall tests |
| `foundry-cli-new` generator (`local`, `backend`, `rich`, `mcp`, emits `rust-toolchain.toml`) | Implemented and tested | All 4 profiles validated |
| Cross-platform CI (`ubuntu-latest`, `ubuntu-24.04-arm`, `macos-latest`, `windows-latest`) | Configured (remote execution pending push) | SHA-pinned actions, `permissions: contents: read` |
| Full-screen `ratatui` TUI, `inquire`/`indicatif` interactive widgets, `rmcp` SDK migration, external secret managers (1Password/Bitwarden/Vault), `clap_mangen` man pages, remote MCP | Explicitly deferred P1/P2 | Out of initial P0 scope |

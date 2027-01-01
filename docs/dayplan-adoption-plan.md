# DayPlan Adoption Plan for FoundryCliKit (Not Yet Executed)

When approved to rebuild DayPlan's CLI (`crates/dayplan-cli`) on FoundryCliKit:

1. **Pin FoundryCliKit Git revision** in DayPlan's `Cargo.toml` (explicit commit SHA, no local path overrides).
2. **Replace boilerplate in `dayplan-cli`:**
   - Adopt `foundry-cli-core` for `GlobalFlags`, TOML BYOB profiles (`dayplan profile ...`), persistent random `installation_id`, structured output (`table`/`json`/`jsonl`/`csv`/`markdown`/`quiet`), and `doctor`.
   - Adopt `foundry-cli-secrets` for macOS Keychain / explicit `0600` headless file / env / mounted-secret providers (zero silent plaintext fallback).
   - Adopt `foundry-cli-client` for `HttpClient` (no cross-origin redirects, `Retry-After`), PKCE S256 & RFC 8628 device auth with atomic `ClientMetadata` & `slow_down`, `whoami`, `rename`, `revoke`, and `/api/compatibility` TTL caching.
   - Adopt `foundry-cli-ui` for DayPlan's plan/history tables, progress gauges, QR code on headless login, and `NO_COLOR` support.
   - Adopt `foundry-cli-tooling` for `--timing` (`Server-Timing` integration), `dayplan docs`, and `dayplan completions`.
3. **Add local stdio MCP (`dayplan mcp serve --stdio`):**
   - Share the exact same typed `DayPlanClient` methods across CLI commands and MCP tools.
   - Expose read-only tools (`plan_get`, `tasks_list`, `history_list`) and explicit opt-in write tools (`tasks_create`, `tasks_complete`, `tasks_reschedule`).
   - Require a dedicated scoped MCP credential (never the owner's full session) and generate secret-free Claude Desktop config via `dayplan mcp config --client claude`.
4. **Verify:** Run DayPlan CLI E2E against an isolated staging server (never production credentials) covering PKCE, headless device flow, `slow_down`, `ClientMetadata` rename/revoke, compatibility warnings, all output formats, and MCP stdio `initialize`/`tools/list`/`tools/call`.

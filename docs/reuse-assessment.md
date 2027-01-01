# M0 Reuse Assessment: FoundryKit & DayPlan

Inspected read-only at:
- **FoundryKit** `main`: `5446bff6dc153670de065444b201de1f0eeb40e7` (M11 foundation: `ae0a295`)
- **DayPlan** `main`: `3564fe556627d57876c33688c4399575436be0b8` (`DayPlan-old` not accessed)

## Classification Matrix

| Existing Component | Source | Classification | Decision & Rationale |
|---|---|---|---|
| PKCE S256 & RFC 8628 wire contracts | FoundryKit `foundry-client` & `auth_routes.rs` | **Generalize** | Preserve exact wire schema (`code_challenge`, `device_code`, `user_code`, `interval_secs`, `status`, `slow_down`) while adding atomic `ClientMetadata`, `Retry-After`, and explicit `SecretProvider` integration |
| Credential storage (`security` + `0600` file) | FoundryKit `crates/foundry-client/src/lib.rs` | **Generalize** | Extract into `foundry-cli-secrets` with `SecretString` (zeroize), explicit provider selection, no silent plaintext fallback, env & mounted-file providers, and `(app, origin, profile)` isolation |
| HTTP transport (`reqwest` rustls) | FoundryKit `foundry-client` | **Generalize** | Add `Policy::none()` redirect refusal, bounded response size, `x-request-id`, `Server-Timing` capture, structured `ApiError`, and safe idempotent `Retry-After` backoff |
| `ClientMetadata` & `ClientType` | FoundryKit `crates/foundry-auth/src/tokens.rs` | **Reuse contract directly** | Mirror the exact JSON field names (`installation_id`, `installation_nickname`, `credential_nickname`, `client_app`, `client_version`, `framework_version`, `platform`, `arch`, `client_type`) with zero dependency on server-side `rusqlite`/`webauthn-rs` |
| Compatibility discovery protocol | FoundryKit `ADR 0006` / `/api/compatibility` | **Reuse contract directly** | Consume both `/api/compatibility` and `/api/v1/compatibility` with per-profile TTL caching and advisory classification (`Compatible`/`Outdated`/`PartiallyCompatible`/`Incompatible`/`Unknown`) |
| `foundry-cli` binary | FoundryKit `crates/foundry-client/src/main.rs` | **Keep intact in FoundryKit** | Leave untouched so existing consumers continue building cleanly; `foundry-cli-tooling` provides `foundry-cli-new` for new apps |
| `dayplan-cli` | DayPlan `crates/dayplan-cli/src/main.rs` | **Exclude from FoundryCliKit** | Domain commands remain exclusively in DayPlan; documented migration plan in `docs/dayplan-adoption-plan.md` |
| Server-side auth/DB/Swagger | FoundryKit `foundry-auth`, `foundry-server`, `foundry-admin` | **Exclude** | Strictly server-owned; FoundryCliKit never depends on server crates or creates circular dependencies |
| `scripts/secrets-check.sh` | FoundryKit `scripts/secrets-check.sh` | **Reuse through thin adapter** | Adapted to drop `.dockerignore` requirement for library toolkit |

## Why FoundryCliKit Does Not Depend Directly on `foundry-client`

`foundry-client` is lightweight, but pulling FoundryKit as a Git dependency would couple FoundryCliKit's release/build graph to FoundryKit's workspace and prevent standalone minimal local CLIs from compiling without HTTP/Git dependencies. Instead, FoundryCliKit implements the stable, versioned FoundryKit M11 HTTP/JSON contracts directly so there is zero circular dependency risk and FoundryKit remains in consumer-driven maintenance mode.

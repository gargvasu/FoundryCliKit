# Security Threat Model

| Threat | Mitigation |
|---|---|
| Credential theft from config/logs | `SecretString` zeroizes memory on drop and redacts `Debug`/`Display`; config files never store secrets |
| Silent plaintext credential storage | `SecretProvider` requires explicit `HeadlessFile` opt-in (`0600`, atomic temp+rename) and clearly documents that filesystem permissions are not encryption |
| Cross-origin credential leakage on redirects | `reqwest::redirect::Policy::none()` refuses automatic redirects so Bearer tokens can never be forwarded to a different backend |
| HTTPS downgrade | Backend profile URL validation enforces HTTPS by default; plain HTTP requires explicit loopback dev opt-in |
| PKCE / device flow abuse | S256 only, random high-entropy verifier, server-enforced `slow_down` interval respected, atomic `ClientMetadata` sent at start (never client-controlled `auth_method`) |
| Terminal escape injection | `sanitize_terminal_text` strips control characters and ANSI escape sequences before rendering untrusted backend strings |
| Unsafe retries on mutations | Automatic retry applies only to idempotent `GET`/`HEAD` requests respecting `Retry-After` and bounded exponential backoff |
| MCP prompt/tool misuse | Local stdio only, explicit tool allowlist, read-only mode, bounded concurrency and per-call timeout, no generic shell execution tool, secret-free MCP config generation |
| Supply-chain & privacy | Minimal permissive crates, `unsafe_code = "forbid"`, clippy `-D warnings`, `cargo audit`, SHA-pinned GitHub Actions, `secrets-check.sh`, `gitleaks` |

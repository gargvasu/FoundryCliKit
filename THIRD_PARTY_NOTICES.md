# Third-Party Notices

FoundryCliKit is source-available under the PolyForm Noncommercial License 1.0.0.
All external crates remain under their respective upstream licenses (MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, MPL-2.0, or Unicode-3.0). No GPL/AGPL/SSPL dependencies are permitted.

Key direct dependencies include:
- `clap` / `clap_complete` (MIT OR Apache-2.0) — typed CLI parsing and shell completion generation
- `serde` / `serde_json` / `toml` (MIT OR Apache-2.0) — serialization and configuration
- `tokio` (MIT) — async runtime (optional, used by HTTP client and MCP server)
- `reqwest` (MIT OR Apache-2.0) — HTTPS client with `rustls` TLS
- `zeroize` (Apache-2.0 OR MIT) — memory zeroization for secret values
- `sha2` / `base64` / `getrandom` / `url` / `uuid` (MIT OR Apache-2.0) — PKCE S256, URL validation, random installation IDs
- `directories` (MIT OR Apache-2.0) — platform-appropriate config/data paths
- `unicode-width` (MIT OR Apache-2.0) — Unicode-aware terminal column widths
- `qrcode` (MIT OR Apache-2.0) — terminal QR code rendering for headless device auth
- `tracing` / `tracing-subscriber` (MIT) — structured stderr diagnostics
- `wiremock` (MIT OR Apache-2.0, dev-only) — isolated HTTP transport tests

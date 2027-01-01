# ADR 0002 — Credential Storage & No Silent Plaintext Fallback

- **Status:** Accepted
- **Date:** 2027-01-01

## Decision

1. Isolate credentials by `(app_slug, origin, profile)`.
2. Prefer native OS keychain (`macOS security` keychain helper; platform-specific dispatch).
3. Support explicit `EnvProvider`, `MountedFileProvider`, and `HeadlessFileProvider` (`0600` atomic write) for SSH/Pi/automation.
4. Never silently fall back from a failing OS keychain to a plaintext file.
5. Document explicitly that `0600` file permissions are access control, not encryption at rest.

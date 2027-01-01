//! Persistent random installation identity and FoundryKit M11-compatible `ClientMetadata`.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Untrusted descriptive client classification (never used as an authorization factor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientType {
    InteractiveCli,
    Automation,
    LocalMcp,
    NativeIos,
    NativeMacos,
    WebPwa,
    Other,
}

/// Optional descriptive metadata sent during PKCE or device authorization.
/// Never contains hardware serials, MAC addresses, hostnames, or usernames.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientMetadata {
    pub installation_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub installation_nickname: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_nickname: Option<String>,
    pub client_app: String,
    pub client_version: String,
    pub framework_version: String,
    pub platform: String,
    pub arch: String,
    pub client_type: ClientType,
}

impl ClientMetadata {
    /// Builds sanitized metadata using the current OS/arch and a persistent random installation ID.
    #[must_use]
    pub fn new(
        installation_id: impl Into<String>,
        client_app: impl Into<String>,
        client_version: impl Into<String>,
        client_type: ClientType,
    ) -> Self {
        Self {
            installation_id: installation_id.into(),
            installation_nickname: None,
            credential_nickname: None,
            client_app: client_app.into(),
            client_version: client_version.into(),
            framework_version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            client_type,
        }
    }

    #[must_use]
    pub fn with_installation_nickname(mut self, nickname: impl Into<String>) -> Self {
        self.installation_nickname = sanitize_opt(&nickname.into(), 80);
        self
    }

    #[must_use]
    pub fn with_credential_nickname(mut self, nickname: impl Into<String>) -> Self {
        self.credential_nickname = sanitize_opt(&nickname.into(), 80);
        self
    }
}

/// Generates a new random v4 UUID installation identifier (no hardware fingerprinting).
#[must_use]
pub fn generate_installation_id() -> String {
    format!("inst_{}", Uuid::new_v4().simple())
}

/// Strips ANSI escape sequences and control characters from untrusted text.
#[must_use]
pub fn sanitize_terminal_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // Skip CSI sequence ESC [ ... final byte (0x40..=0x7E)
            if chars.peek() == Some(&'[') {
                let _ = chars.next();
                for next in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_control() && c != '\n' && c != '\t' {
            continue;
        }
        out.push(c);
    }
    out
}

fn sanitize_opt(raw: &str, max_len: usize) -> Option<String> {
    let clean: String = sanitize_terminal_text(raw)
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max_len)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

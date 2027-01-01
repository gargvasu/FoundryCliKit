//! Zeroized secret types and pluggable cross-platform credential providers.
//!
//! Credentials are isolated by `(app_slug, origin, profile)`. Native OS keychain is preferred;
//! headless file storage requires explicit opt-in and documents that `0600` filesystem permissions
//! are access control, not encryption at rest.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;

use foundry_cli_core::CliError;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Zeroized-on-drop secret string that never prints its contents in `Debug` or `Display`.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretString(String);

impl SecretString {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Isolation key binding a credential to a specific app, backend origin, and profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialKey {
    pub app_slug: String,
    pub origin: String,
    pub profile: String,
}

impl CredentialKey {
    #[must_use]
    pub fn new(
        app_slug: impl Into<String>,
        origin: impl Into<String>,
        profile: impl Into<String>,
    ) -> Self {
        Self {
            app_slug: app_slug.into(),
            origin: origin.into().trim_end_matches('/').to_owned(),
            profile: profile.into(),
        }
    }

    #[must_use]
    pub fn account_id(&self) -> String {
        format!("{}|{}", self.profile, self.origin)
    }

    #[must_use]
    pub fn service_name(&self) -> String {
        format!("foundryclikit:{}", self.app_slug)
    }
}

/// Stored credential bundle (token redacted in `Debug`).
#[derive(Clone, Serialize, Deserialize)]
pub struct StoredCredential {
    pub key: CredentialKey,
    pub cli_id: String,
    #[serde(with = "secret_serde")]
    pub token: SecretString,
    pub scopes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_nickname: Option<String>,
}

impl fmt::Debug for StoredCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredCredential")
            .field("key", &self.key)
            .field("cli_id", &self.cli_id)
            .field("token", &"[REDACTED]")
            .field("scopes", &self.scopes)
            .field("credential_nickname", &self.credential_nickname)
            .finish()
    }
}

mod secret_serde {
    use super::SecretString;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(val: &SecretString, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(val.expose())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<SecretString, D::Error> {
        let raw = String::deserialize(d)?;
        Ok(SecretString::new(raw))
    }
}

/// Explicit provider contract (zero silent fallback to plaintext files).
pub trait SecretProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn available(&self) -> bool;
    /// Loads a stored credential for `key`.
    ///
    /// # Errors
    /// Returns [`CliError::Auth`] or [`CliError::Io`].
    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError>;
    /// Persists a stored credential atomically for `key`.
    ///
    /// # Errors
    /// Returns [`CliError::Auth`] or [`CliError::Io`].
    fn save(&self, cred: &StoredCredential) -> Result<(), CliError>;
    /// Deletes a stored credential (idempotent).
    ///
    /// # Errors
    /// Returns [`CliError::Io`] on filesystem failure.
    fn delete(&self, key: &CredentialKey) -> Result<(), CliError>;
}

/// Read-only environment variable token provider for CI/automation.
#[derive(Debug, Clone)]
pub struct EnvProvider {
    pub var_name: String,
}

impl SecretProvider for EnvProvider {
    fn name(&self) -> &'static str {
        "env"
    }

    fn available(&self) -> bool {
        std::env::var(&self.var_name)
            .ok()
            .is_some_and(|v| !v.trim().is_empty())
    }

    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        let Ok(val) = std::env::var(&self.var_name) else {
            return Ok(None);
        };
        let trimmed = val.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        Ok(Some(StoredCredential {
            key: key.clone(),
            cli_id: "env".to_owned(),
            token: SecretString::new(trimmed.to_owned()),
            scopes: Vec::new(),
            credential_nickname: Some(format!("env:{}", self.var_name)),
        }))
    }

    fn save(&self, _cred: &StoredCredential) -> Result<(), CliError> {
        Err(CliError::Config(
            "env provider is read-only; set the environment variable directly".to_owned(),
        ))
    }

    fn delete(&self, _key: &CredentialKey) -> Result<(), CliError> {
        Ok(())
    }
}

/// Read-only mounted secret-file provider (e.g., Docker `/run/secrets/...`).
#[derive(Debug, Clone)]
pub struct MountedFileProvider {
    pub path: PathBuf,
}

impl SecretProvider for MountedFileProvider {
    fn name(&self) -> &'static str {
        "mounted_file"
    }

    fn available(&self) -> bool {
        self.path.is_file()
    }

    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&self.path)?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        Ok(Some(StoredCredential {
            key: key.clone(),
            cli_id: "mounted_file".to_owned(),
            token: SecretString::new(trimmed.to_owned()),
            scopes: Vec::new(),
            credential_nickname: Some("mounted-secret".to_owned()),
        }))
    }

    fn save(&self, _cred: &StoredCredential) -> Result<(), CliError> {
        Err(CliError::Config(
            "mounted_file provider is read-only".to_owned(),
        ))
    }

    fn delete(&self, _key: &CredentialKey) -> Result<(), CliError> {
        Ok(())
    }
}

/// Explicit opt-in headless credential file provider (`0600` on Unix, atomic temp+rename).
///
/// NOTE: Restrictive filesystem permissions (`0600`) are access control, NOT encryption at rest.
#[derive(Debug, Clone)]
pub struct HeadlessFileProvider {
    pub path: PathBuf,
}

impl SecretProvider for HeadlessFileProvider {
    fn name(&self) -> &'static str {
        "headless_file"
    }

    fn available(&self) -> bool {
        true
    }

    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&self.path)?;
        let cred: StoredCredential = serde_json::from_str(&raw)
            .map_err(|_| CliError::Auth("corrupt credential file".into()))?;
        Ok((cred.key == *key).then_some(cred))
    }

    fn save(&self, cred: &StoredCredential) -> Result<(), CliError> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let body =
            serde_json::to_vec(cred).map_err(|_| CliError::Auth("serialize credential".into()))?;
        let tmp = self.path.with_extension("tmp");
        let mut f = fs::File::create(&tmp)?;
        f.write_all(&body)?;
        f.sync_all()?;
        drop(f);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            drop(fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)));
        }
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<(), CliError> {
        if let Some(existing) = self.load(key)?
            && existing.key == *key
            && self.path.exists()
        {
            fs::remove_file(&self.path)?;
        }
        Ok(())
    }
}

/// Native OS keychain provider (macOS `security` CLI keychain; returns explicit error elsewhere
/// so callers never silently fall back to plaintext files).
#[derive(Debug, Default, Clone)]
pub struct OsKeychainProvider;

impl SecretProvider for OsKeychainProvider {
    fn name(&self) -> &'static str {
        if cfg!(target_os = "macos") {
            "macos_keychain"
        } else if cfg!(target_os = "windows") {
            "windows_credential_manager"
        } else {
            "linux_secret_service"
        }
    }

    fn available(&self) -> bool {
        cfg!(target_os = "macos")
    }

    #[cfg(target_os = "macos")]
    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        let out = Command::new("security")
            .args([
                "find-generic-password",
                "-s",
                &key.service_name(),
                "-a",
                &key.account_id(),
                "-w",
            ])
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8(out.stdout)
            .map_err(|_| CliError::Auth("invalid UTF-8 in keychain item".into()))?;
        let cred: StoredCredential = serde_json::from_str(raw.trim())
            .map_err(|_| CliError::Auth("corrupt keychain credential".into()))?;
        Ok((cred.key == *key).then_some(cred))
    }

    #[cfg(not(target_os = "macos"))]
    fn load(&self, _key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        Err(CliError::Config(
            "native OS keychain backend is not compiled for this platform; select an explicit provider (headless_file, env, or mounted_file)".to_owned(),
        ))
    }

    #[cfg(target_os = "macos")]
    fn save(&self, cred: &StoredCredential) -> Result<(), CliError> {
        let json = serde_json::to_string(cred)
            .map_err(|_| CliError::Auth("serialize credential".into()))?;
        let status = Command::new("security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                &cred.key.service_name(),
                "-a",
                &cred.key.account_id(),
                "-w",
                &json,
            ])
            .status()?;
        if !status.success() {
            return Err(CliError::Auth(
                "failed to save credential in macOS Keychain (no silent plaintext fallback)".into(),
            ));
        }
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn save(&self, _cred: &StoredCredential) -> Result<(), CliError> {
        Err(CliError::Config(
            "native OS keychain backend is not compiled for this platform; select an explicit provider (headless_file, env, or mounted_file)".to_owned(),
        ))
    }

    #[cfg(target_os = "macos")]
    fn delete(&self, key: &CredentialKey) -> Result<(), CliError> {
        drop(
            Command::new("security")
                .args([
                    "delete-generic-password",
                    "-s",
                    &key.service_name(),
                    "-a",
                    &key.account_id(),
                ])
                .output(),
        );
        Ok(())
    }

    #[cfg(not(target_os = "macos"))]
    fn delete(&self, _key: &CredentialKey) -> Result<(), CliError> {
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_redacts_in_debug_and_display() {
        let s = SecretString::new("fc_super_secret");
        assert_eq!(format!("{s}"), "[REDACTED]");
        assert_eq!(format!("{s:?}"), "SecretString([REDACTED])");
        assert_eq!(s.expose(), "fc_super_secret");
    }

    #[test]
    fn headless_file_provider_isolates_by_origin_and_profile() {
        let dir = std::env::temp_dir().join(format!("fck-sec-{}", std::process::id()));
        let path = dir.join("cred.json");
        let p = HeadlessFileProvider { path };
        let k1 = CredentialKey::new("demo", "https://a.example", "home");
        let k2 = CredentialKey::new("demo", "https://b.example", "home");
        let cred = StoredCredential {
            key: k1.clone(),
            cli_id: "cli_1".into(),
            token: SecretString::new("tok_1"),
            scopes: vec!["tasks:read".into()],
            credential_nickname: Some("Mac".into()),
        };
        assert!(!format!("{cred:?}").contains("tok_1"));
        p.save(&cred).unwrap();
        assert!(p.load(&k1).unwrap().is_some());
        assert!(p.load(&k2).unwrap().is_none());
        p.delete(&k1).unwrap();
        assert!(p.load(&k1).unwrap().is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}

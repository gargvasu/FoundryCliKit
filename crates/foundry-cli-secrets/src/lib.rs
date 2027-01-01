//! Zeroized secret types and pluggable cross-platform credential providers.
//!
//! Credentials are isolated by `(app_slug, origin, profile)`. Native OS credential storage
//! (`keyring`: macOS Keychain, Windows Credential Manager, Linux Secret Service / KWallet via
//! `org.freedesktop.secrets`) is preferred when the `native-keychain` feature is enabled.
//! Headless file storage requires explicit opt-in and documents that `0600` filesystem
//! permissions are access control, not encryption at rest.

use std::fmt;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use foundry_cli_core::CliError;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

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

/// Non-sensitive diagnostic summary for a credential provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDiagnostic {
    pub name: String,
    pub available: bool,
    pub encrypted_at_rest: bool,
    pub note: String,
}

/// Explicit provider contract (zero silent fallback to plaintext files).
pub trait SecretProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn available(&self) -> bool;
    /// Loads a stored credential for `key`.
    ///
    /// # Errors
    /// Returns [`CliError::Auth`], [`CliError::Config`], or [`CliError::Io`].
    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError>;
    /// Persists a stored credential atomically for `key`.
    ///
    /// # Errors
    /// Returns [`CliError::Auth`], [`CliError::Config`], or [`CliError::Io`].
    fn save(&self, cred: &StoredCredential) -> Result<(), CliError>;
    /// Deletes a stored credential (idempotent).
    ///
    /// # Errors
    /// Returns [`CliError::Io`] or [`CliError::Auth`] on failure.
    fn delete(&self, key: &CredentialKey) -> Result<(), CliError>;
}

/// Returns non-sensitive provider availability diagnostics (never reads secret values).
#[must_use]
pub fn provider_diagnostics() -> Vec<ProviderDiagnostic> {
    let os = OsKeychainProvider;
    vec![
        ProviderDiagnostic {
            name: os.name().to_owned(),
            available: os.available(),
            encrypted_at_rest: true,
            note: if os.available() {
                "native OS credential store compiled in".to_owned()
            } else {
                "native-keychain feature disabled; use explicit headless_file, env, or mounted_file"
                    .to_owned()
            },
        },
        ProviderDiagnostic {
            name: "headless_file".to_owned(),
            available: true,
            encrypted_at_rest: false,
            note:
                "explicit opt-in only; 0600 permissions are access control, not encryption at rest"
                    .to_owned(),
        },
        ProviderDiagnostic {
            name: "env".to_owned(),
            available: true,
            encrypted_at_rest: false,
            note: "read-only environment variable provider for automation/CI".to_owned(),
        },
        ProviderDiagnostic {
            name: "mounted_file".to_owned(),
            available: true,
            encrypted_at_rest: false,
            note: "read-only mounted secret file provider (e.g., container secret mounts)"
                .to_owned(),
        },
    ]
}

fn reject_symlink(path: &Path) -> Result<(), CliError> {
    if let Ok(meta) = fs::symlink_metadata(path)
        && meta.file_type().is_symlink()
    {
        return Err(CliError::Config(format!(
            "refusing symlink credential path: {}",
            path.display()
        )));
    }
    Ok(())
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

/// Explicit opt-in headless credential file provider (`0600` on Unix, symlink-safe,
/// atomic unique temp+rename with cleanup on error).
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
        reject_symlink(&self.path)?;
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&self.path)?;
        let cred: StoredCredential = serde_json::from_str(&raw)
            .map_err(|_| CliError::Auth("corrupt credential file".into()))?;
        Ok((cred.key == *key).then_some(cred))
    }

    fn save(&self, cred: &StoredCredential) -> Result<(), CliError> {
        reject_symlink(&self.path)?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let body =
            serde_json::to_vec(cred).map_err(|_| CliError::Auth("serialize credential".into()))?;
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp = self
            .path
            .with_extension(format!("tmp.{}.{seq}", std::process::id()));
        let write_res = (|| -> Result<(), CliError> {
            let mut f = fs::File::create(&tmp)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
            }
            f.write_all(&body)?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp, &self.path)?;
            Ok(())
        })();
        if write_res.is_err() {
            drop(fs::remove_file(&tmp));
        }
        write_res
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

/// Cross-platform native OS credential provider backed by `keyring`
/// (macOS Keychain, Windows Credential Manager, Linux Secret Service / KWallet).
/// Fails explicitly rather than silently falling back to plaintext files.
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
        cfg!(all(
            feature = "native-keychain",
            any(target_os = "macos", target_os = "windows")
        )) || cfg!(target_os = "linux")
    }

    #[cfg(all(
        feature = "native-keychain",
        any(target_os = "macos", target_os = "windows")
    ))]
    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        let entry = keyring::Entry::new(&key.service_name(), &key.account_id())
            .map_err(|e| CliError::Auth(format!("keychain entry init failed: {e}")))?;
        match entry.get_password() {
            Ok(raw) => {
                let cred: StoredCredential = serde_json::from_str(&raw)
                    .map_err(|_| CliError::Auth("corrupt keychain credential".into()))?;
                Ok((cred.key == *key).then_some(cred))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CliError::Auth(format!(
                "keychain lookup failed (no silent plaintext fallback): {e}"
            ))),
        }
    }

    #[cfg(target_os = "linux")]
    fn load(&self, key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        let out = std::process::Command::new("secret-tool")
            .args([
                "lookup",
                "service",
                &key.service_name(),
                "account",
                &key.account_id(),
            ])
            .output()
            .map_err(|e| {
                CliError::Config(format!(
                    "Linux secret-tool unavailable ({e}); select an explicit provider (headless_file, env, or mounted_file)"
                ))
            })?;
        if !out.status.success() {
            return Ok(None);
        }
        let raw = String::from_utf8(out.stdout)
            .map_err(|_| CliError::Auth("invalid UTF-8 from secret-tool".into()))?;
        let cred: StoredCredential = serde_json::from_str(raw.trim())
            .map_err(|_| CliError::Auth("corrupt secret-tool credential".into()))?;
        Ok((cred.key == *key).then_some(cred))
    }

    #[cfg(not(any(
        all(
            feature = "native-keychain",
            any(target_os = "macos", target_os = "windows")
        ),
        target_os = "linux"
    )))]
    fn load(&self, _key: &CredentialKey) -> Result<Option<StoredCredential>, CliError> {
        Err(CliError::Config(
            "native-keychain feature is disabled; select an explicit provider (headless_file, env, or mounted_file)".to_owned(),
        ))
    }

    #[cfg(all(
        feature = "native-keychain",
        any(target_os = "macos", target_os = "windows")
    ))]
    fn save(&self, cred: &StoredCredential) -> Result<(), CliError> {
        let json = serde_json::to_string(cred)
            .map_err(|_| CliError::Auth("serialize credential".into()))?;
        let entry = keyring::Entry::new(&cred.key.service_name(), &cred.key.account_id())
            .map_err(|e| CliError::Auth(format!("keychain entry init failed: {e}")))?;
        entry.set_password(&json).map_err(|e| {
            CliError::Auth(format!(
                "failed to save credential in OS keychain (no silent plaintext fallback): {e}"
            ))
        })
    }

    #[cfg(target_os = "linux")]
    fn save(&self, cred: &StoredCredential) -> Result<(), CliError> {
        use std::process::{Command, Stdio};
        let json = serde_json::to_string(cred)
            .map_err(|_| CliError::Auth("serialize credential".into()))?;
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                &format!("{} ({})", cred.key.app_slug, cred.key.profile),
                "service",
                &cred.key.service_name(),
                "account",
                &cred.key.account_id(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                CliError::Config(format!(
                    "Linux secret-tool unavailable ({e}); select an explicit provider (headless_file, env, or mounted_file)"
                ))
            })?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(json.as_bytes())?;
        }
        let status = child.wait()?;
        if !status.success() {
            return Err(CliError::Auth(
                "failed to save credential via secret-tool (no silent plaintext fallback)".into(),
            ));
        }
        Ok(())
    }

    #[cfg(not(any(
        all(
            feature = "native-keychain",
            any(target_os = "macos", target_os = "windows")
        ),
        target_os = "linux"
    )))]
    fn save(&self, _cred: &StoredCredential) -> Result<(), CliError> {
        Err(CliError::Config(
            "native-keychain feature is disabled; select an explicit provider (headless_file, env, or mounted_file)".to_owned(),
        ))
    }

    #[cfg(all(
        feature = "native-keychain",
        any(target_os = "macos", target_os = "windows")
    ))]
    fn delete(&self, key: &CredentialKey) -> Result<(), CliError> {
        let entry = keyring::Entry::new(&key.service_name(), &key.account_id())
            .map_err(|e| CliError::Auth(format!("keychain entry init failed: {e}")))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CliError::Auth(format!("keychain delete failed: {e}"))),
        }
    }

    #[cfg(target_os = "linux")]
    fn delete(&self, key: &CredentialKey) -> Result<(), CliError> {
        match std::process::Command::new("secret-tool")
            .args([
                "clear",
                "service",
                &key.service_name(),
                "account",
                &key.account_id(),
            ])
            .output()
        {
            Ok(_) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(CliError::Auth(format!("secret-tool delete failed: {e}"))),
        }
    }

    #[cfg(not(any(
        all(
            feature = "native-keychain",
            any(target_os = "macos", target_os = "windows")
        ),
        target_os = "linux"
    )))]
    fn delete(&self, _key: &CredentialKey) -> Result<(), CliError> {
        Ok(())
    }
}

/// Replaces a stored credential safely without losing an existing working credential:
/// 1. Runs `verify_new` against the newly issued credential before touching storage.
/// 2. Persists the new credential via `provider.save`.
/// 3. If persistence fails, invokes `cleanup_new` (e.g., best-effort remote revocation) and
///    returns the storage error while leaving any existing credential intact.
///
/// # Errors
/// Returns [`CliError`] if verification or storage fails.
pub fn replace_credential_safely<V, C>(
    provider: &dyn SecretProvider,
    new_cred: &StoredCredential,
    verify_new: V,
    cleanup_new: C,
) -> Result<(), CliError>
where
    V: FnOnce(&StoredCredential) -> Result<(), CliError>,
    C: FnOnce(&StoredCredential),
{
    if let Err(err) = verify_new(new_cred) {
        cleanup_new(new_cred);
        return Err(err);
    }
    if let Err(err) = provider.save(new_cred) {
        cleanup_new(new_cred);
        return Err(err);
    }
    Ok(())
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
    fn headless_file_provider_isolates_and_sets_0600_and_rejects_symlinks() {
        let dir = std::env::temp_dir().join(format!("fck-sec-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cred.json");
        let p = HeadlessFileProvider { path: path.clone() };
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
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        assert!(p.load(&k1).unwrap().is_some());
        assert!(p.load(&k2).unwrap().is_none());

        #[cfg(unix)]
        {
            let link = dir.join("link.json");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            let lp = HeadlessFileProvider { path: link };
            assert!(lp.load(&k1).is_err());
            assert!(lp.save(&cred).is_err());
        }

        p.delete(&k1).unwrap();
        assert!(p.load(&k1).unwrap().is_none());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn env_and_mounted_providers_are_read_only() {
        let k = CredentialKey::new("demo", "https://a.example", "ci");
        let c = StoredCredential {
            key: k.clone(),
            cli_id: "cli_1".into(),
            token: SecretString::new("tok"),
            scopes: vec![],
            credential_nickname: None,
        };
        let env_p = EnvProvider {
            var_name: "FCK_NONEXISTENT_TEST_VAR".into(),
        };
        assert!(env_p.save(&c).is_err());

        let mnt_p = MountedFileProvider {
            path: PathBuf::from("/nonexistent-secret"),
        };
        assert!(mnt_p.save(&c).is_err());
        assert!(mnt_p.load(&k).unwrap().is_none());
    }

    #[test]
    fn diagnostics_report_encryption_honestly() {
        let diags = provider_diagnostics();
        let hf = diags.iter().find(|d| d.name == "headless_file").unwrap();
        assert!(!hf.encrypted_at_rest);
        assert!(diags.iter().any(|d| d.encrypted_at_rest));
    }

    #[test]
    fn replace_credential_safely_preserves_existing_on_failure() {
        let dir = std::env::temp_dir().join(format!("fck-rep-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        let p = HeadlessFileProvider {
            path: dir.join("cred.json"),
        };
        let key = CredentialKey::new("demo", "https://a.example", "home");
        let old = StoredCredential {
            key: key.clone(),
            cli_id: "old".into(),
            token: SecretString::new("tok_old"),
            scopes: vec!["tasks:read".into()],
            credential_nickname: None,
        };
        p.save(&old).unwrap();

        let bad_new = StoredCredential {
            key: key.clone(),
            cli_id: "new".into(),
            token: SecretString::new("tok_new"),
            scopes: vec!["tasks:read".into()],
            credential_nickname: None,
        };
        let mut cleaned = false;
        assert!(
            replace_credential_safely(
                &p,
                &bad_new,
                |_| Err(CliError::Auth("verify failed".into())),
                |_| cleaned = true,
            )
            .is_err()
        );
        assert!(cleaned);
        assert_eq!(p.load(&key).unwrap().unwrap().cli_id, "old");

        // Save error on read-only provider also triggers cleanup and never panics.
        let ro = EnvProvider {
            var_name: "FCK_NONEXISTENT_RO".into(),
        };
        let mut cleaned2 = false;
        assert!(replace_credential_safely(&ro, &bad_new, |_| Ok(()), |_| cleaned2 = true).is_err());
        assert!(cleaned2);

        std::fs::remove_dir_all(dir).ok();
    }
}

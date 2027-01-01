//! BYOB TOML configuration, named backend profiles, HTTPS-by-default URL validation,
//! and atomic `0600` persistence (no secrets ever stored here).

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::error::CliError;
use crate::metadata::generate_installation_id;

static CFG_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub const CONFIG_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_COMPAT_TTL_SECS: u64 = 3600;

/// Single named backend connection profile (contains zero secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileConfig {
    pub url: String,
    #[serde(default)]
    pub allow_insecure_loopback: bool,
    #[serde(default = "default_compat_ttl")]
    pub compatibility_ttl_secs: u64,
    #[serde(default)]
    pub credential_provider: Option<String>,
    #[serde(default)]
    pub nickname: Option<String>,
    #[serde(default)]
    pub privacy_mode: crate::host_meta::PrivacyMode,
}

const fn default_compat_ttl() -> u64 {
    DEFAULT_COMPAT_TTL_SECS
}

/// Top-level per-application TOML configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppConfig {
    pub schema_version: u32,
    pub installation_id: String,
    #[serde(default)]
    pub installation_nickname: Option<String>,
    #[serde(default)]
    pub active_profile: Option<String>,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CONFIG_SCHEMA_VERSION,
            installation_id: generate_installation_id(),
            installation_nickname: None,
            active_profile: None,
            profiles: BTreeMap::new(),
        }
    }
}

/// Resolves the platform-appropriate configuration file path for `app_slug`.
#[must_use]
pub fn default_config_path(app_slug: &str) -> PathBuf {
    ProjectDirs::from("in", "gargvasu", app_slug).map_or_else(
        || PathBuf::from(format!(".{app_slug}/config.toml")),
        |d| d.config_dir().join("config.toml"),
    )
}

/// Validates and normalizes a backend origin URL.
/// Enforces HTTPS by default; plain HTTP is allowed only when `allow_insecure_loopback` is true
/// and host is `localhost`, `127.0.0.1`, or `::1`.
///
/// # Errors
/// Returns [`CliError::Config`] on invalid URL, embedded credentials, fragment, or insecure scheme.
pub fn validate_backend_url(raw: &str, allow_insecure_loopback: bool) -> Result<String, CliError> {
    let parsed =
        Url::parse(raw.trim()).map_err(|e| CliError::Config(format!("invalid URL: {e}")))?;
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CliError::Config(
            "backend URL must not contain embedded credentials".to_owned(),
        ));
    }
    if parsed.fragment().is_some() {
        return Err(CliError::Config(
            "backend URL must not contain a fragment".to_owned(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| CliError::Config("backend URL missing host".to_owned()))?;
    let is_loopback = matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]");
    match parsed.scheme() {
        "https" => {}
        "http" if allow_insecure_loopback && is_loopback => {}
        "http" => {
            return Err(CliError::Config(
                "backend URL must use https:// (plain http:// is allowed only for loopback dev with allow_insecure_loopback = true)".to_owned(),
            ));
        }
        other => {
            return Err(CliError::Config(format!(
                "unsupported backend URL scheme: {other}"
            )));
        }
    }
    Ok(parsed.as_str().trim_end_matches('/').to_owned())
}

impl AppConfig {
    /// Loads configuration from `path`, returning a fresh default if the file does not exist.
    /// Refuses symlinks for safety.
    ///
    /// # Errors
    /// Returns [`CliError::Config`] on parse error, symlink, or unsupported future schema version.
    pub fn load(path: &Path) -> Result<Self, CliError> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err(CliError::Config(format!(
                "refusing symlink config path: {}",
                path.display()
            )));
        }
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path)?;
        let cfg: Self =
            toml::from_str(&raw).map_err(|e| CliError::Config(format!("invalid TOML: {e}")))?;
        if cfg.schema_version == 0 || cfg.schema_version > CONFIG_SCHEMA_VERSION {
            return Err(CliError::Config(format!(
                "unsupported config schema_version {} (max {CONFIG_SCHEMA_VERSION})",
                cfg.schema_version
            )));
        }
        Ok(cfg)
    }

    /// Saves configuration atomically via unique temp file + rename with `0600` mode on Unix.
    /// Refuses symlinks and cleans up the temp file on error.
    ///
    /// # Errors
    /// Returns [`CliError::Config`] or [`CliError::Io`].
    pub fn save(&self, path: &Path) -> Result<(), CliError> {
        if let Ok(meta) = fs::symlink_metadata(path)
            && meta.file_type().is_symlink()
        {
            return Err(CliError::Config(format!(
                "refusing symlink config path: {}",
                path.display()
            )));
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let body = toml::to_string_pretty(self)
            .map_err(|e| CliError::Config(format!("serialize TOML: {e}")))?;
        let seq = CFG_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let tmp_path = path.with_extension(format!("toml.tmp.{}.{seq}", std::process::id()));
        let write_res = (|| -> Result<(), CliError> {
            let mut f = fs::File::create(&tmp_path)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
            }
            f.write_all(body.as_bytes())?;
            f.sync_all()?;
            drop(f);
            fs::rename(&tmp_path, path)?;
            Ok(())
        })();
        if write_res.is_err() {
            drop(fs::remove_file(&tmp_path));
        }
        write_res
    }

    /// Returns a TOML snapshot suitable for inspection (no secrets exist in `AppConfig`).
    ///
    /// # Errors
    /// Returns [`CliError::Config`] on serialization failure.
    pub fn redacted_toml(&self) -> Result<String, CliError> {
        toml::to_string_pretty(self).map_err(|e| CliError::Config(format!("serialize TOML: {e}")))
    }

    /// Validates all configured profiles and active profile pointer.
    ///
    /// # Errors
    /// Returns [`CliError::Config`] on invalid URL or dangling active profile.
    pub fn validate(&self) -> Result<(), CliError> {
        if self.installation_id.trim().is_empty() {
            return Err(CliError::Config("installation_id must not be empty".into()));
        }
        for (name, p) in &self.profiles {
            if name.trim().is_empty() {
                return Err(CliError::Config("profile name must not be empty".into()));
            }
            validate_backend_url(&p.url, p.allow_insecure_loopback)?;
        }
        if let Some(active) = &self.active_profile
            && !self.profiles.contains_key(active)
        {
            return Err(CliError::Config(format!(
                "active_profile '{active}' does not exist"
            )));
        }
        Ok(())
    }

    /// Adds or replaces a named profile (normalizing and validating its URL).
    ///
    /// # Errors
    /// Returns [`CliError::Config`] on invalid name or URL.
    pub fn add_profile(
        &mut self,
        name: &str,
        url: &str,
        allow_insecure_loopback: bool,
    ) -> Result<(), CliError> {
        let key = name.trim();
        if key.is_empty()
            || !key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(CliError::Config(
                "profile name must be non-empty alphanumeric, '-', or '_'".into(),
            ));
        }
        let normalized = validate_backend_url(url, allow_insecure_loopback)?;
        self.profiles.insert(
            key.to_owned(),
            ProfileConfig {
                url: normalized,
                allow_insecure_loopback,
                compatibility_ttl_secs: DEFAULT_COMPAT_TTL_SECS,
                credential_provider: None,
                nickname: None,
                privacy_mode: crate::host_meta::PrivacyMode::Standard,
            },
        );
        if self.active_profile.is_none() {
            self.active_profile = Some(key.to_owned());
        }
        Ok(())
    }

    /// Sets the active profile.
    ///
    /// # Errors
    /// Returns [`CliError::NotFound`] if the profile does not exist.
    pub fn use_profile(&mut self, name: &str) -> Result<(), CliError> {
        if !self.profiles.contains_key(name) {
            return Err(CliError::NotFound(format!("profile '{name}' not found")));
        }
        self.active_profile = Some(name.to_owned());
        Ok(())
    }

    /// Renames a profile, updating `active_profile` if needed.
    ///
    /// # Errors
    /// Returns [`CliError::NotFound`] or [`CliError::Conflict`].
    pub fn rename_profile(&mut self, from: &str, to: &str) -> Result<(), CliError> {
        if self.profiles.contains_key(to) {
            return Err(CliError::Conflict(format!("profile '{to}' already exists")));
        }
        let Some(p) = self.profiles.remove(from) else {
            return Err(CliError::NotFound(format!("profile '{from}' not found")));
        };
        self.profiles.insert(to.to_owned(), p);
        if self.active_profile.as_deref() == Some(from) {
            self.active_profile = Some(to.to_owned());
        }
        Ok(())
    }

    /// Removes a profile, clearing `active_profile` if it pointed to it.
    ///
    /// # Errors
    /// Returns [`CliError::NotFound`] if the profile does not exist.
    pub fn remove_profile(&mut self, name: &str) -> Result<(), CliError> {
        if self.profiles.remove(name).is_none() {
            return Err(CliError::NotFound(format!("profile '{name}' not found")));
        }
        if self.active_profile.as_deref() == Some(name) {
            self.active_profile = None;
        }
        Ok(())
    }

    /// Resolves a profile by optional override, falling back to `active_profile`.
    #[must_use]
    pub fn resolve_profile(&self, override_name: Option<&str>) -> Option<(&str, &ProfileConfig)> {
        let name = override_name.or(self.active_profile.as_deref())?;
        self.profiles
            .get_key_value(name)
            .map(|(k, v)| (k.as_str(), v))
    }
}

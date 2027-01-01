//! Shell completion generation and safe, explicit, idempotent installation
//! (`bash`, `zsh`, `fish`, `powershell`). Never silently modifies PATH or startup files.

use std::fs;
use std::path::{Path, PathBuf};

use clap::{Command, ValueEnum};
use clap_complete::{Shell, generate};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShellKind {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

impl ShellKind {
    #[must_use]
    pub const fn to_clap_shell(self) -> Shell {
        match self {
            Self::Bash => Shell::Bash,
            Self::Zsh => Shell::Zsh,
            Self::Fish => Shell::Fish,
            Self::Powershell => Shell::PowerShell,
        }
    }

    /// Standard user-scoped completion destination relative to `home_dir`.
    #[must_use]
    pub fn default_target_path(self, home_dir: &Path, bin_name: &str) -> PathBuf {
        match self {
            Self::Bash => home_dir.join(format!(
                ".local/share/bash-completion/completions/{bin_name}"
            )),
            Self::Zsh => home_dir.join(format!(".zfunc/_{bin_name}")),
            Self::Fish => home_dir.join(format!(".config/fish/completions/{bin_name}.fish")),
            Self::Powershell => {
                home_dir.join(format!(".config/powershell/completions/{bin_name}.ps1"))
            }
        }
    }
}

/// Summary returned by completion install/status/uninstall operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellInstallPlan {
    pub shell: ShellKind,
    pub target_path: PathBuf,
    pub installed: bool,
    pub dry_run: bool,
    pub note: String,
}

/// Generates completion script text for `shell` (no filesystem writes or auth prompts).
#[must_use]
pub fn generate_completion(cmd: &mut Command, bin_name: &str, shell: ShellKind) -> String {
    let mut buf = Vec::new();
    generate(shell.to_clap_shell(), cmd, bin_name, &mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// Checks whether completions are installed at the standard user path.
#[must_use]
pub fn completion_status(home_dir: &Path, bin_name: &str, shell: ShellKind) -> ShellInstallPlan {
    let target = shell.default_target_path(home_dir, bin_name);
    let installed = target.is_file();
    ShellInstallPlan {
        shell,
        target_path: target,
        installed,
        dry_run: true,
        note: if installed {
            "completion file present".to_owned()
        } else {
            "not installed".to_owned()
        },
    }
}

/// Safely installs completions into the user directory (idempotent, atomic, supports `dry_run`).
/// Never modifies PATH or shell rc files automatically.
///
/// # Errors
/// Returns I/O error message if directory creation or atomic file write fails.
pub fn install_completion(
    cmd: &mut Command,
    home_dir: &Path,
    bin_name: &str,
    shell: ShellKind,
    dry_run: bool,
) -> Result<ShellInstallPlan, String> {
    let target = shell.default_target_path(home_dir, bin_name);
    if dry_run {
        return Ok(ShellInstallPlan {
            shell,
            target_path: target,
            installed: false,
            dry_run: true,
            note: "dry-run only; no files written".to_owned(),
        });
    }
    let content = generate_completion(cmd, bin_name, shell);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = target.with_extension("tmp");
    fs::write(&tmp, content.as_bytes()).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
    Ok(ShellInstallPlan {
        shell,
        target_path: target,
        installed: true,
        dry_run: false,
        note: "installed without modifying shell startup files or PATH".to_owned(),
    })
}

/// Removes an installed completion file (idempotent).
///
/// # Errors
/// Returns I/O error message if removal fails.
pub fn uninstall_completion(
    home_dir: &Path,
    bin_name: &str,
    shell: ShellKind,
) -> Result<bool, String> {
    let target = shell.default_target_path(home_dir, bin_name);
    if target.exists() {
        fs::remove_file(&target).map_err(|e| e.to_string())?;
        Ok(true)
    } else {
        Ok(false)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_safely_installs_and_uninstalls_completions_in_temp_home() {
        let mut cmd = Command::new("demo").subcommand(Command::new("status"));
        let zsh = generate_completion(&mut cmd, "demo", ShellKind::Zsh);
        assert!(zsh.contains("#compdef demo"));
        let bash = generate_completion(&mut cmd, "demo", ShellKind::Bash);
        assert!(bash.contains("complete "));

        let tmp = std::env::temp_dir().join(format!("fck-shell-{}", std::process::id()));
        fs::remove_dir_all(&tmp).ok();
        fs::create_dir_all(&tmp).unwrap();

        let dry = install_completion(&mut cmd, &tmp, "demo", ShellKind::Zsh, true).unwrap();
        assert!(!dry.target_path.exists());

        let inst = install_completion(&mut cmd, &tmp, "demo", ShellKind::Zsh, false).unwrap();
        assert!(inst.installed && inst.target_path.is_file());
        assert!(completion_status(&tmp, "demo", ShellKind::Zsh).installed);

        assert!(uninstall_completion(&tmp, "demo", ShellKind::Zsh).unwrap());
        assert!(!completion_status(&tmp, "demo", ShellKind::Zsh).installed);
        fs::remove_dir_all(&tmp).ok();
    }
}

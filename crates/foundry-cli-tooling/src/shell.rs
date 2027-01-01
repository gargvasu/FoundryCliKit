//! Shell completion generation (`bash`, `zsh`, `fish`, `powershell`).

use clap::{Command, ValueEnum};
use clap_complete::{Shell, generate};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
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
}

/// Generates completion script bytes for `shell` (no filesystem writes or auth prompts).
#[must_use]
pub fn generate_completion(cmd: &mut Command, bin_name: &str, shell: ShellKind) -> String {
    let mut buf = Vec::new();
    generate(shell.to_clap_shell(), cmd, bin_name, &mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_zsh_and_bash_completions() {
        let mut cmd = Command::new("demo").subcommand(Command::new("status"));
        let zsh = generate_completion(&mut cmd, "demo", ShellKind::Zsh);
        assert!(zsh.contains("#compdef demo"));
        let bash = generate_completion(&mut cmd, "demo", ShellKind::Bash);
        assert!(bash.contains("complete "));
    }
}

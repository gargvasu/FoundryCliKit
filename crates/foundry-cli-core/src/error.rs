//! Standardized CLI errors and stable process exit codes.

use std::process::ExitCode as ProcessExitCode;

use thiserror::Error;

/// Stable semantic exit codes shared across all FoundryCliKit applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExitCode {
    Success = 0,
    General = 1,
    Usage = 2,
    Config = 3,
    Auth = 4,
    Forbidden = 5,
    NotFound = 6,
    Conflict = 7,
    Network = 8,
    Incompatible = 9,
    Cancelled = 10,
    Io = 11,
}

impl ExitCode {
    #[must_use]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn into_process_code(self) -> ProcessExitCode {
        ProcessExitCode::from(self.as_u8())
    }
}

/// Top-level error type for CLI commands.
#[derive(Debug, Error)]
pub enum CliError {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("invalid usage: {0}")]
    Usage(String),
    #[error("authentication required or failed: {0}")]
    Auth(String),
    #[error("forbidden: {0}")]
    Forbidden(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("incompatible server or client: {0}")]
    Incompatible(String),
    #[error("cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

impl CliError {
    /// Maps an error to its stable [`ExitCode`].
    #[must_use]
    pub const fn exit_code(&self) -> ExitCode {
        match self {
            Self::Config(_) => ExitCode::Config,
            Self::Usage(_) => ExitCode::Usage,
            Self::Auth(_) => ExitCode::Auth,
            Self::Forbidden(_) => ExitCode::Forbidden,
            Self::NotFound(_) => ExitCode::NotFound,
            Self::Conflict(_) => ExitCode::Conflict,
            Self::Network(_) => ExitCode::Network,
            Self::Incompatible(_) => ExitCode::Incompatible,
            Self::Cancelled => ExitCode::Cancelled,
            Self::Io(_) => ExitCode::Io,
            Self::Other(_) => ExitCode::General,
        }
    }
}

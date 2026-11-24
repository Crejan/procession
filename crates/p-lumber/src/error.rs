//! What can stop a subcommand.

/// Why a subcommand did not produce a result.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A settings file is unreadable or invalid.
    #[error("config {path}: {detail}")]
    Config {
        /// The file.
        path: String,
        /// What is wrong.
        detail: String,
    },
    /// The arguments, the host or this build do not allow the subcommand.
    #[error("refused: {0}")]
    Refused(String),
    /// The subcommand ran and failed.
    #[error("failed: {0}")]
    Failed(String),
}

impl Error {
    /// The process exit code: 4 refused, 3 failed.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Refused(_) => 4,
            _ => 3,
        }
    }
}

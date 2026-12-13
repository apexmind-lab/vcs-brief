use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppError {
    /// Exit 1: runtime, environment, git, gh, API, or doctor failure.
    Runtime(String),
    /// Exit 2: invalid CLI arguments or unparseable PR ref/URL.
    Usage(String),
    /// Exit 3: target PR not found (missing PR number or current branch has no PR).
    NotFound(String),
}

impl AppError {
    pub fn exit_code(&self) -> i32 {
        match self {
            AppError::Runtime(_) => 1,
            AppError::Usage(_) => 2,
            AppError::NotFound(_) => 3,
        }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AppError::Runtime(msg) | AppError::Usage(msg) | AppError::NotFound(msg) => {
                f.write_str(msg)
            }
        }
    }
}

impl std::error::Error for AppError {}

// Worker error taxonomy. Display strings are part of the UI contract — the
// original prefixes are preserved verbatim (REVIEW.md §2.7).

use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq)]
pub enum WorkerError {
    #[error("Sign-in required — {0}")]
    Unauthenticated(String),
    #[error("Invalid API key — {0}")]
    InvalidKey(String),
    #[error("Unreachable — {0}")]
    Unreachable(String),
    #[error("Provider error — {0}")]
    Provider(String),
    #[error("Cancelled")]
    Cancelled,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Golden: exact display strings from the original workers/mod.rs.
    #[test]
    fn display_strings_match_original() {
        assert_eq!(
            WorkerError::Unauthenticated("x".into()).to_string(),
            "Sign-in required — x"
        );
        assert_eq!(
            WorkerError::InvalidKey("x".into()).to_string(),
            "Invalid API key — x"
        );
        assert_eq!(
            WorkerError::Unreachable("x".into()).to_string(),
            "Unreachable — x"
        );
        assert_eq!(
            WorkerError::Provider("x".into()).to_string(),
            "Provider error — x"
        );
        assert_eq!(WorkerError::Cancelled.to_string(), "Cancelled");
    }
}

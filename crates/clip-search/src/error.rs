//! Cancellation is a control outcome. Messages from third-party decoders,
//! scripts and databases are always failures, regardless of their wording.
use little_clip_core::CommandError;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SearchError {
    #[error("Search cancelled")]
    Cancelled,
    #[error("command cancelled")]
    ReaderCancelled,
    #[error("Model loading cancelled")]
    LoadingCancelled,
    #[error("Search model request cancelled")]
    InferenceCancelled,
    #[error("{0}")]
    Failed(String),
}

impl From<CommandError> for SearchError {
    fn from(error: CommandError) -> Self {
        match error {
            CommandError::Cancelled => Self::ReaderCancelled,
            error => Self::Failed(error.to_string()),
        }
    }
}

impl From<String> for SearchError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl From<&str> for SearchError {
    fn from(message: &str) -> Self {
        Self::Failed(message.to_owned())
    }
}

impl From<SearchError> for String {
    fn from(error: SearchError) -> Self {
        error.to_string()
    }
}

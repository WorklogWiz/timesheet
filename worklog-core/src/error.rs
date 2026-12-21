//! Error types for worklog domain

use thiserror::Error;

/// Result type for worklog operations
pub type WorklogResult<T> = Result<T, WorklogError>;

/// Domain errors for worklog operations
#[derive(Error, Debug)]
pub enum WorklogError {
    /// An active worklog entry (timer) already exists
    #[error("An active worklog entry already exists. Stop it before starting a new one.")]
    ActiveEntryExists,

    /// No active worklog entry (timer) found
    #[error("No active worklog entry found")]
    NoActiveEntry,

    /// Worklog entry not found
    #[error("Worklog entry not found: {0}")]
    EntryNotFound(String),

    /// Issue not found
    #[error("Issue not found: {0}")]
    IssueNotFound(String),

    /// User not found
    #[error("User not found")]
    UserNotFound,

    /// Invalid issue key format
    #[error("Invalid issue key format: {0}")]
    InvalidIssueKey(String),

    /// Validation error
    #[error("Validation error: {0}")]
    ValidationError(String),

    /// Cannot sync entry (missing required fields)
    #[error("Cannot sync worklog entry: {0}")]
    CannotSync(String),

    /// Storage/persistence error
    #[error("Storage error: {0}")]
    StorageError(String),

    /// Issue tracker communication error
    #[error("Issue tracker error: {0}")]
    IssueTrackerError(String),

    /// Remote worklog not found on the issue tracker
    #[error("Remote worklog {worklog_id} not found on issue {issue_key}")]
    RemoteNotFound {
        issue_key: String,
        worklog_id: String,
    },

    /// Authentication error
    #[error("Authentication error: {0}")]
    AuthenticationError(String),

    /// Configuration error
    #[error("Configuration error: {0}")]
    ConfigError(String),

    /// Generic error
    #[error("Error: {0}")]
    Other(String),
}

impl WorklogError {
    /// Check if this is a storage-related error
    #[must_use]
    pub fn is_storage_error(&self) -> bool {
        matches!(self, WorklogError::StorageError(_))
    }

    /// Check if this is an issue tracker-related error
    #[must_use]
    pub fn is_tracker_error(&self) -> bool {
        matches!(self, WorklogError::IssueTrackerError(_))
    }

    /// Check if this is a validation error
    #[must_use]
    pub fn is_validation_error(&self) -> bool {
        matches!(
            self,
            WorklogError::ValidationError(_) | WorklogError::InvalidIssueKey(_)
        )
    }

    /// Check if this is a typed remote worklog not-found error
    #[must_use]
    pub fn is_remote_not_found(&self) -> bool {
        matches!(self, WorklogError::RemoteNotFound { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_not_found_display_and_classification() {
        let err = WorklogError::RemoteNotFound {
            issue_key: "PROJ-404".to_string(),
            worklog_id: "wl-1".to_string(),
        };

        let message = err.to_string();
        assert!(message.contains("wl-1"));
        assert!(message.contains("PROJ-404"));
        assert_eq!(message, "Remote worklog wl-1 not found on issue PROJ-404");
        assert!(err.is_remote_not_found());
        assert!(!err.is_tracker_error());
    }

    #[test]
    fn other_errors_are_not_remote_not_found() {
        let err = WorklogError::IssueTrackerError("404 Not found".to_string());
        assert!(!err.is_remote_not_found());
    }
}

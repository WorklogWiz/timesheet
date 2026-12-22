//! Repository trait definitions for persistence

use crate::domain::{Issue, User, WorklogEntry};
use crate::error::WorklogResult;
use async_trait::async_trait;
use chrono::{DateTime, Local};

#[cfg(test)]
use mockall::automock;

/// Repository for worklog entry operations
///
/// This is a unified repository that handles both active timers and
/// completed worklogs (they're the same type, just different state), and both
/// local drafts and mirrors of remote worklogs.
#[cfg_attr(test, automock)]
#[async_trait]
pub trait WorklogRepository: Send + Sync {
    /// Add a new worklog entry
    ///
    /// Returns the ID of the created entry.
    async fn add(&self, entry: &WorklogEntry) -> WorklogResult<String>;

    /// Update an existing worklog entry
    async fn update(&self, entry: &WorklogEntry) -> WorklogResult<()>;

    /// Find a visible (not hidden) worklog entry by ID
    async fn find_by_id(&self, id: &str) -> WorklogResult<Option<WorklogEntry>>;

    /// Find a worklog entry by ID, including locally hidden entries
    async fn find_by_id_including_hidden(&self, id: &str) -> WorklogResult<Option<WorklogEntry>>;

    /// Find the currently active worklog entry (timer)
    ///
    /// Returns the visible entry where `stopped_at IS NULL`.
    /// There should only be one active entry at a time.
    async fn find_active(&self) -> WorklogResult<Option<WorklogEntry>>;

    /// Find all visible worklog entries
    async fn find_all(&self) -> WorklogResult<Vec<WorklogEntry>>;

    /// Find all worklog entries including locally hidden ones
    async fn find_all_including_hidden(&self) -> WorklogResult<Vec<WorklogEntry>>;

    /// Find visible worklog entries that started after a specific date
    async fn find_after(&self, after: DateTime<Local>) -> WorklogResult<Vec<WorklogEntry>>;

    /// Find visible worklog entries by issue key
    async fn find_by_issue(&self, issue_key: &str) -> WorklogResult<Vec<WorklogEntry>>;

    /// Find visible drafts that are ready to upload
    ///
    /// Returns entries where:
    /// - `provider_worklog_id IS NULL` (draft)
    /// - `stopped_at IS NOT NULL` (completed)
    /// - `issue_key IS NOT NULL`
    /// - `hidden_at IS NULL`
    async fn find_unsynced(&self) -> WorklogResult<Vec<WorklogEntry>>;

    /// Find the canonical entry for a provider worklog ID (including hidden).
    ///
    /// Deterministic ordering: visible before hidden, then newest `updated_at`,
    /// then lowest `id`.
    async fn find_by_provider_id(
        &self,
        provider_worklog_id: &str,
    ) -> WorklogResult<Option<WorklogEntry>>;

    /// Hide an entry locally (never propagated to remote)
    async fn hide(&self, id: &str) -> WorklogResult<()>;

    /// Mark an entry hidden because its remote worklog was deleted or is gone
    async fn mark_remote_deleted(&self, id: &str) -> WorklogResult<()>;

    /// Restore a locally hidden entry
    async fn unhide(&self, id: &str) -> WorklogResult<()>;

    /// Hard-delete a local entry (for drafts)
    async fn delete_local(&self, id: &str) -> WorklogResult<()>;
}

/// Repository for issue operations
#[cfg_attr(test, automock)]
#[async_trait]
pub trait IssueRepository: Send + Sync {
    /// Add or update issues
    async fn add_issues(&self, issues: &[Issue]) -> WorklogResult<()>;

    /// Find an issue by key
    async fn find_by_key(&self, key: &str) -> WorklogResult<Option<Issue>>;

    /// Find issues by keys
    async fn find_by_keys(&self, keys: &[String]) -> WorklogResult<Vec<Issue>>;

    /// Find all issues
    async fn find_all(&self) -> WorklogResult<Vec<Issue>>;

    /// Search issues by text (searches in key, summary, description, tags)
    async fn search(&self, query: &str) -> WorklogResult<Vec<Issue>>;

    /// Get unique issue keys that have visible worklog entries
    async fn find_keys_with_worklogs(&self) -> WorklogResult<Vec<String>>;

    /// Delete an issue
    async fn delete(&self, key: &str) -> WorklogResult<()>;
}

/// Repository for user operations
#[cfg_attr(test, automock)]
#[async_trait]
pub trait UserRepository: Send + Sync {
    /// Save or update the current user
    async fn save_current_user(&self, user: &User) -> WorklogResult<()>;

    /// Get the current user
    async fn get_current_user(&self) -> WorklogResult<Option<User>>;
}

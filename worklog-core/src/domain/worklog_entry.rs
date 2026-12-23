//! Unified worklog entry (mirror or draft, timer or completed)

use crate::domain::IssueKey;
use chrono::{DateTime, Duration, Local};
use log::warn;
use serde::{Deserialize, Serialize};

/// Hidden only in this app; the remote worklog still exists.
pub const HIDDEN_REASON_LOCAL: &str = "local";
/// Hidden because the remote worklog was deleted or no longer exists.
pub const HIDDEN_REASON_REMOTE_DELETED: &str = "remote_deleted";

/// A worklog entry representing tracked time
///
/// This type unifies the concepts of "timer" and "worklog":
/// - `stopped_at = None` → Active timer (work in progress)
/// - `stopped_at = Some(time)` → Completed worklog (work finished)
///
/// It also unifies the two storage roles:
/// - **Draft**: `provider_worklog_id = None` (local-only, never synced)
/// - **Mirror**: `provider_worklog_id = Some(id)` (cached copy of a Jira worklog)
///
/// # Examples
///
/// ## Starting a timer
///
/// ```rust
/// use worklog_core::domain::WorklogEntry;
///
/// let entry = WorklogEntry::start_now(
///     Some("PROJ-123".to_string()),
///     Some("Working on feature".to_string())
/// );
///
/// assert!(entry.is_active());
/// assert!(entry.is_draft());
/// assert_eq!(entry.issue_key.as_deref(), Some("PROJ-123"));
/// ```
///
/// ## Stopping a timer
///
/// ```rust
/// use worklog_core::domain::WorklogEntry;
/// use chrono::Local;
///
/// let mut entry = WorklogEntry::start_now(None, None);
/// entry.stop(Local::now());
///
/// assert!(!entry.is_active());
/// assert!(entry.duration().is_some());
/// ```
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorklogEntry {
    /// Unique identifier for this entry
    pub id: Option<String>,

    /// Optional issue key (can track work without an issue)
    pub issue_key: Option<String>,

    /// When the work started
    pub started_at: DateTime<Local>,

    /// When the work stopped (None = still active/timer running)
    pub stopped_at: Option<DateTime<Local>>,

    /// Time spent in seconds (calculated from `stopped_at` - `started_at`)
    pub time_spent_seconds: Option<i32>,

    /// Optional comment describing the work
    pub comment: Option<String>,

    /// Generic tags (e.g., `["backend", "api", "bug-fix"]`).
    /// Local-only metadata; never sent to Jira.
    #[serde(default)]
    pub tags: Vec<String>,

    /// ID from external provider (e.g., Jira worklog ID).
    /// `None` = draft, `Some` = mirror.
    pub provider_worklog_id: Option<String>,

    /// When this entry was hidden locally (never propagated to Jira)
    #[serde(default)]
    pub hidden_at: Option<DateTime<Local>>,

    /// Why this entry was hidden: `"local"` when hidden only in this app, or
    /// `"remote_deleted"` when the remote worklog was deleted or disappeared.
    #[serde(default)]
    pub hidden_reason: Option<String>,

    /// When this record was created
    #[serde(default = "chrono::Local::now")]
    pub created_at: DateTime<Local>,

    /// When this record was last updated
    #[serde(default = "chrono::Local::now")]
    pub updated_at: DateTime<Local>,
}

impl WorklogEntry {
    /// Start a new worklog entry (timer) with the current time
    ///
    /// # Arguments
    /// * `issue_key` - Optional issue key to associate with this work
    /// * `comment` - Optional description of the work
    ///
    /// # Returns
    /// A new active worklog entry (timer)
    #[must_use]
    pub fn start_now(issue_key: Option<String>, comment: Option<String>) -> Self {
        let now = Local::now();
        Self {
            id: None,
            issue_key,
            started_at: now,
            stopped_at: None, // Active timer!
            time_spent_seconds: None,
            comment,
            tags: Vec::new(),
            provider_worklog_id: None,
            hidden_at: None,
            hidden_reason: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Start a new worklog entry at a specific time
    #[must_use]
    pub fn start_at(
        started_at: DateTime<Local>,
        issue_key: Option<String>,
        comment: Option<String>,
    ) -> Self {
        let now = Local::now();
        Self {
            id: None,
            issue_key,
            started_at,
            stopped_at: None,
            time_spent_seconds: None,
            comment,
            tags: Vec::new(),
            provider_worklog_id: None,
            hidden_at: None,
            hidden_reason: None,
            created_at: now,
            updated_at: now,
        }
    }

    /// Check if this entry is active (timer is running)
    ///
    /// An entry is active when `stopped_at` is `None`.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.stopped_at.is_none()
    }

    /// Check if this entry is a local draft (no provider worklog ID)
    #[must_use]
    pub fn is_draft(&self) -> bool {
        self.provider_worklog_id.is_none()
    }

    /// Check if this entry is a mirror of a remote worklog
    #[must_use]
    pub fn is_mirror(&self) -> bool {
        self.provider_worklog_id.is_some()
    }

    /// Check if this entry is hidden locally
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.hidden_at.is_some()
    }

    /// Check if this hidden entry was removed from the remote tracker.
    #[must_use]
    pub fn is_remote_deleted(&self) -> bool {
        self.hidden_reason.as_deref() == Some(HIDDEN_REASON_REMOTE_DELETED)
    }

    /// Calculate the duration of this entry
    ///
    /// Returns None if the entry is still active (no `stopped_at` time).
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        self.stopped_at.map(|stop| stop - self.started_at)
    }

    /// Get the duration in seconds
    #[must_use]
    pub fn duration_seconds(&self) -> Option<i32> {
        self.duration()
            .and_then(|d| i32::try_from(d.num_seconds()).ok())
    }

    /// Stop this worklog entry (convert from timer to completed worklog)
    ///
    /// # Arguments
    /// * `at` - The time when work stopped
    ///
    /// This method:
    /// - Sets `stopped_at` to the provided time
    /// - Calculates `time_spent_seconds` from the duration
    /// - Updates `updated_at` to now
    ///
    /// If the entry is already stopped, this does nothing.
    pub fn stop(&mut self, at: DateTime<Local>) {
        if self.is_active() {
            self.stopped_at = Some(at);
            self.time_spent_seconds =
                if let Ok(secs) = i32::try_from((at - self.started_at).num_seconds()) {
                    Some(secs)
                } else {
                    warn!("Worklog duration exceeds i32 range; time_spent_seconds will be None");
                    None
                };
            self.updated_at = Local::now();
        }
    }

    /// Stop this worklog entry at the current time
    pub fn stop_now(&mut self) {
        self.stop(Local::now());
    }

    /// Update the comment
    pub fn set_comment(&mut self, comment: Option<String>) {
        self.comment = comment;
        self.updated_at = Local::now();
    }

    /// Update the issue key
    pub fn set_issue_key(&mut self, issue_key: Option<String>) {
        self.issue_key = issue_key;
        self.updated_at = Local::now();
    }

    /// Add a tag
    pub fn add_tag(&mut self, tag: String) {
        if !self.tags.contains(&tag) {
            self.tags.push(tag);
            self.updated_at = Local::now();
        }
    }

    /// Remove a tag
    pub fn remove_tag(&mut self, tag: &str) {
        if let Some(pos) = self.tags.iter().position(|t| t == tag) {
            self.tags.remove(pos);
            self.updated_at = Local::now();
        }
    }

    /// Hide this entry locally (never propagated to Jira)
    pub fn hide(&mut self, now: DateTime<Local>) {
        self.hidden_at = Some(now);
        self.hidden_reason = Some(HIDDEN_REASON_LOCAL.to_string());
        self.updated_at = now;
    }

    /// Mark this entry hidden because the remote worklog was deleted or is gone.
    pub fn mark_remote_deleted(&mut self, now: DateTime<Local>) {
        self.hidden_at = Some(now);
        self.hidden_reason = Some(HIDDEN_REASON_REMOTE_DELETED.to_string());
        self.updated_at = now;
    }

    /// Restore a locally hidden entry
    pub fn unhide(&mut self) {
        self.hidden_at = None;
        self.hidden_reason = None;
        self.updated_at = Local::now();
    }

    /// Get the issue key as an `IssueKey` value object
    #[must_use]
    pub fn issue_key_obj(&self) -> Option<IssueKey> {
        self.issue_key.as_ref().map(IssueKey::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn test_start_now() {
        let entry = WorklogEntry::start_now(Some("TEST-1".into()), Some("Working".into()));

        assert!(entry.is_active());
        assert!(entry.is_draft());
        assert!(!entry.is_mirror());
        assert!(!entry.is_hidden());
        assert_eq!(entry.issue_key, Some("TEST-1".into()));
        assert_eq!(entry.comment, Some("Working".into()));
        assert!(entry.stopped_at.is_none());
        assert!(entry.time_spent_seconds.is_none());
        assert!(entry.provider_worklog_id.is_none());
        assert!(entry.hidden_at.is_none());
    }

    #[test]
    fn test_stop() {
        let mut entry = WorklogEntry::start_now(None, None);
        let start = entry.started_at;

        // Simulate working for 1 hour
        let stop_time = start + Duration::hours(1);
        entry.stop(stop_time);

        assert!(!entry.is_active());
        assert_eq!(entry.stopped_at, Some(stop_time));
        assert_eq!(entry.time_spent_seconds, Some(3600));
        assert_eq!(entry.duration_seconds(), Some(3600));
    }

    #[test]
    fn test_stop_already_stopped() {
        let mut entry = WorklogEntry::start_now(None, None);
        let start = entry.started_at;

        entry.stop(start + Duration::hours(1));
        let first_stop = entry.stopped_at;

        // Try to stop again - should not change
        entry.stop(start + Duration::hours(2));
        assert_eq!(entry.stopped_at, first_stop);
    }

    #[test]
    fn test_draft_and_mirror() {
        let mut entry = WorklogEntry::start_now(Some("TEST-1".into()), None);
        assert!(entry.is_draft());
        assert!(!entry.is_mirror());

        entry.provider_worklog_id = Some("jira-123".into());
        assert!(!entry.is_draft());
        assert!(entry.is_mirror());
    }

    #[test]
    fn test_hide_and_unhide() {
        let mut entry = WorklogEntry::start_now(None, None);
        let now = Local::now();
        entry.hide(now);

        assert!(entry.is_hidden());
        assert_eq!(entry.hidden_at, Some(now));
        assert_eq!(entry.hidden_reason.as_deref(), Some(HIDDEN_REASON_LOCAL));
        assert!(!entry.is_remote_deleted());
        assert_eq!(entry.updated_at, now);

        entry.mark_remote_deleted(now);
        assert!(entry.is_remote_deleted());
        assert_eq!(
            entry.hidden_reason.as_deref(),
            Some(HIDDEN_REASON_REMOTE_DELETED)
        );

        entry.unhide();
        assert!(!entry.is_hidden());
        assert!(entry.hidden_at.is_none());
        assert!(entry.hidden_reason.is_none());
        assert!(!entry.is_remote_deleted());
    }

    #[test]
    fn test_tags() {
        let mut entry = WorklogEntry::start_now(None, None);

        entry.add_tag("backend".into());
        entry.add_tag("api".into());
        assert_eq!(entry.tags, vec!["backend", "api"]);

        // Adding duplicate does nothing
        entry.add_tag("backend".into());
        assert_eq!(entry.tags, vec!["backend", "api"]);

        entry.remove_tag("backend");
        assert_eq!(entry.tags, vec!["api"]);
    }

    #[test]
    fn test_set_comment() {
        let mut entry = WorklogEntry::start_now(None, None);
        entry.set_comment(Some("New comment".into()));
        assert_eq!(entry.comment, Some("New comment".into()));
    }

    #[test]
    fn test_set_issue_key() {
        let mut entry = WorklogEntry::start_now(None, None);
        entry.set_issue_key(Some("TEST-123".into()));
        assert_eq!(entry.issue_key, Some("TEST-123".into()));
    }
}

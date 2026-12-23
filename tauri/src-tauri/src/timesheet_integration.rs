use crate::models::WorkSession;
use crate::services::Services;
use anyhow::Result;
use chrono::{DateTime, Local, Utc};
use std::sync::Arc;
use worklog_core::{
    DeleteResult, DeleteScope, EditResult, PushResult, RefreshResult, WorklogEntry,
};

fn issue_key_in_projects(key: &str, projects: &[String]) -> bool {
    projects.is_empty()
        || projects.iter().any(|project| {
            key.strip_prefix(project.as_str())
                .is_some_and(|rest| rest.starts_with('-'))
        })
}

/// Integration with the ~/timesheet worklog library
pub struct TimesheetIntegration {
    services: Arc<Services>,
    local_only_mode: bool,
}

impl TimesheetIntegration {
    /// Creates a new integration instance with Jira support (requires config file)
    pub fn new() -> Result<Self> {
        let services = Services::new()?;

        Ok(Self {
            services: Arc::new(services),
            local_only_mode: false,
        })
    }

    /// Creates a new integration instance in local-only mode (no Jira, no config needed)
    pub fn new_local_only() -> Result<Self> {
        let services = Services::new_local_only()?;

        Ok(Self {
            services: Arc::new(services),
            local_only_mode: true,
        })
    }

    /// Start a timer for an issue (uses worklog library)
    /// If `issue_key` is None, starts a timer without an issue (won't sync to Jira)
    pub async fn start_timer(
        &self,
        issue_key: Option<&str>,
        comment: Option<String>,
    ) -> Result<()> {
        // Start timer using new unified service
        self.services
            .worklog
            .start_timer(issue_key.map(String::from), Local::now(), comment)
            .await?;

        Ok(())
    }

    /// Stop the active timer and create a worklog entry
    pub async fn stop_timer(&self, comment: Option<String>) -> Option<WorkSession> {
        self.stop_timer_at(None, comment).await
    }

    /// Stop the active timer at a specific time
    pub async fn stop_timer_at(
        &self,
        stopped_at: Option<DateTime<Utc>>,
        comment: Option<String>,
    ) -> Option<WorkSession> {
        let stop_time = stopped_at.map_or_else(Local::now, |utc| utc.with_timezone(&Local));

        match self
            .services
            .worklog
            .stop_active_timer(stop_time, comment.clone())
            .await
        {
            Ok(entry) => {
                // Convert WorklogEntry to TaskSession
                let issue_key = if entry.issue_key.as_deref() == Some("UNASSIGNED")
                    || entry.issue_key.is_none()
                {
                    None
                } else {
                    entry.issue_key.clone()
                };

                let session = WorkSession {
                    id: entry.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    issue_key,
                    start_date: entry.started_at.with_timezone(&chrono::Utc),
                    end_date: entry.stopped_at.map(|dt| dt.with_timezone(&chrono::Utc)),
                    comment: entry.comment,
                    in_progress: false,
                    synced_to_tracker: entry.provider_worklog_id.is_some(),
                    tracker_worklog_id: entry.provider_worklog_id.clone(),
                    time_codes: vec![], // Time codes are managed separately
                    hidden_reason: None,
                };
                Some(session)
            }
            Err(e) => {
                eprintln!("Error stopping timer: {e}");
                None
            }
        }
    }

    /// Get the currently active timer
    pub async fn get_active_timer(&self) -> Result<Option<WorkSession>> {
        match self.services.worklog.get_active_timer().await? {
            Some(entry) => {
                let issue_key = if entry.issue_key.as_deref() == Some("UNASSIGNED")
                    || entry.issue_key.is_none()
                {
                    None
                } else {
                    entry.issue_key.clone()
                };

                let session = WorkSession {
                    id: entry.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    issue_key,
                    start_date: entry.started_at.with_timezone(&chrono::Utc),
                    end_date: entry.stopped_at.map(|dt| dt.with_timezone(&chrono::Utc)),
                    comment: entry.comment,
                    in_progress: true,
                    synced_to_tracker: entry.provider_worklog_id.is_some(),
                    tracker_worklog_id: entry.provider_worklog_id.clone(),
                    time_codes: vec![],
                    hidden_reason: None,
                };
                Ok(Some(session))
            }
            None => Ok(None),
        }
    }

    /// Update the issue key and comment on the active local timer.
    ///
    /// This only modifies the local entry and never calls Jira.
    ///
    /// # Errors
    /// Returns an error if there is no active timer or the local update fails.
    pub async fn update_active_timer(
        &self,
        issue_key: Option<String>,
        comment: Option<String>,
    ) -> Result<WorkSession> {
        let active = self
            .services
            .worklog
            .get_active_timer()
            .await?
            .ok_or_else(|| anyhow::anyhow!("No active timer"))?;
        let id = active
            .id
            .ok_or_else(|| anyhow::anyhow!("Active timer has no ID"))?;

        let mut updated_entry = None;
        self.services
            .worklog
            .modify_entry(&id, |entry| {
                if !entry.is_active() {
                    return Err(worklog_core::WorklogError::NoActiveEntry);
                }
                entry.issue_key.clone_from(&issue_key);
                entry.comment.clone_from(&comment);
                entry.updated_at = Local::now();
                updated_entry = Some(entry.clone());
                Ok(true)
            })
            .await?;

        let updated = updated_entry.ok_or_else(|| anyhow::anyhow!("Active timer not found"))?;
        Ok(entry_to_session(updated))
    }

    /// Discard the active local timer without creating a completed session.
    ///
    /// # Errors
    /// Returns an error if there is no active timer or the local deletion fails.
    pub async fn discard_active_timer(&self) -> Result<()> {
        self.services.worklog.discard_active_timer().await?;
        Ok(())
    }

    /// Count completed local drafts that have an issue key and are not yet in Jira.
    ///
    /// # Errors
    /// Returns an error if the local worklog store cannot be read.
    pub async fn count_unsynced_drafts(&self) -> Result<usize> {
        let entries = self.services.worklog.find_all().await?;
        Ok(entries
            .iter()
            .filter(|entry| {
                entry.is_draft() && entry.stopped_at.is_some() && entry.issue_key.is_some()
            })
            .count())
    }

    /// Count completed local sessions that have no issue key and cannot upload.
    pub async fn count_local_only_sessions(&self) -> Result<usize> {
        let entries = self.services.worklog.find_all().await?;
        Ok(entries
            .iter()
            .filter(|entry| {
                entry.is_draft()
                    && entry.stopped_at.is_some()
                    && entry
                        .issue_key
                        .as_deref()
                        .is_none_or(|key| key.trim().is_empty())
            })
            .count())
    }

    /// Get all timers (completed and active) from the worklog library
    pub async fn get_all_timers(&self) -> Result<Vec<WorkSession>> {
        // Return all visible worklogs, including older Jira history (Sync all).
        let entries = self.services.worklog.find_all().await?;

        // Convert WorklogEntry objects to TaskSession format
        Ok(entries.into_iter().map(entry_to_session).collect())
    }

    /// Get all locally hidden timers/sessions
    pub async fn get_hidden_timers(&self) -> Result<Vec<WorkSession>> {
        let entries = self.services.worklog.find_all_including_hidden().await?;
        Ok(entries
            .into_iter()
            .filter(WorklogEntry::is_hidden)
            .map(entry_to_session)
            .collect())
    }

    /// Assign an issue key to a session (timer/worklog entry)
    ///
    /// Drafts are updated locally; mirrors are updated through Jira via
    /// `update_session`/`edit_mirror` (write-through).
    pub async fn assign_issue_to_session(
        &self,
        session_id: &str,
        issue_key: &str,
    ) -> Result<Vec<String>> {
        let entry = self
            .services
            .worklog
            .find_by_id(session_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
        let started_at = entry.started_at.with_timezone(&Utc);
        let stopped_at = entry.stopped_at.map(|dt| dt.with_timezone(&Utc));
        self.update_session(
            session_id,
            started_at,
            stopped_at,
            Some(issue_key.to_string()),
            entry.comment,
        )
        .await
    }

    /// Get all Jira issues - combines local cache with fresh issues from Jira,
    /// restricted to the configured project keys (all projects when none set).
    /// Return cached issues only (no network) — suitable for tray menu rebuilds.
    pub async fn get_cached_issues(&self) -> Result<Vec<JiraIssue>> {
        let configured_projects = worklog_config::config::load_with_keychain_lookup()
            .map_or_default(|cfg| cfg.issue_tracker.get_projects());

        let local_issues = self.services.issue.get_all_issues().await?;

        Ok(local_issues
            .into_iter()
            .filter(|issue| issue.key != "UNASSIGNED")
            .filter(|issue| issue_key_in_projects(&issue.key, &configured_projects))
            .map(|issue| JiraIssue {
                key: issue.key,
                summary: issue.summary,
                from_cache: true,
            })
            .collect())
    }

    pub async fn get_all_issues(&self) -> Result<Vec<JiraIssue>> {
        use std::collections::HashSet;

        let configured_projects = worklog_config::config::load_with_keychain_lookup()
            .map_or_default(|cfg| cfg.issue_tracker.get_projects());
        let mut jira_issues = self.get_cached_issues().await?;
        println!("Found {} issues in local cache", jira_issues.len());

        // Keep track of keys we already have
        let mut seen_keys: HashSet<String> = jira_issues.iter().map(|i| i.key.clone()).collect();

        // Fetch recent issues from Jira (if not in local-only mode)
        if self.local_only_mode {
            println!("In local-only mode, skipping Jira fetch");
            println!("To see Jira issues, please configure Jira in Settings");
        } else {
            println!("Fetching fresh issues from Jira...");

            // Get issues the current user has recently worked on (via tracker)
            match self.services.issue.get_recently_worked_issues().await {
                Ok(fresh_issues) => {
                    println!("Fetched {} issues from Jira", fresh_issues.len());

                    // Filter for new issues not in cache
                    let new_issues: Vec<_> = fresh_issues
                        .into_iter()
                        .filter(|issue| issue_key_in_projects(&issue.key, &configured_projects))
                        .filter(|issue| !seen_keys.contains(&issue.key))
                        .collect();

                    if !new_issues.is_empty() {
                        println!("Found {} new issues to cache", new_issues.len());

                        // Save new issues to cache using the IssueService
                        self.services.issue.add_issues(&new_issues).await?;

                        // Add to result set
                        for issue in &new_issues {
                            jira_issues.push(JiraIssue {
                                key: issue.key.clone(),
                                summary: issue.summary.clone(),
                                from_cache: false,
                            });
                            seen_keys.insert(issue.key.clone());
                        }
                    }
                }
                Err(e) => {
                    eprintln!("Failed to fetch fresh issues from Jira: {e}");
                    // Continue with just local cache
                }
            }
        }

        println!("Returning {} total issues", jira_issues.len());
        Ok(jira_issues)
    }

    /// Check if running in local-only mode
    pub fn is_local_only(&self) -> bool {
        self.local_only_mode
    }

    /// Add a new worklog entry
    pub async fn add_worklog_entry(&self, entry: &worklog_core::WorklogEntry) -> Result<String> {
        self.services
            .worklog
            .add_entry(entry)
            .await
            .map_err(Into::into)
    }

    /// Refresh local mirrors from Jira (pull only, never mutates Jira)
    pub async fn refresh(&self, days_back: Option<i64>) -> Result<RefreshResult> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .sync
            .refresh(days_back)
            .await
            .map_err(Into::into)
    }

    /// Refresh local mirrors from Jira with an all-time window (pull only)
    pub async fn refresh_all(&self) -> Result<RefreshResult> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services.sync.refresh_all().await.map_err(Into::into)
    }

    /// Upload local drafts to Jira
    pub async fn push_drafts(&self, force_draft_ids: &[String]) -> Result<PushResult> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .sync
            .push_drafts(force_draft_ids)
            .await
            .map_err(Into::into)
    }

    /// Write-through edit of an existing synced worklog
    pub async fn edit_worklog_entry(&self, entry: &WorklogEntry) -> Result<EditResult> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .sync
            .edit_mirror(entry)
            .await
            .map_err(Into::into)
    }

    /// Link a local draft to an existing remote worklog
    pub async fn link_draft(
        &self,
        local_id: &str,
        provider_worklog_id: &str,
    ) -> Result<WorklogEntry> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .sync
            .link_draft(local_id, provider_worklog_id)
            .await
            .map_err(Into::into)
    }

    /// Delete a worklog locally or from Jira depending on `scope`
    pub async fn delete_worklog(&self, id: &str, scope: DeleteScope) -> Result<DeleteResult> {
        if self.local_only_mode && matches!(scope, DeleteScope::Jira) {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .sync
            .delete_mirror(id, scope)
            .await
            .map_err(Into::into)
    }

    /// Hide a worklog locally (never calls Jira)
    pub async fn hide_worklog(&self, id: &str) -> Result<()> {
        self.services.sync.hide(id).await.map_err(Into::into)
    }

    /// Restore a locally hidden worklog (never calls Jira)
    pub async fn unhide_worklog(&self, id: &str) -> Result<()> {
        self.services.sync.unhide(id).await.map_err(Into::into)
    }

    /// Delete a session locally (hide) or from Jira; other/missing scope maps to local
    pub async fn delete_session(&self, id: &str, scope: Option<&str>) -> Result<()> {
        if scope == Some("jira") {
            let result = self.delete_worklog(id, DeleteScope::Jira).await?;
            if result.already_gone {
                eprintln!("Warning: worklog {id} was already gone from Jira; removed locally");
            }
            Ok(())
        } else {
            self.hide_worklog(id).await
        }
    }

    /// Update a session's Jira fields.
    ///
    /// Drafts are updated locally. Mirrors are updated through Jira
    /// (`edit_mirror`); on failure the local row is unchanged. A call where all
    /// Jira fields are unchanged is a no-op with no Jira call. Returns warnings
    /// produced by write-through edits (for example an orphaned old worklog
    /// after an issue move).
    pub async fn update_session(
        &self,
        id: &str,
        started_at: DateTime<Utc>,
        stopped_at: Option<DateTime<Utc>>,
        issue_key: Option<String>,
        comment: Option<String>,
    ) -> Result<Vec<String>> {
        let entry = self
            .services
            .worklog
            .find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Worklog entry {id} not found"))?;

        let new_started_at = started_at.with_timezone(&Local);
        let new_stopped_at = stopped_at.map(|dt| dt.with_timezone(&Local));
        if entry.is_active() != new_stopped_at.is_none() {
            return Err(anyhow::anyhow!(
                "Active timers must be stopped or started from the timer; completed sessions require an end time"
            ));
        }
        let new_duration = match new_stopped_at {
            Some(stopped) => {
                let seconds = stopped.signed_duration_since(new_started_at).num_seconds();
                Some(i32::try_from(seconds).map_err(|_| {
                    anyhow::anyhow!("Session duration is out of range: {seconds} seconds")
                })?)
            }
            None => None,
        };

        if entry.started_at == new_started_at
            && entry.stopped_at == new_stopped_at
            && entry.issue_key == issue_key
            && entry.comment == comment
            && entry.time_spent_seconds == new_duration
        {
            return Ok(Vec::new());
        }

        let apply_fields = |target: &mut WorklogEntry| {
            target.started_at = new_started_at;
            target.stopped_at = new_stopped_at;
            target.issue_key.clone_from(&issue_key);
            target.comment.clone_from(&comment);
            target.time_spent_seconds = new_duration;
        };

        if entry.is_mirror() {
            let mut edited = entry;
            apply_fields(&mut edited);
            let result = self.edit_worklog_entry(&edited).await?;
            for warning in &result.warnings {
                log::warn!("{warning}");
            }
            return Ok(result.warnings);
        }

        // Draft update is atomic under the shared service lock: re-read the
        // freshest row so a concurrent upload/link is never overwritten.
        let changed = self
            .services
            .worklog
            .modify_entry(id, |current| {
                if !current.is_draft() {
                    // Became a mirror concurrently; do not bypass write-through.
                    return Ok(false);
                }
                if current.started_at == new_started_at
                    && current.stopped_at == new_stopped_at
                    && current.issue_key == issue_key
                    && current.comment == comment
                    && current.time_spent_seconds == new_duration
                {
                    return Ok(false);
                }
                apply_fields(current);
                current.updated_at = Local::now();
                Ok(true)
            })
            .await?;
        if changed {
            return Ok(Vec::new());
        }

        // Either the draft was already unchanged, or it became a mirror while
        // we waited for the lock. In the latter case write through to Jira.
        let fresh = self
            .services
            .worklog
            .find_by_id(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("Worklog entry {id} not found"))?;
        if fresh.is_mirror() {
            let mut edited = fresh;
            apply_fields(&mut edited);
            let result = self.edit_worklog_entry(&edited).await?;
            for warning in &result.warnings {
                log::warn!("{warning}");
            }
            return Ok(result.warnings);
        }
        Ok(Vec::new())
    }

    /// Replace local-only tags on a session without calling Jira
    pub async fn update_tags(&self, id: &str, tags: &[String]) -> Result<()> {
        self.services
            .worklog
            .modify_entry(id, |entry| {
                entry.tags = tags.to_vec();
                entry.updated_at = Local::now();
                Ok(true)
            })
            .await?;
        Ok(())
    }

    /// Test whether the stored Jira credentials can reach Jira.
    /// Returns Ok(()) on success, Err with a human-readable message on failure.
    /// In local-only mode this always returns an error so the UI can show "not configured".
    pub async fn verify_jira_connection(&self) -> Result<()> {
        if self.local_only_mode {
            return Err(anyhow::anyhow!("Jira is not configured"));
        }
        self.services
            .issue_tracker
            .check_connection()
            .await
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("{e}"))
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct JiraIssue {
    pub key: String,
    pub summary: String,
    pub from_cache: bool,
}

fn entry_to_session(mut entry: WorklogEntry) -> WorkSession {
    let issue_key = entry.issue_key.take().filter(|key| key != "UNASSIGNED");
    let in_progress = entry.stopped_at.is_none();
    let synced_to_tracker = entry.provider_worklog_id.is_some();
    let tracker_worklog_id = entry.provider_worklog_id.clone();
    WorkSession {
        id: entry.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        issue_key,
        start_date: entry.started_at.with_timezone(&chrono::Utc),
        end_date: entry.stopped_at.map(|dt| dt.with_timezone(&chrono::Utc)),
        comment: entry.comment,
        in_progress,
        synced_to_tracker,
        tracker_worklog_id,
        time_codes: vec![],
        hidden_reason: entry.hidden_reason,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::assert_is_empty)]
    use super::*;
    use chrono::TimeZone;
    use std::collections::HashMap;
    use std::sync::Mutex as StdMutex;
    use worklog_core::{
        Issue, IssueService, IssueTrackerClient, SyncService, User, UserService, WorklogEntry,
        WorklogError, WorklogResult, WorklogService, WorklogStorage,
    };
    use worklog_sqlite_storage::SqliteStorage;

    #[derive(Default)]
    struct TrackerCalls {
        update_worklog: Vec<WorklogEntry>,
        delete_worklog: Vec<(String, String)>,
        sync_worklog: usize,
        get_worklogs_for_issue: usize,
    }

    struct FakeTracker {
        calls: Arc<StdMutex<TrackerCalls>>,
        fail_update: bool,
        fail_delete: bool,
    }

    impl FakeTracker {
        fn new() -> (Arc<Self>, Arc<StdMutex<TrackerCalls>>) {
            let calls = Arc::new(StdMutex::new(TrackerCalls::default()));
            (
                Arc::new(Self {
                    calls: calls.clone(),
                    fail_update: false,
                    fail_delete: false,
                }),
                calls,
            )
        }

        fn failing_update() -> (Arc<Self>, Arc<StdMutex<TrackerCalls>>) {
            let calls = Arc::new(StdMutex::new(TrackerCalls::default()));
            (
                Arc::new(Self {
                    calls: calls.clone(),
                    fail_update: true,
                    fail_delete: false,
                }),
                calls,
            )
        }

        fn failing_delete() -> (Arc<Self>, Arc<StdMutex<TrackerCalls>>) {
            let calls = Arc::new(StdMutex::new(TrackerCalls::default()));
            (
                Arc::new(Self {
                    calls: calls.clone(),
                    fail_update: false,
                    fail_delete: true,
                }),
                calls,
            )
        }
    }

    #[async_trait::async_trait]
    impl IssueTrackerClient for FakeTracker {
        fn from_url(_url: &str, _config: &HashMap<String, String>) -> WorklogResult<Self>
        where
            Self: Sized,
        {
            Err(WorklogError::ConfigError("not used".to_string()))
        }

        fn tracker_name(&self) -> &'static str {
            "fake"
        }

        async fn get_issue(&self, key: &str) -> WorklogResult<Issue> {
            Err(WorklogError::IssueNotFound(key.to_string()))
        }

        async fn search_issues(&self, _query: &str, _limit: usize) -> WorklogResult<Vec<Issue>> {
            Ok(vec![])
        }

        async fn sync_worklog(&self, _entry: &WorklogEntry) -> WorklogResult<String> {
            self.calls.lock().unwrap().sync_worklog += 1;
            Ok("new-provider-id".to_string())
        }

        async fn update_worklog(&self, entry: &WorklogEntry) -> WorklogResult<()> {
            let mut calls = self.calls.lock().unwrap();
            calls.update_worklog.push(entry.clone());
            if self.fail_update {
                return Err(WorklogError::IssueTrackerError("update failed".to_string()));
            }
            Ok(())
        }

        async fn get_current_user(&self) -> WorklogResult<User> {
            Ok(User::new("user-1", "Fake User"))
        }

        async fn check_connection(&self) -> WorklogResult<bool> {
            Ok(true)
        }

        async fn search_issues_in_project(
            &self,
            _project_key: &str,
            _all_users: Option<bool>,
        ) -> WorklogResult<Vec<Issue>> {
            Ok(vec![])
        }

        async fn get_worklogs_for_issue(
            &self,
            _issue_key: &str,
            _since: DateTime<Utc>,
        ) -> WorklogResult<Vec<WorklogEntry>> {
            self.calls.lock().unwrap().get_worklogs_for_issue += 1;
            Ok(vec![])
        }

        async fn delete_worklog(&self, issue_key: &str, worklog_id: &str) -> WorklogResult<()> {
            self.calls
                .lock()
                .unwrap()
                .delete_worklog
                .push((issue_key.to_string(), worklog_id.to_string()));
            if self.fail_delete {
                return Err(WorklogError::IssueTrackerError("delete failed".to_string()));
            }
            Ok(())
        }

        async fn get_recently_worked_issues(&self) -> WorklogResult<Vec<Issue>> {
            Ok(vec![])
        }
    }

    fn test_integration(tracker: Arc<FakeTracker>, local_only_mode: bool) -> TimesheetIntegration {
        let storage = SqliteStorage::from_url("sqlite://:memory:", None).unwrap();
        let worklog_repo = storage.worklog_repository();
        let issue_repo = storage.issue_repository();
        let user_repo = storage.user_repository();
        let tracker_dyn: Arc<dyn IssueTrackerClient> = tracker;
        let worklog = Arc::new(WorklogService::new(
            worklog_repo.clone(),
            tracker_dyn.clone(),
        ));
        let issue = Arc::new(IssueService::new(issue_repo.clone(), tracker_dyn.clone()));
        let user = Arc::new(UserService::new(user_repo, tracker_dyn.clone()));
        let sync = Arc::new(SyncService::new(
            worklog_repo,
            issue_repo,
            tracker_dyn.clone(),
        ));
        let services = Services {
            worklog,
            issue,
            user,
            sync,
            issue_tracker: tracker_dyn,
        };
        TimesheetIntegration {
            services: Arc::new(services),
            local_only_mode,
        }
    }

    fn fixed_times() -> (DateTime<Local>, DateTime<Local>) {
        let started = Local.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let stopped = Local.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
        (started, stopped)
    }

    fn mirror_entry(provider_worklog_id: &str, comment: &str) -> WorklogEntry {
        let (started, stopped) = fixed_times();
        WorklogEntry {
            id: None,
            issue_key: Some("PROJ-1".to_string()),
            started_at: started,
            stopped_at: Some(stopped),
            time_spent_seconds: Some(3600),
            comment: Some(comment.to_string()),
            tags: vec![],
            provider_worklog_id: Some(provider_worklog_id.to_string()),
            hidden_at: None,
            hidden_reason: None,
            created_at: started,
            updated_at: started,
        }
    }

    #[tokio::test]
    async fn update_session_unchanged_fields_is_noop_without_jira_calls() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let before = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();

        integration
            .update_session(
                &id,
                entry.started_at.with_timezone(&Utc),
                entry.stopped_at.map(|dt| dt.with_timezone(&Utc)),
                entry.issue_key.clone(),
                entry.comment.clone(),
            )
            .await
            .unwrap();

        let after = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after, before);
        let guard = calls.lock().unwrap();
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
        assert_eq!(guard.sync_worklog, 0);
    }

    #[tokio::test]
    async fn update_session_changed_mirror_writes_through_and_updates_local() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let (started, stopped) = fixed_times();

        integration
            .update_session(
                &id,
                started.with_timezone(&Utc),
                Some(stopped.with_timezone(&Utc)),
                Some("PROJ-1".to_string()),
                Some("edited".to_string()),
            )
            .await
            .unwrap();

        {
            let guard = calls.lock().unwrap();
            assert_eq!(guard.update_worklog.len(), 1);
            assert_eq!(guard.update_worklog[0].comment.as_deref(), Some("edited"));
            assert_eq!(
                guard.update_worklog[0].provider_worklog_id.as_deref(),
                Some("jira-1")
            );
            assert_eq!(guard.update_worklog[0].issue_key.as_deref(), Some("PROJ-1"));
            assert!(guard.delete_worklog.is_empty());
        }

        let stored = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.comment.as_deref(), Some("edited"));
        assert_eq!(stored.provider_worklog_id.as_deref(), Some("jira-1"));
    }

    #[tokio::test]
    async fn update_session_issue_move_delete_failure_returns_warning() {
        let (tracker, calls) = FakeTracker::failing_delete();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let (started, stopped) = fixed_times();

        let warnings = integration
            .update_session(
                &id,
                started.with_timezone(&Utc),
                Some(stopped.with_timezone(&Utc)),
                Some("PROJ-2".to_string()),
                Some("original".to_string()),
            )
            .await
            .unwrap();

        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("jira-1"));
        assert!(warnings[0].contains("PROJ-1"));
        assert!(warnings[0].contains("delete failed"));
        let stored = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.issue_key.as_deref(), Some("PROJ-2"));
        assert_eq!(
            stored.provider_worklog_id.as_deref(),
            Some("new-provider-id")
        );
        {
            let guard = calls.lock().unwrap();
            assert_eq!(
                guard.delete_worklog,
                vec![("PROJ-1".to_string(), "jira-1".to_string())]
            );
            assert_eq!(guard.sync_worklog, 1);
            assert!(guard.update_worklog.is_empty());
        }
    }

    #[tokio::test]
    async fn update_session_mirror_failure_leaves_local_unchanged() {
        let (tracker, calls) = FakeTracker::failing_update();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let before = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        let (started, stopped) = fixed_times();

        let result = integration
            .update_session(
                &id,
                started.with_timezone(&Utc),
                Some(stopped.with_timezone(&Utc)),
                Some("PROJ-1".to_string()),
                Some("edited".to_string()),
            )
            .await;

        assert!(result.is_err());
        let after = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after, before);
        assert_eq!(calls.lock().unwrap().update_worklog.len(), 1);
    }

    #[tokio::test]
    async fn update_session_changed_draft_updates_locally_without_jira() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let mut entry = mirror_entry("unused", "original");
        entry.provider_worklog_id = None;
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let (started, stopped) = fixed_times();

        integration
            .update_session(
                &id,
                started.with_timezone(&Utc),
                Some(stopped.with_timezone(&Utc)),
                Some("PROJ-2".to_string()),
                Some("draft edited".to_string()),
            )
            .await
            .unwrap();

        let stored = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.issue_key.as_deref(), Some("PROJ-2"));
        assert_eq!(stored.comment.as_deref(), Some("draft edited"));
        assert!(stored.provider_worklog_id.is_none());
        let guard = calls.lock().unwrap();
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
        assert_eq!(guard.sync_worklog, 0);
    }

    #[tokio::test]
    async fn update_session_rejects_changing_active_state() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let (started, stopped) = fixed_times();

        // Completed session cannot become end-less through generic update.
        let mut entry = mirror_entry("unused", "original");
        entry.provider_worklog_id = None;
        let completed_id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();
        let result = integration
            .update_session(
                &completed_id,
                started.with_timezone(&Utc),
                None,
                Some("PROJ-1".to_string()),
                Some("original".to_string()),
            )
            .await;
        assert!(result.is_err());
        let stored = integration
            .services
            .worklog
            .find_by_id(&completed_id)
            .await
            .unwrap()
            .unwrap();
        assert!(stored.stopped_at.is_some());

        // Active timer cannot gain an end time through generic update.
        integration
            .start_timer(Some("PROJ-1"), Some("running".to_string()))
            .await
            .unwrap();
        let active = integration.get_active_timer().await.unwrap().unwrap();
        let result = integration
            .update_session(
                &active.id,
                active.start_date,
                Some(stopped.with_timezone(&Utc)),
                active.issue_key.clone(),
                active.comment.clone(),
            )
            .await;
        assert!(result.is_err());
        assert!(integration.get_active_timer().await.unwrap().is_some());

        let guard = calls.lock().unwrap();
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
        assert_eq!(guard.sync_worklog, 0);
    }

    #[tokio::test]
    async fn update_tags_changes_local_without_jira() {
        let (tracker, calls) = FakeTracker::failing_update();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        integration
            .update_tags(&id, &["backend".to_string(), "api".to_string()])
            .await
            .unwrap();

        let stored = integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stored.tags, vec!["backend".to_string(), "api".to_string()]);
        let guard = calls.lock().unwrap();
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
        assert_eq!(guard.sync_worklog, 0);
    }

    #[tokio::test]
    async fn delete_session_local_hides_without_jira_call() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        integration
            .delete_session(&id, Some("local"))
            .await
            .unwrap();

        let hidden = integration.get_hidden_timers().await.unwrap();
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0].id, id);
        assert!(calls.lock().unwrap().delete_worklog.is_empty());
        assert!(integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn delete_session_missing_scope_defaults_to_local() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        integration.delete_session(&id, None).await.unwrap();

        assert_eq!(integration.get_hidden_timers().await.unwrap().len(), 1);
        assert!(calls.lock().unwrap().delete_worklog.is_empty());
    }

    #[tokio::test]
    async fn delete_session_jira_deletes_remote_and_hides_local() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        integration.delete_session(&id, Some("jira")).await.unwrap();

        assert_eq!(
            calls.lock().unwrap().delete_worklog,
            vec![("PROJ-1".to_string(), "jira-1".to_string())]
        );
        let hidden = integration.get_hidden_timers().await.unwrap();
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0].id, id);
        assert_eq!(hidden[0].hidden_reason.as_deref(), Some("remote_deleted"));
    }

    #[tokio::test]
    async fn get_hidden_timers_and_unhide_restore_without_jira() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let entry = mirror_entry("jira-1", "original");
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        integration.hide_worklog(&id).await.unwrap();
        let hidden = integration.get_hidden_timers().await.unwrap();
        assert_eq!(hidden.len(), 1);
        assert_eq!(hidden[0].id, id);
        assert_eq!(hidden[0].tracker_worklog_id.as_deref(), Some("jira-1"));
        assert_eq!(hidden[0].hidden_reason.as_deref(), Some("local"));

        integration.unhide_worklog(&id).await.unwrap();
        assert!(integration.get_hidden_timers().await.unwrap().is_empty());
        assert!(integration
            .services
            .worklog
            .find_by_id(&id)
            .await
            .unwrap()
            .is_some());
        assert!(calls.lock().unwrap().delete_worklog.is_empty());
    }

    #[test]
    fn issue_key_in_projects_filters_by_project_prefix() {
        assert!(issue_key_in_projects("TIME-299", &[]));
        assert!(issue_key_in_projects("TIME-299", &["TIME".to_string()]));
        assert!(issue_key_in_projects(
            "BTS-2",
            &["TIME".to_string(), "BTS".to_string()]
        ));
        assert!(!issue_key_in_projects("TIME-299", &["BTS".to_string()]));
        assert!(!issue_key_in_projects("TIME2-1", &["TIME".to_string()]));
    }

    #[tokio::test]
    async fn get_all_timers_includes_worklogs_older_than_90_days() {
        let (tracker, _calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);
        let mut entry = mirror_entry("jira-old", "old worklog");
        entry.started_at = Local.with_ymd_and_hms(2025, 12, 14, 9, 0, 0).unwrap();
        entry.stopped_at = Some(entry.started_at + chrono::Duration::hours(1));
        let id = integration
            .services
            .worklog
            .add_entry(&entry)
            .await
            .unwrap();

        let sessions = integration.get_all_timers().await.unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, id);
        assert_eq!(sessions[0].tracker_worklog_id.as_deref(), Some("jira-old"));
    }

    #[tokio::test]
    async fn refresh_in_local_only_mode_fails_without_jira_calls() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, true);

        assert!(integration.refresh(Some(30)).await.is_err());
        assert!(integration.refresh_all().await.is_err());

        let guard = calls.lock().unwrap();
        assert_eq!(guard.get_worklogs_for_issue, 0);
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
    }

    #[tokio::test]
    async fn update_active_timer_updates_issue_and_comment_without_jira() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);

        integration
            .start_timer(Some("PROJ-1"), Some("initial".to_string()))
            .await
            .unwrap();

        let updated = integration
            .update_active_timer(Some("PROJ-2".to_string()), Some("edited".to_string()))
            .await
            .unwrap();

        assert_eq!(updated.issue_key.as_deref(), Some("PROJ-2"));
        assert_eq!(updated.comment.as_deref(), Some("edited"));
        assert!(updated.in_progress);
        assert!(updated.end_date.is_none());

        let active = integration.get_active_timer().await.unwrap().unwrap();
        assert_eq!(active.issue_key.as_deref(), Some("PROJ-2"));
        assert_eq!(active.comment.as_deref(), Some("edited"));
        assert!(active.in_progress);

        let guard = calls.lock().unwrap();
        assert_eq!(guard.sync_worklog, 0);
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
    }

    #[tokio::test]
    async fn discard_active_timer_removes_active_entry_without_completed_session() {
        let (tracker, calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);

        integration
            .start_timer(Some("PROJ-1"), Some("initial".to_string()))
            .await
            .unwrap();

        integration.discard_active_timer().await.unwrap();

        assert!(integration.get_active_timer().await.unwrap().is_none());
        assert!(integration.get_all_timers().await.unwrap().is_empty());

        let guard = calls.lock().unwrap();
        assert_eq!(guard.sync_worklog, 0);
        assert!(guard.update_worklog.is_empty());
        assert!(guard.delete_worklog.is_empty());
    }

    #[tokio::test]
    async fn count_unsynced_drafts_counts_only_completed_drafts_with_issue_key() {
        let (tracker, _calls) = FakeTracker::new();
        let integration = test_integration(tracker, false);

        assert_eq!(integration.count_unsynced_drafts().await.unwrap(), 0);

        // Completed draft with an issue key: counts.
        let mut draft = mirror_entry("unused", "draft with key");
        draft.provider_worklog_id = None;
        integration
            .services
            .worklog
            .add_entry(&draft)
            .await
            .unwrap();
        assert_eq!(integration.count_unsynced_drafts().await.unwrap(), 1);

        // Mirror (already in Jira): does not count.
        integration
            .services
            .worklog
            .add_entry(&mirror_entry("jira-1", "mirror"))
            .await
            .unwrap();
        assert_eq!(integration.count_unsynced_drafts().await.unwrap(), 1);

        // Completed draft without an issue key: does not count.
        let mut no_issue = mirror_entry("unused", "draft without key");
        no_issue.provider_worklog_id = None;
        no_issue.issue_key = None;
        integration
            .services
            .worklog
            .add_entry(&no_issue)
            .await
            .unwrap();
        assert_eq!(integration.count_unsynced_drafts().await.unwrap(), 1);

        // Active draft with an issue key: does not count.
        let mut active = mirror_entry("unused", "active draft");
        active.provider_worklog_id = None;
        active.stopped_at = None;
        active.time_spent_seconds = None;
        integration
            .services
            .worklog
            .add_entry(&active)
            .await
            .unwrap();
        assert_eq!(integration.count_unsynced_drafts().await.unwrap(), 1);
    }
}

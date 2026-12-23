//! Sync service for the Jira-canonical mirror/draft model.
//!
//! Jira is the source of truth: local rows are either drafts (no provider worklog
//! ID) or mirrors of Jira worklogs. Explicit operations:
//! - `refresh` (read-only pull)
//! - `push_drafts` / `link_draft` (explicit upload / linking of drafts)
//! - `edit_mirror` / `delete_mirror` (explicit write-through edits and deletes)

use super::acquire_service_lock;
use crate::domain::{
    DeleteResult, DeleteScope, DraftSkip, DraftSkipReason, EditResult, PotentialMatch, PushResult,
    RefreshResult, RemoteWorklog, WorklogEntry,
};
use crate::error::{WorklogError, WorklogResult};
use crate::traits::{IssueRepository, IssueTrackerClient, WorklogRepository};
use chrono::{DateTime, Days, Duration, Local, Utc};
use log::{debug, info, warn};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

const DEFAULT_REFRESH_DAYS: i64 = 30;
const MAX_POTENTIAL_MATCH_START_DIFF_MINUTES: i64 = 15;
const MAX_POTENTIAL_MATCH_DURATION_DIFF_SECONDS: i64 = 600;

/// Service for managing Jira-canonical mirror/draft synchronization
pub struct SyncService {
    worklog_repository: Arc<dyn WorklogRepository>,
    issue_repository: Arc<dyn IssueRepository>,
    issue_tracker: Arc<dyn IssueTrackerClient>,
}

impl SyncService {
    /// Create a new sync service
    ///
    /// # Arguments
    /// * `worklog_repository` - The local worklog repository
    /// * `issue_repository` - The local issue repository
    /// * `issue_tracker` - The remote issue tracker client
    #[must_use]
    pub fn new(
        worklog_repository: Arc<dyn WorklogRepository>,
        issue_repository: Arc<dyn IssueRepository>,
        issue_tracker: Arc<dyn IssueTrackerClient>,
    ) -> Self {
        Self {
            worklog_repository,
            issue_repository,
            issue_tracker,
        }
    }

    /// Acquire the shared in-process single-flight lock guarding all sync
    /// operations and `WorklogService` write paths.
    async fn lock_guard(&self) -> tokio::sync::MutexGuard<'static, ()> {
        acquire_service_lock().await
    }

    /// Pull Jira worklogs from the recent window into local mirrors.
    ///
    /// Read-only with respect to the issue tracker: never creates, updates, or
    /// deletes remote worklogs. Local mirrors absent from an authoritative fetch
    /// are hidden locally, never deleted remotely.
    ///
    /// # Errors
    /// Returns `ValidationError` when `days_back` is less than 1, and propagates
    /// local repository errors.
    pub async fn refresh(&self, days_back: Option<i64>) -> WorklogResult<RefreshResult> {
        let days = days_back.unwrap_or(DEFAULT_REFRESH_DAYS);
        if days < 1 {
            return Err(WorklogError::ValidationError(
                "days_back must be at least 1".to_string(),
            ));
        }
        let days_u64: u64 = days
            .try_into()
            .map_err(|_| WorklogError::ValidationError("Invalid days_back value".to_string()))?;
        let since = Local::now()
            .checked_sub_days(Days::new(days_u64))
            .ok_or_else(|| WorklogError::ValidationError("Invalid days_back value".to_string()))?;
        self.refresh_since(since).await
    }

    /// Pull the complete Jira worklog history into local mirrors.
    ///
    /// Same as `refresh`, but with an all-time window (since the Unix epoch),
    /// so worklogs logged years ago are downloaded too. Read-only with respect
    /// to the issue tracker.
    ///
    /// # Errors
    /// Propagates local repository errors.
    pub async fn refresh_all(&self) -> WorklogResult<RefreshResult> {
        let since = DateTime::<Utc>::from_timestamp(0, 0)
            .ok_or_else(|| WorklogError::ValidationError("Invalid epoch".to_string()))?
            .with_timezone(&Local);
        self.refresh_since(since).await
    }

    async fn refresh_since(&self, since: DateTime<Local>) -> WorklogResult<RefreshResult> {
        let _guard = self.lock_guard().await;
        let since_utc = since.with_timezone(&Utc);
        let mut result = RefreshResult::default();

        let issue_keys = self.discover_issues(&mut result.fetch_errors).await?;

        let mut failed_issues = HashSet::new();
        let mut successful_issues = HashSet::new();
        let mut missing_issues = Vec::new();
        let remote_worklogs = self
            .fetch_remote_worklogs(
                &issue_keys,
                since_utc,
                &mut result.fetch_errors,
                &mut failed_issues,
                &mut successful_issues,
                &mut missing_issues,
            )
            .await?;
        result.missing_issues = missing_issues;

        // Snapshot local rows before applying inserts so removal and potential-match
        // filtering reflect what existed before this refresh. In particular, a
        // remote worklog inserted by this refresh must still be able to surface a
        // potential match for an existing draft.
        let local_entries = self.worklog_repository.find_all_including_hidden().await?;

        let (added, updated) = self.apply_remote_worklogs(&remote_worklogs).await?;
        result.added = added;
        result.updated = updated;

        let seen_provider_ids: HashSet<&str> = remote_worklogs
            .iter()
            .map(|remote| remote.provider_worklog_id.as_str())
            .collect();
        let has_removal_candidate = local_entries.iter().any(|entry| {
            removal_candidate_id(
                entry,
                &local_entries,
                &successful_issues,
                &failed_issues,
                &seen_provider_ids,
                since_utc,
            )
            .is_some()
        });
        if remote_worklogs.is_empty() && has_removal_candidate {
            // Guard against an empty-but-ok fetch caused by an expired token,
            // a changed account, or missing permissions: the Jira client filters
            // by the current user, so such a change makes every mirror look
            // absent. Never hide local mirrors from an all-empty fetch.
            let message = "No remote worklogs returned for any fetched issue; skipping removal of local mirrors (possible token/account/permission change)".to_string();
            warn!("{message}");
            result.fetch_errors.push(message);
        } else {
            result.hidden_remote_removed = self
                .hide_absent_mirrors(
                    &local_entries,
                    &successful_issues,
                    &failed_issues,
                    &seen_provider_ids,
                    since_utc,
                )
                .await?;
        }

        result.potential_matches = potential_matches_for_local(&local_entries, &remote_worklogs);

        info!(
            "Refresh complete: added={}, updated={}, hidden_remote_removed={}, fetch_errors={}, missing_issues={}, potential_matches={}",
            result.added,
            result.updated,
            result.hidden_remote_removed,
            result.fetch_errors.len(),
            result.missing_issues.len(),
            result.potential_matches.len()
        );

        Ok(result)
    }

    async fn discover_issues(
        &self,
        fetch_errors: &mut Vec<String>,
    ) -> WorklogResult<BTreeSet<String>> {
        let mut issue_keys: BTreeSet<String> = self
            .issue_repository
            .find_keys_with_worklogs()
            .await?
            .into_iter()
            .collect();

        match self.issue_tracker.get_recently_worked_issues().await {
            Ok(issues) => {
                debug!("Found {} recently worked issues", issues.len());
                issue_keys.extend(issues.into_iter().map(|issue| issue.key));
            }
            Err(error) => {
                warn!("Failed to fetch recently worked issues: {error}");
                fetch_errors.push(format!("Failed to fetch recently worked issues: {error}"));
            }
        }

        info!("Refreshing worklogs for {} issue(s)", issue_keys.len());
        Ok(issue_keys)
    }

    /// Upload local drafts to the issue tracker.
    ///
    /// Only creates new remote worklogs (`POST`) for completed drafts with an
    /// issue key and positive duration. Drafts that potentially match an
    /// existing remote worklog are skipped unless their ID is in
    /// `force_draft_ids`. Never updates or deletes remote worklogs.
    ///
    /// # Errors
    /// Propagates local repository errors and validates draft timestamps.
    pub async fn push_drafts(&self, force_draft_ids: &[String]) -> WorklogResult<PushResult> {
        let _guard = self.lock_guard().await;
        let visible = self.worklog_repository.find_all().await?;
        let (uploadable, skipped) = classify_drafts(visible);
        let mut result = PushResult {
            skipped,
            ..PushResult::default()
        };

        if uploadable.is_empty() {
            return Ok(result);
        }

        let (remote_worklogs, successful_issues, missing_issues) = self
            .fetch_worklogs_for_drafts(&uploadable, &mut result.fetch_errors)
            .await?;

        let mut eligible_drafts = Vec::new();
        for draft in uploadable {
            let issue_key = draft.issue_key.as_deref().unwrap_or_default();
            if successful_issues.contains(issue_key) {
                eligible_drafts.push(draft);
            } else {
                let reason = if missing_issues.contains(issue_key) {
                    DraftSkipReason::IssueNotFound
                } else {
                    DraftSkipReason::FetchFailed
                };
                result.skipped.push(DraftSkip {
                    local_id: draft_local_id(&draft),
                    reason,
                });
            }
        }

        let forced_ids: HashSet<&str> = force_draft_ids.iter().map(String::as_str).collect();
        let mut potential_match_ids = HashSet::new();
        if !eligible_drafts.is_empty() && !remote_worklogs.is_empty() {
            let all_local = self.worklog_repository.find_all_including_hidden().await?;
            let existing_provider_ids: HashSet<&str> = all_local
                .iter()
                .filter_map(|entry| entry.provider_worklog_id.as_deref())
                .collect();
            let unmatched_remotes: Vec<RemoteWorklog> = remote_worklogs
                .into_iter()
                .filter(|remote| {
                    !existing_provider_ids.contains(remote.provider_worklog_id.as_str())
                })
                .collect();
            // Forced drafts are uploaded regardless, so exclude them from
            // matching; otherwise a forced draft could consume a remote match
            // and starve a non-forced draft that also matches it.
            let non_forced_drafts: Vec<WorklogEntry> = eligible_drafts
                .iter()
                .filter(|draft| !forced_ids.contains(draft_local_id(draft).as_str()))
                .cloned()
                .collect();
            for potential in find_potential_matches(&non_forced_drafts, &unmatched_remotes) {
                potential_match_ids.insert(potential.local_id.clone());
                result.potential_matches.push(potential);
            }
        }

        for draft in eligible_drafts {
            let local_id = draft_local_id(&draft);
            if potential_match_ids.contains(&local_id) {
                result.skipped.push(DraftSkip {
                    local_id,
                    reason: DraftSkipReason::PotentialMatch,
                });
                continue;
            }
            match self.issue_tracker.sync_worklog(&draft).await {
                Ok(provider_worklog_id) => {
                    let mut updated = draft;
                    updated.provider_worklog_id = Some(provider_worklog_id);
                    updated.updated_at = Local::now();
                    self.worklog_repository.update(&updated).await?;
                    result.uploaded += 1;
                }
                Err(error) => {
                    warn!("Failed to upload draft {local_id}: {error}");
                    result.upload_errors.push(format!("{local_id}: {error}"));
                }
            }
        }

        info!(
            "Push drafts complete: uploaded={}, skipped={}, potential_matches={}, upload_errors={}, fetch_errors={}",
            result.uploaded,
            result.skipped.len(),
            result.potential_matches.len(),
            result.upload_errors.len(),
            result.fetch_errors.len()
        );
        Ok(result)
    }

    /// Link a local draft to an existing remote worklog in place.
    ///
    /// Fetches worklogs for the draft's issue since one day before the draft
    /// started and adopts the matching remote worklog's Jira fields while
    /// preserving the local ID, tags, hidden state, and created timestamp.
    /// Never writes to the issue tracker.
    ///
    /// # Errors
    /// Returns `ValidationError` when the visible entry is missing, is not a
    /// draft, or has no issue key. Returns `EntryNotFound` when the remote
    /// worklog is absent from the issue's worklogs. Propagates repository and
    /// tracker errors.
    pub async fn link_draft(
        &self,
        local_id: &str,
        provider_worklog_id: &str,
    ) -> WorklogResult<WorklogEntry> {
        let _guard = self.lock_guard().await;
        let draft = self
            .worklog_repository
            .find_by_id(local_id)
            .await?
            .ok_or_else(|| WorklogError::ValidationError(format!("Entry {local_id} not found")))?;
        if !draft.is_draft() {
            return Err(WorklogError::ValidationError(
                "Entry is not a draft".to_string(),
            ));
        }
        let issue_key = draft
            .issue_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or_else(|| WorklogError::ValidationError("Draft has no issue_key".to_string()))?
            .to_string();
        if let Some(existing) = self
            .worklog_repository
            .find_by_provider_id(provider_worklog_id)
            .await?
        {
            if existing.id.as_deref() != Some(local_id) {
                return Err(WorklogError::ValidationError(format!(
                    "Provider worklog {provider_worklog_id} is already linked to local entry {}",
                    existing.id.as_deref().unwrap_or("<unknown>")
                )));
            }
        }
        let since = draft
            .started_at
            .with_timezone(&Utc)
            .checked_sub_days(Days::new(1))
            .ok_or_else(|| {
                WorklogError::ValidationError("Invalid draft started_at value".to_string())
            })?;

        let remote_entries = self
            .issue_tracker
            .get_worklogs_for_issue(&issue_key, since)
            .await?;
        let remote = remote_entries
            .into_iter()
            .find(|entry| entry.provider_worklog_id.as_deref() == Some(provider_worklog_id))
            .ok_or_else(|| {
                WorklogError::EntryNotFound(format!(
                    "Remote worklog {provider_worklog_id} not found"
                ))
            })?;

        let mut updated = draft;
        updated.provider_worklog_id = Some(provider_worklog_id.to_string());
        if let Some(remote_issue_key) = &remote.issue_key {
            updated.issue_key = Some(remote_issue_key.clone());
        }
        updated.started_at = remote.started_at;
        updated.stopped_at = remote.stopped_at.or(updated.stopped_at);
        updated.time_spent_seconds = remote.time_spent_seconds.or(updated.time_spent_seconds);
        updated.comment = remote.comment;
        updated.updated_at = remote.updated_at;

        self.worklog_repository.update(&updated).await?;
        info!("Linked draft {local_id} to remote worklog {provider_worklog_id}");
        Ok(updated)
    }

    /// Write-through edit of an existing synced mirror.
    ///
    /// Validates the entry locally before any remote call. When the issue key is
    /// unchanged, the remote worklog is updated in place (`PUT`). When the issue
    /// key changes, a new worklog is created on the new issue first (`POST`) and
    /// the old one is deleted afterwards; a failed old-worklog delete is reported
    /// as a warning instead of failing the edit, so the new worklog is never lost.
    /// Local-only fields (`tags`, `created_at`, `hidden_at`) are taken from the
    /// stored row, not the caller.
    ///
    /// # Errors
    /// Returns `EntryNotFound` when the visible entry is missing.
    /// Returns `ValidationError` when the stored row is not a mirror with an
    /// issue key and provider worklog ID, or when the entry has no issue key, is
    /// still active, or has a non-positive duration. Propagates repository and
    /// issue tracker errors, leaving the local row unchanged on failure.
    pub async fn edit_mirror(&self, entry: &WorklogEntry) -> WorklogResult<EditResult> {
        let _guard = self.lock_guard().await;
        let local_id = entry
            .id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| WorklogError::ValidationError("Entry has no id".to_string()))?;
        let stored = self
            .worklog_repository
            .find_by_id(local_id)
            .await?
            .ok_or_else(|| WorklogError::EntryNotFound(format!("Entry {local_id} not found")))?;

        let stored_issue_key = stored
            .issue_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or_else(|| WorklogError::ValidationError("Entry is not a mirror".to_string()))?
            .to_string();
        let stored_provider_id = stored
            .provider_worklog_id
            .as_deref()
            .filter(|id| !id.trim().is_empty())
            .ok_or_else(|| WorklogError::ValidationError("Entry is not a mirror".to_string()))?
            .to_string();

        let new_issue_key = entry
            .issue_key
            .as_deref()
            .filter(|key| !key.trim().is_empty())
            .ok_or_else(|| WorklogError::ValidationError("Entry has no issue_key".to_string()))?
            .to_string();
        if entry.stopped_at.is_none() {
            return Err(WorklogError::ValidationError(
                "Entry is still active".to_string(),
            ));
        }
        if entry.time_spent_seconds.is_none_or(|seconds| seconds <= 0) {
            return Err(WorklogError::ValidationError(
                "time_spent_seconds must be positive".to_string(),
            ));
        }

        let mut prepared = entry.clone();
        prepared.id = stored.id.clone();
        prepared.issue_key = Some(new_issue_key.clone());
        prepared.tags.clone_from(&stored.tags);
        prepared.created_at = stored.created_at;
        prepared.hidden_at = None;
        prepared.hidden_reason = None;

        if new_issue_key == stored_issue_key {
            prepared.provider_worklog_id = Some(stored_provider_id);
            self.issue_tracker.update_worklog(&prepared).await?;
            prepared.updated_at = Local::now();
            self.worklog_repository.update(&prepared).await?;
            info!("Updated mirror {local_id} in place");
            return Ok(EditResult {
                entry: prepared,
                warnings: Vec::new(),
            });
        }

        prepared.provider_worklog_id = None;
        let new_provider_id = self.issue_tracker.sync_worklog(&prepared).await?;
        prepared.provider_worklog_id = Some(new_provider_id);
        prepared.updated_at = Local::now();
        self.worklog_repository.update(&prepared).await?;

        let mut warnings = Vec::new();
        match self
            .issue_tracker
            .delete_worklog(&stored_issue_key, &stored_provider_id)
            .await
        {
            Ok(()) | Err(WorklogError::RemoteNotFound { .. }) => {}
            Err(error) => {
                let warning = format!(
                    "Old worklog {stored_provider_id} on {stored_issue_key} could not be deleted: {error}"
                );
                warn!("{warning}");
                warnings.push(warning);
            }
        }

        info!("Moved mirror {local_id} to issue {new_issue_key}");
        Ok(EditResult {
            entry: prepared,
            warnings,
        })
    }

    /// Delete a mirror locally or from Jira.
    ///
    /// `LocalHide` only sets the local hidden flag and never calls Jira. `Jira`
    /// deletes the remote worklog first, then hides the local row with the
    /// `remote_deleted` reason; a typed `RemoteNotFound` is reported as
    /// `already_gone` instead of an error.
    ///
    /// # Errors
    /// Returns `EntryNotFound` when the entry does not exist (including hidden
    /// rows). Returns `ValidationError` when `Jira` scope is requested for a row
    /// that is not a mirror with an issue key and provider worklog ID. Propagates
    /// repository errors and non-not-found tracker errors, leaving the local row
    /// unchanged on failure.
    pub async fn delete_mirror(&self, id: &str, scope: DeleteScope) -> WorklogResult<DeleteResult> {
        let _guard = self.lock_guard().await;
        let entry = self
            .worklog_repository
            .find_by_id_including_hidden(id)
            .await?
            .ok_or_else(|| WorklogError::EntryNotFound(format!("Entry {id} not found")))?;

        match scope {
            DeleteScope::LocalHide => {
                if !entry.is_remote_deleted() {
                    self.worklog_repository.hide(id).await?;
                }
                Ok(DeleteResult {
                    already_gone: false,
                })
            }
            DeleteScope::Jira => {
                let issue_key = entry
                    .issue_key
                    .as_deref()
                    .filter(|key| !key.trim().is_empty())
                    .ok_or_else(|| {
                        WorklogError::ValidationError("Entry is not a mirror".to_string())
                    })?;
                let provider_id = entry
                    .provider_worklog_id
                    .as_deref()
                    .filter(|id| !id.trim().is_empty())
                    .ok_or_else(|| {
                        WorklogError::ValidationError("Entry is not a mirror".to_string())
                    })?;

                match self
                    .issue_tracker
                    .delete_worklog(issue_key, provider_id)
                    .await
                {
                    Ok(()) => {
                        self.worklog_repository.mark_remote_deleted(id).await?;
                        Ok(DeleteResult {
                            already_gone: false,
                        })
                    }
                    Err(WorklogError::RemoteNotFound { .. }) => {
                        self.worklog_repository.mark_remote_deleted(id).await?;
                        Ok(DeleteResult { already_gone: true })
                    }
                    Err(error) => Err(error),
                }
            }
        }
    }

    /// Hide a visible worklog entry locally.
    ///
    /// Never calls the issue tracker.
    ///
    /// # Errors
    /// Returns `EntryNotFound` when no visible entry has the given ID, and
    /// propagates repository errors.
    pub async fn hide(&self, id: &str) -> WorklogResult<()> {
        let _guard = self.lock_guard().await;
        self.worklog_repository
            .find_by_id(id)
            .await?
            .ok_or_else(|| WorklogError::EntryNotFound(format!("Entry {id} not found")))?;
        self.worklog_repository.hide(id).await?;
        Ok(())
    }

    /// Restore a locally hidden worklog entry.
    ///
    /// Never calls the issue tracker.
    ///
    /// # Errors
    /// Returns `EntryNotFound` when no entry has the given ID, and propagates
    /// repository errors.
    pub async fn unhide(&self, id: &str) -> WorklogResult<()> {
        let _guard = self.lock_guard().await;
        let entry = self
            .worklog_repository
            .find_by_id_including_hidden(id)
            .await?
            .ok_or_else(|| WorklogError::EntryNotFound(format!("Entry {id} not found")))?;
        if entry.is_remote_deleted() {
            return Err(WorklogError::ValidationError(
                "Worklog was deleted from Jira and cannot be restored locally".to_string(),
            ));
        }
        self.worklog_repository.unhide(id).await?;
        Ok(())
    }

    async fn fetch_worklogs_for_drafts(
        &self,
        drafts: &[WorklogEntry],
        fetch_errors: &mut Vec<String>,
    ) -> WorklogResult<(Vec<RemoteWorklog>, HashSet<String>, HashSet<String>)> {
        let mut earliest_start_by_issue: BTreeMap<String, DateTime<Utc>> = BTreeMap::new();
        for draft in drafts {
            let Some(issue_key) = draft.issue_key.as_ref() else {
                continue;
            };
            let started_at = draft.started_at.with_timezone(&Utc);
            earliest_start_by_issue
                .entry(issue_key.clone())
                .and_modify(|earliest| {
                    if started_at < *earliest {
                        *earliest = started_at;
                    }
                })
                .or_insert(started_at);
        }

        let mut failed_issues = HashSet::new();
        let mut successful_issues = HashSet::new();
        let mut missing_issues = Vec::new();
        let mut remote_worklogs = Vec::new();
        for (issue_key, earliest_start) in earliest_start_by_issue {
            let since = earliest_start
                .checked_sub_days(Days::new(1))
                .ok_or_else(|| {
                    WorklogError::ValidationError("Invalid draft started_at value".to_string())
                })?;
            remote_worklogs.extend(
                self.fetch_issue_worklogs(
                    &issue_key,
                    since,
                    fetch_errors,
                    &mut failed_issues,
                    &mut successful_issues,
                    &mut missing_issues,
                )
                .await?,
            );
        }

        Ok((
            remote_worklogs,
            successful_issues,
            missing_issues.into_iter().collect(),
        ))
    }

    async fn fetch_remote_worklogs(
        &self,
        issue_keys: &BTreeSet<String>,
        since_utc: DateTime<Utc>,
        fetch_errors: &mut Vec<String>,
        failed_issues: &mut HashSet<String>,
        successful_issues: &mut HashSet<String>,
        missing_issues: &mut Vec<String>,
    ) -> WorklogResult<Vec<RemoteWorklog>> {
        let mut remote_worklogs = Vec::new();
        for issue_key in issue_keys {
            remote_worklogs.extend(
                self.fetch_issue_worklogs(
                    issue_key,
                    since_utc,
                    fetch_errors,
                    failed_issues,
                    successful_issues,
                    missing_issues,
                )
                .await?,
            );
        }

        info!("Fetched {} remote worklog(s)", remote_worklogs.len());
        Ok(remote_worklogs)
    }

    async fn fetch_issue_worklogs(
        &self,
        issue_key: &str,
        since_utc: DateTime<Utc>,
        fetch_errors: &mut Vec<String>,
        failed_issues: &mut HashSet<String>,
        successful_issues: &mut HashSet<String>,
        missing_issues: &mut Vec<String>,
    ) -> WorklogResult<Vec<RemoteWorklog>> {
        debug!("Fetching worklogs for issue: {issue_key}");
        let entries = match self
            .issue_tracker
            .get_worklogs_for_issue(issue_key, since_utc)
            .await
        {
            Ok(entries) => entries,
            Err(WorklogError::IssueNotFound(_)) => {
                info!(
                    "Issue {issue_key} does not exist in Jira; skipping it (local history preserved)"
                );
                missing_issues.push(issue_key.to_string());
                failed_issues.insert(issue_key.to_string());
                return Ok(Vec::new());
            }
            Err(error) => {
                warn!("Failed to fetch worklogs for {issue_key}: {error}");
                fetch_errors.push(format!("{issue_key}: {error}"));
                failed_issues.insert(issue_key.to_string());
                return Ok(Vec::new());
            }
        };

        let mut converted = Vec::with_capacity(entries.len());
        let mut conversion_error = None;
        for entry in entries {
            match convert_remote_entry(issue_key, entry) {
                Ok(remote) => converted.push(remote),
                Err(error) => {
                    conversion_error = Some(error);
                    break;
                }
            }
        }

        if let Some(error) = conversion_error {
            warn!("Failed to convert worklog for {issue_key}: {error}");
            fetch_errors.push(format!("{issue_key}: {error}"));
            failed_issues.insert(issue_key.to_string());
            return Ok(Vec::new());
        }

        debug!("Found {} worklog(s) for {issue_key}", converted.len());
        successful_issues.insert(issue_key.to_string());
        Ok(converted)
    }

    async fn apply_remote_worklogs(
        &self,
        remote_worklogs: &[RemoteWorklog],
    ) -> WorklogResult<(usize, usize)> {
        let mut added = 0;
        let mut updated = 0;

        for remote in remote_worklogs {
            match self
                .worklog_repository
                .find_by_provider_id(&remote.provider_worklog_id)
                .await?
            {
                None => {
                    let entry = remote.to_worklog_entry();
                    self.worklog_repository.add(&entry).await?;
                    added += 1;
                }
                Some(existing) if existing.is_hidden() => {
                    debug!(
                        "Keeping hidden local row for provider worklog {}",
                        remote.provider_worklog_id
                    );
                }
                Some(existing) => {
                    let candidate = merge_remote_fields(&existing, remote);
                    if candidate != existing {
                        self.worklog_repository.update(&candidate).await?;
                        updated += 1;
                    }
                }
            }
        }

        Ok((added, updated))
    }

    async fn hide_absent_mirrors(
        &self,
        local_entries: &[WorklogEntry],
        successful_issues: &HashSet<String>,
        failed_issues: &HashSet<String>,
        seen_provider_ids: &HashSet<&str>,
        since_utc: DateTime<Utc>,
    ) -> WorklogResult<usize> {
        let mut hidden_remote_removed = 0;

        for entry in local_entries {
            let Some(id) = removal_candidate_id(
                entry,
                local_entries,
                successful_issues,
                failed_issues,
                seen_provider_ids,
                since_utc,
            ) else {
                continue;
            };

            debug!(
                "Hiding mirror {id} for absent provider worklog {}",
                entry.provider_worklog_id.as_deref().unwrap_or("unknown")
            );
            self.worklog_repository.mark_remote_deleted(id).await?;
            hidden_remote_removed += 1;
        }

        Ok(hidden_remote_removed)
    }
}

/// Return the local row ID when `entry` is eligible for the authoritative
/// removal rule: a visible canonical mirror on a successfully fetched issue,
/// started at or after `since`, whose provider ID was not seen in the fetch.
fn removal_candidate_id<'a>(
    entry: &'a WorklogEntry,
    local_entries: &[WorklogEntry],
    successful_issues: &HashSet<String>,
    failed_issues: &HashSet<String>,
    seen_provider_ids: &HashSet<&str>,
    since_utc: DateTime<Utc>,
) -> Option<&'a str> {
    if !entry.is_mirror() || entry.is_hidden() {
        return None;
    }
    let (id, provider_id, issue_key) = (
        entry.id.as_deref()?,
        entry.provider_worklog_id.as_deref()?,
        entry.issue_key.as_deref()?,
    );
    if failed_issues.contains(issue_key) || !successful_issues.contains(issue_key) {
        return None;
    }
    if entry.started_at.with_timezone(&Utc) < since_utc {
        return None;
    }
    if seen_provider_ids.contains(provider_id) {
        return None;
    }
    let canonical = canonical_entry(local_entries, provider_id)?;
    (canonical.id.as_deref() == Some(id)).then_some(id)
}

fn draft_local_id(entry: &WorklogEntry) -> String {
    entry.id.clone().unwrap_or_else(|| "unknown".to_string())
}

fn classify_drafts(entries: Vec<WorklogEntry>) -> (Vec<WorklogEntry>, Vec<DraftSkip>) {
    let mut uploadable = Vec::new();
    let mut skipped = Vec::new();
    for entry in entries {
        if !entry.is_draft() || entry.is_hidden() {
            continue;
        }
        let local_id = draft_local_id(&entry);
        if entry.is_active() {
            skipped.push(DraftSkip {
                local_id,
                reason: DraftSkipReason::Active,
            });
        } else if entry
            .issue_key
            .as_deref()
            .is_none_or(|key| key.trim().is_empty())
        {
            skipped.push(DraftSkip {
                local_id,
                reason: DraftSkipReason::MissingIssueKey,
            });
        } else if entry.time_spent_seconds.is_none_or(|seconds| seconds <= 0) {
            skipped.push(DraftSkip {
                local_id,
                reason: DraftSkipReason::InvalidDuration,
            });
        } else {
            uploadable.push(entry);
        }
    }
    (uploadable, skipped)
}

/// Pick the canonical local row for a provider worklog ID.
///
/// Ordering matches `WorklogRepository::find_by_provider_id`: visible before
/// hidden, then newest `updated_at`, then lowest ID.
#[must_use]
fn canonical_entry<'a>(entries: &'a [WorklogEntry], provider_id: &str) -> Option<&'a WorklogEntry> {
    entries
        .iter()
        .filter(|entry| entry.provider_worklog_id.as_deref() == Some(provider_id))
        .min_by(|a, b| {
            a.is_hidden()
                .cmp(&b.is_hidden())
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.cmp(&b.id))
        })
}

fn convert_remote_entry(issue_key: &str, entry: WorklogEntry) -> Result<RemoteWorklog, String> {
    let provider_worklog_id = entry
        .provider_worklog_id
        .ok_or_else(|| format!("Remote worklog for {issue_key} has no provider_worklog_id"))?;
    let stopped_at = entry
        .stopped_at
        .ok_or_else(|| format!("Remote worklog {provider_worklog_id} has no stopped_at"))?;
    let time_spent_seconds = entry
        .time_spent_seconds
        .ok_or_else(|| format!("Remote worklog {provider_worklog_id} has no time_spent_seconds"))?;

    Ok(RemoteWorklog {
        provider_worklog_id,
        issue_key: entry.issue_key.unwrap_or_else(|| issue_key.to_string()),
        started_at: entry.started_at.with_timezone(&Utc),
        stopped_at: stopped_at.with_timezone(&Utc),
        time_spent_seconds,
        comment: entry.comment,
        updated_at: entry.updated_at.with_timezone(&Utc),
    })
}

fn merge_remote_fields(existing: &WorklogEntry, remote: &RemoteWorklog) -> WorklogEntry {
    let mut entry = existing.clone();
    entry.issue_key = Some(remote.issue_key.clone());
    entry.started_at = remote.started_at.with_timezone(&Local);
    entry.stopped_at = Some(remote.stopped_at.with_timezone(&Local));
    entry.time_spent_seconds = Some(remote.time_spent_seconds);
    entry.comment.clone_from(&remote.comment);
    entry.updated_at = remote.updated_at.with_timezone(&Local);
    entry
}

fn potential_matches_for_local(
    local_entries: &[WorklogEntry],
    remote_worklogs: &[RemoteWorklog],
) -> Vec<PotentialMatch> {
    let existing_provider_ids: HashSet<&str> = local_entries
        .iter()
        .filter_map(|entry| entry.provider_worklog_id.as_deref())
        .collect();
    let drafts: Vec<WorklogEntry> = local_entries
        .iter()
        .filter(|entry| entry.is_draft() && !entry.is_hidden())
        .cloned()
        .collect();
    let unmatched_remotes: Vec<RemoteWorklog> = remote_worklogs
        .iter()
        .filter(|remote| !existing_provider_ids.contains(remote.provider_worklog_id.as_str()))
        .cloned()
        .collect();
    find_potential_matches(&drafts, &unmatched_remotes)
}

/// Match local drafts against remote worklogs to surface likely duplicates.
///
/// A match requires the same issue key, a start time within 15 minutes, and a
/// duration within 600 seconds. Drafts are processed in ascending `id` order,
/// and each remote worklog is matched at most once. For each draft the best
/// remote is chosen by exact comment match, then smallest start difference,
/// then smallest duration difference, then ascending provider worklog ID.
#[must_use]
pub fn find_potential_matches(
    drafts: &[WorklogEntry],
    remotes: &[RemoteWorklog],
) -> Vec<PotentialMatch> {
    let max_start_diff = Duration::minutes(MAX_POTENTIAL_MATCH_START_DIFF_MINUTES);

    let mut sorted_drafts: Vec<&WorklogEntry> = drafts
        .iter()
        .filter(|draft| draft.is_draft() && !draft.is_hidden())
        .collect();
    sorted_drafts.sort_by(|a, b| a.id.cmp(&b.id));

    let mut used_remote_ids: HashSet<&str> = HashSet::new();
    let mut matches = Vec::new();

    for draft in sorted_drafts {
        let (Some(local_id), Some(issue_key), Some(local_duration)) = (
            draft.id.as_deref(),
            draft.issue_key.as_deref(),
            draft.time_spent_seconds,
        ) else {
            continue;
        };
        let draft_start = draft.started_at.with_timezone(&Utc);

        let best = remotes
            .iter()
            .filter(|remote| !used_remote_ids.contains(remote.provider_worklog_id.as_str()))
            .filter_map(|remote| {
                if remote.issue_key.as_str() != issue_key {
                    return None;
                }
                let start_diff = (draft_start - remote.started_at).abs();
                if start_diff > max_start_diff {
                    return None;
                }
                let duration_diff =
                    (i64::from(local_duration) - i64::from(remote.time_spent_seconds)).abs();
                if duration_diff > MAX_POTENTIAL_MATCH_DURATION_DIFF_SECONDS {
                    return None;
                }
                let comment_exact = draft.comment.as_deref() == remote.comment.as_deref();
                Some((remote, comment_exact, start_diff, duration_diff))
            })
            .min_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| a.2.cmp(&b.2))
                    .then_with(|| a.3.cmp(&b.3))
                    .then_with(|| a.0.provider_worklog_id.cmp(&b.0.provider_worklog_id))
            });

        if let Some((remote, _, start_diff, _)) = best {
            used_remote_ids.insert(remote.provider_worklog_id.as_str());
            matches.push(PotentialMatch {
                local_id: local_id.to_string(),
                provider_worklog_id: remote.provider_worklog_id.clone(),
                issue_key: remote.issue_key.clone(),
                started_at: remote.started_at,
                duration_secs: remote.time_spent_seconds,
                comment: remote.comment.clone(),
                start_diff_minutes: start_diff.num_minutes(),
            });
        }
    }

    matches
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Issue, RemoteWorklog, WorklogEntry};
    use crate::error::WorklogError;
    use crate::traits::{MockIssueRepository, MockIssueTrackerClient, MockWorklogRepository};
    use chrono::{DateTime, Duration, Local, TimeZone, Utc};
    use mockall::predicate::*;
    use std::collections::HashSet;
    use std::sync::Mutex as StdMutex;

    fn local_entry(
        id: &str,
        provider_worklog_id: Option<&str>,
        issue_key: Option<&str>,
        started_at: DateTime<Local>,
        duration_secs: i32,
    ) -> WorklogEntry {
        WorklogEntry {
            id: Some(id.to_string()),
            issue_key: issue_key.map(str::to_string),
            started_at,
            stopped_at: Some(started_at + Duration::seconds(i64::from(duration_secs))),
            time_spent_seconds: Some(duration_secs),
            comment: Some(format!("comment-{id}")),
            tags: Vec::new(),
            provider_worklog_id: provider_worklog_id.map(str::to_string),
            hidden_at: None,
            hidden_reason: None,
            created_at: started_at - Duration::hours(2),
            updated_at: started_at,
        }
    }

    fn hidden(mut entry: WorklogEntry) -> WorklogEntry {
        entry.hidden_at = Some(Local::now());
        entry
    }

    /// Build a remote `WorklogEntry` as returned by `get_worklogs_for_issue`.
    fn remote_entry(
        provider_id: &str,
        issue_key: &str,
        started_at: DateTime<Utc>,
        duration_secs: i32,
        comment: Option<&str>,
    ) -> WorklogEntry {
        let started_local = started_at.with_timezone(&Local);
        let stopped_local =
            (started_at + Duration::seconds(i64::from(duration_secs))).with_timezone(&Local);
        WorklogEntry {
            id: None,
            issue_key: Some(issue_key.to_string()),
            started_at: started_local,
            stopped_at: Some(stopped_local),
            time_spent_seconds: Some(duration_secs),
            comment: comment.map(str::to_string),
            tags: Vec::new(),
            provider_worklog_id: Some(provider_id.to_string()),
            hidden_at: None,
            hidden_reason: None,
            created_at: started_local,
            updated_at: started_local + Duration::minutes(5),
        }
    }

    fn remote_worklog(
        provider_id: &str,
        issue_key: &str,
        started_at: DateTime<Utc>,
        duration_secs: i32,
        comment: Option<&str>,
    ) -> RemoteWorklog {
        RemoteWorklog {
            provider_worklog_id: provider_id.to_string(),
            issue_key: issue_key.to_string(),
            started_at,
            stopped_at: started_at + Duration::seconds(i64::from(duration_secs)),
            time_spent_seconds: duration_secs,
            comment: comment.map(str::to_string),
            updated_at: started_at + Duration::minutes(5),
        }
    }

    fn create_sync_service_with_mocks<FW, FI, FT>(
        setup_worklog: FW,
        setup_issue: FI,
        setup_tracker: FT,
    ) -> SyncService
    where
        FW: FnOnce(&mut MockWorklogRepository),
        FI: FnOnce(&mut MockIssueRepository),
        FT: FnOnce(&mut MockIssueTrackerClient),
    {
        let mut mock_worklog_repo = MockWorklogRepository::new();
        setup_worklog(&mut mock_worklog_repo);

        let mut mock_issue_repo = MockIssueRepository::new();
        setup_issue(&mut mock_issue_repo);

        let mut mock_issue_tracker = MockIssueTrackerClient::new();
        setup_tracker(&mut mock_issue_tracker);

        SyncService::new(
            Arc::new(mock_worklog_repo),
            Arc::new(mock_issue_repo),
            Arc::new(mock_issue_tracker),
        )
    }

    #[test]
    fn new_constructs_service() {
        let _service = create_sync_service_with_mocks(|_| {}, |_| {}, |_| {});
    }

    #[tokio::test]
    async fn lock_guard_is_exclusive() {
        let service = create_sync_service_with_mocks(|_| {}, |_| {}, |_| {});
        {
            let _guard = service.lock_guard().await;
        }
        let _guard = service.lock_guard().await;
    }

    #[tokio::test]
    async fn shared_lock_serializes_worklog_service_writes() {
        let sync = create_sync_service_with_mocks(|_| {}, |_| {}, |_| {});
        let mut mock_repo = MockWorklogRepository::new();
        mock_repo
            .expect_hide()
            .with(eq("id-1"))
            .times(1)
            .returning(|_| Ok(()));
        let worklog = crate::services::WorklogService::new(
            Arc::new(mock_repo),
            Arc::new(MockIssueTrackerClient::new()),
        );

        let guard = sync.lock_guard().await;
        let mut handle = tokio::spawn(async move { worklog.delete("id-1").await });
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), &mut handle)
                .await
                .is_err(),
            "WorklogService write must wait for the shared SyncService lock"
        );
        drop(guard);
        handle.await.unwrap().unwrap();
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_refresh_adds_new_remote_mirrors() {
        let started = Utc::now() - Duration::days(1);
        let remote1 = remote_entry("p1", "PROJ-1", started, 3600, Some("one"));
        let remote1_clone = remote1.clone();
        let remote2 = remote_entry("p2", "PROJ-2", started + Duration::hours(1), 1800, None);
        let remote2_clone = remote2.clone();

        let added = Arc::new(StdMutex::new(Vec::new()));
        let added_capture = Arc::clone(&added);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_find_by_provider_id()
                    .with(eq("p2"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add().times(2).returning(move |entry| {
                    let mut guard = added_capture.lock().unwrap();
                    guard.push(entry.clone());
                    Ok(format!("local-{}", guard.len()))
                });
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(|| Ok(Vec::new()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![Issue::new("PROJ-2", "Recent")]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote1_clone.clone()]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-2"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote2_clone.clone()]));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.refresh(None).await.unwrap();

        assert_eq!(result.added, 2);
        assert_eq!(result.updated, 0);
        assert_eq!(result.hidden_remote_removed, 0);
        assert!(result.fetch_errors.is_empty());
        assert!(result.potential_matches.is_empty());

        let added_entries = added.lock().unwrap();
        assert_eq!(added_entries.len(), 2);
        assert!(added_entries
            .iter()
            .all(|entry| entry.hidden_at.is_none() && entry.tags.is_empty()));
        let provider_ids: HashSet<&str> = added_entries
            .iter()
            .filter_map(|entry| entry.provider_worklog_id.as_deref())
            .collect();
        assert_eq!(provider_ids, HashSet::from(["p1", "p2"]));
    }

    #[tokio::test]
    async fn test_refresh_all_uses_epoch_and_downloads_old_worklogs() {
        let started = Utc::now() - Duration::days(400);
        let remote = remote_entry("old-1", "PROJ-1", started, 3600, None);
        let remote_clone = remote.clone();
        let epoch = DateTime::<Utc>::from_timestamp(0, 0).unwrap();

        let service = create_sync_service_with_mocks(
            |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("old-1"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("local-1".into()));
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(|| Ok(Vec::new()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(epoch))
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote_clone.clone()]));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.refresh_all().await.unwrap();
        assert_eq!(result.added, 1);
        assert_eq!(result.updated, 0);
        assert_eq!(result.hidden_remote_removed, 0);
        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    async fn test_refresh_updates_visible_mirror_preserving_tags_and_id() {
        let started = Utc::now() - Duration::days(2);
        let mut existing = local_entry(
            "local-1",
            Some("p1"),
            Some("PROJ-1"),
            started.with_timezone(&Local) - Duration::hours(1),
            1800,
        );
        existing.tags = vec!["backend".to_string(), "api".to_string()];
        let existing_clone = existing.clone();
        let existing_for_all = existing.clone();

        let remote = remote_entry("p1", "PROJ-1", started, 3600, Some("updated comment"));
        let remote_clone = remote.clone();
        let remote_expected = remote;

        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(move |_| Ok(Some(existing_clone.clone())));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
                repo.expect_add().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(vec![existing_for_all.clone()]));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote_clone.clone()]));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.added, 0);
        assert_eq!(result.updated, 1);
        assert_eq!(result.hidden_remote_removed, 0);

        let updated_entries = updated.lock().unwrap();
        assert_eq!(updated_entries.len(), 1);
        let entry = &updated_entries[0];
        assert_eq!(entry.id, Some("local-1".to_string()));
        assert_eq!(entry.tags, vec!["backend".to_string(), "api".to_string()]);
        assert_eq!(entry.created_at, existing.created_at);
        assert_eq!(entry.hidden_at, None);
        assert_eq!(entry.provider_worklog_id, Some("p1".to_string()));
        assert_eq!(entry.issue_key, Some("PROJ-1".to_string()));
        assert_eq!(entry.started_at, remote_expected.started_at);
        assert_eq!(entry.stopped_at, remote_expected.stopped_at);
        assert_eq!(entry.time_spent_seconds, Some(3600));
        assert_eq!(entry.comment, Some("updated comment".to_string()));
        assert_eq!(entry.updated_at, remote_expected.updated_at);
    }

    #[tokio::test]
    async fn test_refresh_preserves_hidden_rows_and_never_unhides() {
        let started = Utc::now() - Duration::days(1);
        let matched_hidden = hidden(local_entry(
            "hidden-1",
            Some("p1"),
            Some("PROJ-1"),
            started.with_timezone(&Local),
            3600,
        ));
        let absent_hidden = hidden(local_entry(
            "hidden-2",
            Some("p2"),
            Some("PROJ-1"),
            started.with_timezone(&Local),
            3600,
        ));
        let matched_clone = matched_hidden.clone();
        let all_local = vec![matched_hidden, absent_hidden];
        let remote = remote_entry("p1", "PROJ-1", started, 3600, Some("changed"));

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(move |_| Ok(Some(matched_clone.clone())));
                repo.expect_update().times(0);
                repo.expect_unhide().times(0);
                repo.expect_hide().times(0);
                repo.expect_add().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
            },
        );

        let result = service.refresh(None).await.unwrap();

        assert_eq!(result.added, 0);
        assert_eq!(result.updated, 0);
        assert_eq!(result.hidden_remote_removed, 0);
    }

    #[tokio::test]
    async fn test_refresh_hides_absent_mirror_only_within_authoritative_window() {
        let now = Local::now();
        let inside = local_entry(
            "inside-id",
            Some("p-inside"),
            Some("PROJ-1"),
            now - Duration::days(5),
            3600,
        );
        let outside = local_entry(
            "outside-id",
            Some("p-outside"),
            Some("PROJ-1"),
            now - Duration::days(40),
            3600,
        );
        let failed_issue_entry = local_entry(
            "failed-id",
            Some("p-failed"),
            Some("PROJ-2"),
            now - Duration::days(5),
            3600,
        );
        // A present worklog keeps the fetch non-empty so the all-empty guard
        // does not mask the authoritative removal rule under test.
        let present = remote_entry(
            "p-present",
            "PROJ-1",
            Utc::now() - Duration::days(1),
            3600,
            None,
        );
        let all_local = vec![inside, outside, failed_issue_entry];

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p-present"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_update().times(0);
                repo.expect_mark_remote_deleted()
                    .with(eq("inside-id"))
                    .times(1)
                    .returning(|_| Ok(()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string(), "PROJ-2".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![present.clone()]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-2"), always())
                    .times(1)
                    .returning(|_, _| Err(WorklogError::IssueTrackerError("boom".to_string())));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.hidden_remote_removed, 1);
        assert_eq!(result.fetch_errors.len(), 1);
        assert!(result.fetch_errors[0].contains("PROJ-2"));
    }

    #[tokio::test]
    async fn test_refresh_missing_issue_is_reported_separately_and_preserves_mirror() {
        let now = Local::now();
        let mirror = local_entry("old-id", Some("p-old"), Some("TIME-299"), now, 3600);
        let local_rows = vec![mirror];

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id().times(0);
                repo.expect_add().times(0);
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(local_rows.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["TIME-299".to_string()]));
            },
            |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("TIME-299"), always())
                    .times(1)
                    .returning(|_, _| Err(WorklogError::IssueNotFound("TIME-299".to_string())));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();
        assert_eq!(result.missing_issues, vec!["TIME-299".to_string()]);
        assert!(result.fetch_errors.is_empty());
        assert_eq!(result.hidden_remote_removed, 0);
        assert_eq!(result.added, 0);
        assert_eq!(result.updated, 0);
    }

    #[tokio::test]
    async fn test_refresh_boundary_entry_at_since_is_eligible_for_hiding() {
        let since = Local.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let since_utc = since.with_timezone(&Utc);
        let at_since = local_entry("at-since", Some("p-at"), Some("PROJ-1"), since, 3600);
        let before_since = local_entry(
            "before-since",
            Some("p-before"),
            Some("PROJ-1"),
            since - Duration::seconds(1),
            3600,
        );
        let all_local = vec![at_since, before_since];
        let present = remote_entry("p-present", "PROJ-1", since_utc, 3600, None);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p-present"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
                repo.expect_mark_remote_deleted()
                    .with(eq("at-since"))
                    .times(1)
                    .returning(|_| Ok(()));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_update().times(0);
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(since_utc))
                    .times(1)
                    .returning(move |_, _| Ok(vec![present.clone()]));
            },
        );

        let result = service.refresh_since(since).await.unwrap();

        assert_eq!(result.hidden_remote_removed, 1);
    }

    #[tokio::test]
    async fn test_refresh_empty_or_partial_ok_response_does_not_hide_outside_rule() {
        let now = Local::now();
        let inside = local_entry(
            "empty-inside",
            Some("p-inside"),
            Some("PROJ-1"),
            now - Duration::days(3),
            3600,
        );
        let outside = local_entry(
            "empty-outside",
            Some("p-outside"),
            Some("PROJ-1"),
            now - Duration::days(31),
            3600,
        );
        let failed = local_entry(
            "failed-all",
            Some("p-failed"),
            Some("PROJ-2"),
            now - Duration::days(3),
            3600,
        );
        let mut draft = local_entry(
            "draft-inside",
            None,
            Some("PROJ-1"),
            now - Duration::days(3),
            3600,
        );
        draft.tags = vec!["draft".to_string()];
        let all_local = vec![inside, outside, failed, draft];
        let present = remote_entry(
            "p-present",
            "PROJ-1",
            Utc::now() - Duration::days(1),
            3600,
            None,
        );

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p-present"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
                repo.expect_mark_remote_deleted()
                    .with(eq("empty-inside"))
                    .times(1)
                    .returning(|_| Ok(()));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_update().times(0);
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string(), "PROJ-2".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![present.clone()]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-2"), always())
                    .times(1)
                    .returning(|_, _| Err(WorklogError::IssueTrackerError("network".to_string())));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.hidden_remote_removed, 1);
        assert_eq!(result.fetch_errors.len(), 1);
        assert!(result.fetch_errors[0].contains("PROJ-2"));
    }

    #[tokio::test]
    async fn test_refresh_all_empty_fetch_skips_removal_and_records_error() {
        let now = Local::now();
        let inside = local_entry(
            "mirror-inside",
            Some("p-inside"),
            Some("PROJ-1"),
            now - Duration::days(3),
            3600,
        );
        let all_local = vec![inside];

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id().times(0);
                repo.expect_add().times(0);
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(|_, _| Ok(vec![]));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.hidden_remote_removed, 0);
        assert_eq!(result.fetch_errors.len(), 1);
        assert!(result.fetch_errors[0].contains("skipping removal"));
        assert!(result.fetch_errors[0].contains("token/account/permission"));
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_refresh_identical_remote_does_not_update() {
        let started = Utc::now() - Duration::days(1);
        let remote = remote_worklog("p1", "PROJ-1", started, 3600, Some("same"));
        let existing = remote.to_worklog_entry();
        let existing = WorklogEntry {
            id: Some("local-1".to_string()),
            created_at: Local::now(),
            tags: vec!["tag".to_string()],
            ..existing
        };
        let existing_clone = existing.clone();
        let existing_for_all = existing.clone();
        let remote_for_tracker = remote.to_worklog_entry();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(move |_| Ok(Some(existing_clone.clone())));
                repo.expect_update().times(0);
                repo.expect_add().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(vec![existing_for_all.clone()]));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote_for_tracker.clone()]));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.added, 0);
        assert_eq!(result.updated, 0);
        assert_eq!(result.hidden_remote_removed, 0);
        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_refresh_records_discovery_failure_in_fetch_errors() {
        let started = Utc::now() - Duration::days(1);
        let remote = remote_entry("p1", "PROJ-1", started, 3600, None);
        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(|| Ok(vec![]));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| {
                        Err(WorklogError::IssueTrackerError(
                            "discovery down".to_string(),
                        ))
                    });
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
            },
        );

        let result = service.refresh(None).await.unwrap();

        assert_eq!(result.added, 1);
        assert!(!result.fetch_errors.is_empty());
        assert!(result
            .fetch_errors
            .iter()
            .any(|error| error.contains("discovery down")));
    }

    #[tokio::test]
    async fn test_refresh_conversion_failure_marks_issue_failed_and_skips_entries() {
        let now = Local::now();
        let started = Utc::now() - Duration::days(1);
        let valid = remote_entry("p-good", "PROJ-1", started, 3600, Some("valid"));
        let mut missing_stopped = remote_entry("p-bad-stop", "PROJ-1", started, 3600, None);
        missing_stopped.stopped_at = None;
        let mut missing_duration = remote_entry("p-bad-dur", "PROJ-2", started, 3600, None);
        missing_duration.time_spent_seconds = None;
        let remote3 = remote_entry("p3", "PROJ-3", started, 3600, Some("ok"));

        let local_failed_1 = local_entry(
            "local-failed-1",
            Some("p-absent-1"),
            Some("PROJ-1"),
            now - Duration::days(2),
            3600,
        );
        let local_failed_2 = local_entry(
            "local-failed-2",
            Some("p-absent-2"),
            Some("PROJ-2"),
            now - Duration::days(2),
            3600,
        );
        let all_local = vec![local_failed_1, local_failed_2];

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p3"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_hide().times(0);
                repo.expect_update().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| {
                        Ok(vec![
                            "PROJ-1".to_string(),
                            "PROJ-2".to_string(),
                            "PROJ-3".to_string(),
                        ])
                    });
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![valid.clone(), missing_stopped.clone()]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-2"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![missing_duration.clone()]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-3"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote3.clone()]));
            },
        );

        let result = service.refresh(Some(30)).await.unwrap();

        assert_eq!(result.added, 1);
        assert_eq!(result.hidden_remote_removed, 0);
        assert_eq!(result.fetch_errors.len(), 2);
        assert!(result
            .fetch_errors
            .iter()
            .any(|error| error.contains("PROJ-1")));
        assert!(result
            .fetch_errors
            .iter()
            .any(|error| error.contains("PROJ-2")));
        assert!(!result
            .fetch_errors
            .iter()
            .any(|error| error.contains("PROJ-3")));
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_refresh_never_mutates_remote() {
        let started = Utc::now() - Duration::days(1);
        let remote = remote_entry("p1", "PROJ-1", started, 3600, None);
        let existing = local_entry(
            "local-1",
            Some("p1"),
            Some("PROJ-1"),
            started.with_timezone(&Local),
            3600,
        );

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p1"))
                    .times(1)
                    .returning(move |_| Ok(Some(existing.clone())));
                repo.expect_update().times(1).returning(|_| Ok(()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(|| Ok(vec![]));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.refresh(None).await.unwrap();

        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    async fn test_refresh_reports_potential_matches_for_drafts() {
        let started = Utc::now() - Duration::days(2);
        let started_local = started.with_timezone(&Local);
        let mut draft = local_entry("draft-1", None, Some("PROJ-1"), started_local, 3600);
        draft.comment = Some("work".to_string());
        draft.created_at = started_local - Duration::hours(2);
        draft.updated_at = started_local;

        let existing_hidden = hidden(local_entry(
            "mirror-existing",
            Some("p-existing"),
            Some("PROJ-1"),
            started_local,
            3600,
        ));
        let hidden_draft = hidden(local_entry(
            "hidden-draft",
            None,
            Some("PROJ-1"),
            started_local,
            3600,
        ));
        let all_local = vec![draft.clone(), existing_hidden.clone(), hidden_draft];

        let remote_existing = remote_entry("p-existing", "PROJ-1", started, 3600, Some("work"));
        let remote_new = remote_entry(
            "p-new",
            "PROJ-1",
            started + Duration::minutes(5),
            3540,
            Some("work-ish"),
        );
        let remote_new_clone = remote_new.clone();
        let expected_started = remote_new.started_at.with_timezone(&Utc);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_provider_id()
                    .with(eq("p-existing"))
                    .times(1)
                    .returning(move |_| Ok(Some(existing_hidden.clone())));
                repo.expect_find_by_provider_id()
                    .with(eq("p-new"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_add()
                    .times(1)
                    .returning(|_| Ok("new-id".to_string()));
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
            },
            |repo| {
                repo.expect_find_keys_with_worklogs()
                    .times(1)
                    .returning(|| Ok(vec!["PROJ-1".to_string()]));
            },
            move |tracker| {
                tracker
                    .expect_get_recently_worked_issues()
                    .times(1)
                    .returning(|| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), always())
                    .times(1)
                    .returning(move |_, _| {
                        Ok(vec![remote_existing.clone(), remote_new_clone.clone()])
                    });
            },
        );

        let result = service.refresh(None).await.unwrap();

        assert_eq!(result.added, 1);
        assert_eq!(result.updated, 0);
        assert_eq!(result.potential_matches.len(), 1);
        let potential = &result.potential_matches[0];
        assert_eq!(potential.local_id, "draft-1");
        assert_eq!(potential.provider_worklog_id, "p-new");
        assert_eq!(potential.issue_key, "PROJ-1");
        assert_eq!(potential.started_at, expected_started);
        assert_eq!(potential.duration_secs, 3540);
        assert_eq!(potential.comment, Some("work-ish".to_string()));
        assert_eq!(potential.start_diff_minutes, 5);
    }

    #[tokio::test]
    async fn test_refresh_rejects_non_positive_days_back() {
        let service = create_sync_service_with_mocks(|_| {}, |_| {}, |_| {});
        for days in [Some(0), Some(-1)] {
            let error = service.refresh(days).await.unwrap_err();
            assert!(
                error.is_validation_error(),
                "expected validation error for {days:?}, got {error}"
            );
        }
    }

    #[test]
    fn test_find_potential_matches_is_deterministic() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut draft_a = local_entry("a", None, Some("PROJ-1"), base.with_timezone(&Local), 3600);
        draft_a.comment = Some("target".to_string());
        let mut draft_b = local_entry(
            "b",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local) + Duration::minutes(1),
            3600,
        );
        draft_b.comment = Some("other-draft".to_string());

        let r_other = remote_worklog("r-1", "PROJ-1", base, 3600, Some("different"));
        let r_exact = remote_worklog(
            "r-2",
            "PROJ-1",
            base - Duration::minutes(4),
            3600,
            Some("target"),
        );

        let matches = find_potential_matches(
            &[draft_b.clone(), draft_a.clone()],
            &[r_exact.clone(), r_other.clone()],
        );

        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].local_id, "a");
        assert_eq!(matches[0].provider_worklog_id, "r-2");
        assert_eq!(matches[0].start_diff_minutes, 4);
        assert_eq!(matches[1].local_id, "b");
        assert_eq!(matches[1].provider_worklog_id, "r-1");

        let again = find_potential_matches(&[draft_a, draft_b], &[r_other, r_exact]);
        assert_eq!(matches, again);
    }

    #[test]
    fn test_find_potential_matches_tie_breaks() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut draft = local_entry("d", None, Some("PROJ-1"), base.with_timezone(&Local), 3600);
        draft.comment = Some("draft".to_string());

        let r_b = remote_worklog(
            "r-b",
            "PROJ-1",
            base + Duration::minutes(5),
            3700,
            Some("x"),
        );
        let r_a = remote_worklog(
            "r-a",
            "PROJ-1",
            base + Duration::minutes(5),
            3700,
            Some("y"),
        );
        let matches = find_potential_matches(&[draft.clone()], &[r_b, r_a]);
        assert_eq!(matches[0].provider_worklog_id, "r-a");

        let r_far = remote_worklog(
            "r-a",
            "PROJ-1",
            base + Duration::minutes(5),
            3600,
            Some("a"),
        );
        let r_near = remote_worklog(
            "r-z",
            "PROJ-1",
            base + Duration::minutes(2),
            4200,
            Some("z"),
        );
        let matches = find_potential_matches(&[draft.clone()], &[r_far, r_near]);
        assert_eq!(matches[0].provider_worklog_id, "r-z");
        assert_eq!(matches[0].start_diff_minutes, 2);

        let r_more = remote_worklog(
            "r-a",
            "PROJ-1",
            base + Duration::minutes(2),
            4000,
            Some("a"),
        );
        let r_less = remote_worklog(
            "r-b",
            "PROJ-1",
            base + Duration::minutes(2),
            3610,
            Some("b"),
        );
        let matches = find_potential_matches(&[draft], &[r_more, r_less]);
        assert_eq!(matches[0].provider_worklog_id, "r-b");
    }

    #[test]
    fn test_find_potential_matches_respects_tolerances_and_uses_each_remote_once() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut draft_1 = local_entry("d1", None, Some("PROJ-1"), base.with_timezone(&Local), 3600);
        draft_1.comment = Some("same".to_string());
        let mut draft_2 = local_entry("d2", None, Some("PROJ-1"), base.with_timezone(&Local), 3600);
        draft_2.comment = Some("same".to_string());

        let exact_start = remote_worklog(
            "r-at-15",
            "PROJ-1",
            base + Duration::minutes(15),
            4200,
            Some("same"),
        );
        let too_far = remote_worklog(
            "r-too-far",
            "PROJ-1",
            base + Duration::minutes(15) + Duration::seconds(1),
            3600,
            Some("same"),
        );
        let too_long = remote_worklog("r-too-long", "PROJ-1", base, 4201, Some("same"));
        let other_issue = remote_worklog("r-other-issue", "PROJ-2", base, 3600, Some("same"));

        let matches = find_potential_matches(
            &[draft_1.clone()],
            &[too_far, too_long, other_issue, exact_start],
        );
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].provider_worklog_id, "r-at-15");

        let only_one = remote_worklog("r-only", "PROJ-1", base, 3600, Some("same"));
        let matches = find_potential_matches(&[draft_2, draft_1], &[only_one]);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].local_id, "d1");
        assert_eq!(matches[0].provider_worklog_id, "r-only");
    }

    #[test]
    #[allow(clippy::assert_is_empty)]
    fn test_find_potential_matches_ignores_non_draft_or_hidden_entries() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut mirror = local_entry(
            "mirror",
            Some("p-local"),
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        mirror.comment = Some("c".to_string());
        let mut hidden_draft = hidden(local_entry(
            "hidden-draft",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        ));
        hidden_draft.comment = Some("c".to_string());
        let remote = remote_worklog("r1", "PROJ-1", base, 3600, Some("c"));

        let matches = find_potential_matches(&[mirror, hidden_draft], &[remote]);
        assert!(matches.is_empty());
    }

    #[test]
    fn test_canonical_entry_orders_visible_newest_lowest_id() {
        let base = Local.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut visible_old = local_entry("v-old", Some("p"), Some("PROJ-1"), base, 3600);
        visible_old.updated_at = base;
        let mut visible_new = local_entry("v-new", Some("p"), Some("PROJ-1"), base, 3600);
        visible_new.updated_at = base + Duration::hours(1);
        let mut hidden_new = hidden(local_entry("h-new", Some("p"), Some("PROJ-1"), base, 3600));
        hidden_new.updated_at = base + Duration::hours(2);

        let entries = vec![visible_old, hidden_new, visible_new];
        let canonical = canonical_entry(&entries, "p").unwrap();
        assert_eq!(canonical.id, Some("v-new".to_string()));

        let mut tie_b = local_entry("b", Some("q"), Some("PROJ-1"), base, 3600);
        tie_b.updated_at = base;
        let mut tie_a = local_entry("a", Some("q"), Some("PROJ-1"), base, 3600);
        tie_a.updated_at = base;
        let entries = vec![tie_b, tie_a];
        assert_eq!(
            canonical_entry(&entries, "q").unwrap().id,
            Some("a".to_string())
        );
        assert!(canonical_entry(&entries, "missing").is_none());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_uploads_valid_drafts_only() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);

        let mut active = local_entry("active", None, Some("PROJ-1"), start, 3600);
        active.stopped_at = None;
        active.time_spent_seconds = None;
        let no_issue = local_entry("no-issue", None, None, start, 3600);
        let mut zero_duration = local_entry("zero-duration", None, Some("PROJ-1"), start, 0);
        zero_duration.time_spent_seconds = Some(0);
        let mut none_duration = local_entry("none-duration", None, Some("PROJ-1"), start, 3600);
        none_duration.time_spent_seconds = None;
        let mirror = local_entry("mirror", Some("p-local"), Some("PROJ-1"), start, 3600);
        let mut valid = local_entry("valid-1", None, Some("PROJ-1"), start, 3600);
        valid.tags = vec!["tag-a".to_string()];

        let visible = vec![
            active,
            no_issue,
            zero_duration,
            none_duration,
            mirror,
            valid.clone(),
        ];
        let expected_since = base - Duration::days(1);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(visible.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(|_, _| Ok(vec![]));
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-uploaded".to_string()));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let before = Local::now();
        let result = service.push_drafts(&[]).await.unwrap();
        let after = Local::now();

        assert_eq!(result.uploaded, 1);
        assert!(result.potential_matches.is_empty());
        assert!(result.upload_errors.is_empty());
        assert!(result.fetch_errors.is_empty());
        assert_eq!(
            result.skipped,
            vec![
                DraftSkip {
                    local_id: "active".to_string(),
                    reason: DraftSkipReason::Active,
                },
                DraftSkip {
                    local_id: "no-issue".to_string(),
                    reason: DraftSkipReason::MissingIssueKey,
                },
                DraftSkip {
                    local_id: "zero-duration".to_string(),
                    reason: DraftSkipReason::InvalidDuration,
                },
                DraftSkip {
                    local_id: "none-duration".to_string(),
                    reason: DraftSkipReason::InvalidDuration,
                },
            ]
        );

        let updated_entries = updated.lock().unwrap();
        assert_eq!(updated_entries.len(), 1);
        let entry = &updated_entries[0];
        assert_eq!(entry.id, Some("valid-1".to_string()));
        assert_eq!(entry.provider_worklog_id, Some("p-uploaded".to_string()));
        assert_eq!(entry.issue_key, Some("PROJ-1".to_string()));
        assert_eq!(entry.started_at, valid.started_at);
        assert_eq!(entry.stopped_at, valid.stopped_at);
        assert_eq!(entry.time_spent_seconds, valid.time_spent_seconds);
        assert_eq!(entry.comment, valid.comment);
        assert_eq!(entry.tags, vec!["tag-a".to_string()]);
        assert_eq!(entry.created_at, valid.created_at);
        assert_eq!(entry.hidden_at, None);
        assert!(entry.updated_at >= before && entry.updated_at <= after);
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty, clippy::too_many_lines)]
    async fn test_push_drafts_skips_potential_match_unless_forced() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        draft.comment = Some("work".to_string());
        let remote = remote_entry(
            "p-match",
            "PROJ-1",
            base + Duration::minutes(5),
            3540,
            Some("work"),
        );
        let expected_since = base - Duration::days(1);

        let first_rows = vec![draft.clone()];
        let first_all = vec![draft.clone()];
        let first_remote = vec![remote.clone()];
        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(first_rows.clone()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(first_all.clone()));
                repo.expect_update().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(first_remote.clone()));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&[]).await.unwrap();

        assert_eq!(result.uploaded, 0);
        assert_eq!(
            result.skipped,
            vec![DraftSkip {
                local_id: "draft-1".to_string(),
                reason: DraftSkipReason::PotentialMatch,
            }]
        );
        assert_eq!(
            result.potential_matches,
            vec![PotentialMatch {
                local_id: "draft-1".to_string(),
                provider_worklog_id: "p-match".to_string(),
                issue_key: "PROJ-1".to_string(),
                started_at: base + Duration::minutes(5),
                duration_secs: 3540,
                comment: Some("work".to_string()),
                start_diff_minutes: 5,
            }]
        );
        assert!(result.upload_errors.is_empty());
        assert!(result.fetch_errors.is_empty());

        let second_rows = vec![draft.clone()];
        let second_all = vec![draft];
        let second_remote = vec![remote];
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);
        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(second_rows.clone()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(second_all.clone()));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(second_remote.clone()));
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-uploaded".to_string()));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&["draft-1".to_string()]).await.unwrap();

        assert_eq!(result.uploaded, 1);
        assert!(result.skipped.is_empty());
        assert!(result.potential_matches.is_empty());
        assert!(result.upload_errors.is_empty());
        assert_eq!(
            updated.lock().unwrap()[0].provider_worklog_id,
            Some("p-uploaded".to_string())
        );
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_forced_draft_does_not_starve_non_forced_match() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let forced = local_entry("d1-forced", None, Some("PROJ-1"), start, 3600);
        let non_forced = local_entry("d2-matched", None, Some("PROJ-1"), start, 3600);
        let remote = remote_entry("p-match", "PROJ-1", base, 3600, Some("work"));
        let rows = vec![forced.clone(), non_forced.clone()];
        let all_local = vec![forced.clone(), non_forced.clone()];
        let expected_since = base - Duration::days(1);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-uploaded".to_string()));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service
            .push_drafts(&["d1-forced".to_string()])
            .await
            .unwrap();

        assert_eq!(result.uploaded, 1);
        assert_eq!(
            result.skipped,
            vec![DraftSkip {
                local_id: "d2-matched".to_string(),
                reason: DraftSkipReason::PotentialMatch,
            }]
        );
        assert_eq!(result.potential_matches.len(), 1);
        assert_eq!(result.potential_matches[0].local_id, "d2-matched");
        let updated = updated.lock().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].id.as_deref(), Some("d1-forced"));
        assert_eq!(
            updated[0].provider_worklog_id.as_deref(),
            Some("p-uploaded")
        );
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_skips_drafts_on_fetch_failure() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        let rows = vec![draft];
        let expected_since = base - Duration::days(1);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(|_, _| {
                        Err(WorklogError::IssueTrackerError("fetch down".to_string()))
                    });
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&["draft-1".to_string()]).await.unwrap();

        assert_eq!(result.uploaded, 0);
        assert_eq!(
            result.skipped,
            vec![DraftSkip {
                local_id: "draft-1".to_string(),
                reason: DraftSkipReason::FetchFailed,
            }]
        );
        assert_eq!(result.fetch_errors.len(), 1);
        assert!(result.fetch_errors[0].contains("PROJ-1"));
        assert!(result.fetch_errors[0].contains("fetch down"));
        assert!(result.upload_errors.is_empty());
        assert!(result.potential_matches.is_empty());
    }

    #[tokio::test]
    async fn test_push_drafts_missing_issue_skipped_with_issue_not_found() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft = local_entry(
            "draft-1",
            None,
            Some("TIME-299"),
            base.with_timezone(&Local),
            3600,
        );
        let rows = vec![draft];
        let expected_since = base - Duration::days(1);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("TIME-299"), eq(expected_since))
                    .times(1)
                    .returning(|_, _| Err(WorklogError::IssueNotFound("TIME-299".to_string())));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&["draft-1".to_string()]).await.unwrap();
        assert_eq!(result.uploaded, 0);
        assert_eq!(
            result.skipped,
            vec![DraftSkip {
                local_id: "draft-1".to_string(),
                reason: DraftSkipReason::IssueNotFound,
            }]
        );
        assert!(result.fetch_errors.is_empty());
        assert!(result.upload_errors.is_empty());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_upload_failure_leaves_draft_unchanged() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        let rows = vec![draft];
        let expected_since = base - Duration::days(1);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(|_, _| Ok(vec![]));
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Err(WorklogError::IssueTrackerError("upload boom".to_string())));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&[]).await.unwrap();

        assert_eq!(result.uploaded, 0);
        assert!(result.skipped.is_empty());
        assert_eq!(result.upload_errors.len(), 1);
        assert!(result.upload_errors[0].contains("draft-1"));
        assert!(result.upload_errors[0].contains("upload boom"));
        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_ignores_hidden_drafts() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let hidden_draft = hidden(local_entry(
            "hidden-draft",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        ));
        let rows = vec![hidden_draft];

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_get_worklogs_for_issue().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&[]).await.unwrap();

        assert_eq!(result.uploaded, 0);
        assert!(result.skipped.is_empty());
        assert!(result.potential_matches.is_empty());
        assert!(result.upload_errors.is_empty());
        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_fetches_each_issue_once_from_earliest_draft() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let d1 = local_entry("d1", None, Some("PROJ-1"), base.with_timezone(&Local), 3600);
        let d2 = local_entry(
            "d2",
            None,
            Some("PROJ-1"),
            (base + Duration::hours(2)).with_timezone(&Local),
            3600,
        );
        let d3 = local_entry(
            "d3",
            None,
            Some("PROJ-2"),
            (base + Duration::hours(1)).with_timezone(&Local),
            3600,
        );
        let rows = vec![d1, d2, d3];
        let proj1_since = base - Duration::days(1);
        let proj2_since = base + Duration::hours(1) - Duration::days(1);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden().times(0);
                repo.expect_update().times(3).returning(|_| Ok(()));
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(proj1_since))
                    .times(1)
                    .returning(|_, _| Ok(vec![]));
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-2"), eq(proj2_since))
                    .times(1)
                    .returning(|_, _| Ok(vec![]));
                tracker
                    .expect_sync_worklog()
                    .times(3)
                    .returning(|entry| Ok(format!("p-{}", entry.id.clone().unwrap_or_default())));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&[]).await.unwrap();

        assert_eq!(result.uploaded, 3);
        assert!(result.skipped.is_empty());
        assert!(result.upload_errors.is_empty());
        assert!(result.fetch_errors.is_empty());
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_push_drafts_excludes_existing_provider_ids_from_potential_matching() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let mut draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        draft.comment = Some("work".to_string());
        let hidden_mirror = hidden(local_entry(
            "mirror-hidden",
            Some("p-existing"),
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        ));
        let remote = remote_entry(
            "p-existing",
            "PROJ-1",
            base + Duration::minutes(5),
            3600,
            Some("work"),
        );
        let rows = vec![draft.clone()];
        let all_local = vec![draft, hidden_mirror];
        let expected_since = base - Duration::days(1);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_all()
                    .times(1)
                    .returning(move || Ok(rows.clone()));
                repo.expect_find_all_including_hidden()
                    .times(1)
                    .returning(move || Ok(all_local.clone()));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-uploaded".to_string()));
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service.push_drafts(&[]).await.unwrap();

        assert_eq!(result.uploaded, 1);
        assert!(result.skipped.is_empty());
        assert!(result.potential_matches.is_empty());
        assert_eq!(
            updated.lock().unwrap()[0].provider_worklog_id,
            Some("p-uploaded".to_string())
        );
    }

    #[tokio::test]
    async fn test_link_draft_updates_in_place_keeping_id_and_tags() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft_start = base - Duration::minutes(10);
        let mut draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            draft_start.with_timezone(&Local),
            1800,
        );
        draft.comment = Some("local comment".to_string());
        draft.tags = vec!["backend".to_string(), "api".to_string()];
        let draft_for_lookup = draft.clone();

        let remote_start = base;
        let remote = remote_entry("p-1", "PROJ-1", remote_start, 5400, Some("remote comment"));
        let remote_expected = remote.clone();
        let other_remote = remote_entry("p-other", "PROJ-1", remote_start, 1800, Some("other"));
        let expected_since = draft_start - Duration::days(1);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("draft-1"))
                    .times(1)
                    .returning(move |_| Ok(Some(draft_for_lookup.clone())));
                repo.expect_find_by_provider_id()
                    .with(eq("p-1"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(vec![other_remote.clone(), remote.clone()]));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let linked = service.link_draft("draft-1", "p-1").await.unwrap();

        assert_eq!(linked.id, Some("draft-1".to_string()));
        assert_eq!(linked.tags, vec!["backend".to_string(), "api".to_string()]);
        assert_eq!(linked.created_at, draft.created_at);
        assert_eq!(linked.hidden_at, None);
        assert_eq!(linked.provider_worklog_id, Some("p-1".to_string()));
        assert_eq!(linked.issue_key, Some("PROJ-1".to_string()));
        assert_eq!(linked.started_at, remote_expected.started_at);
        assert_eq!(linked.stopped_at, remote_expected.stopped_at);
        assert_eq!(linked.time_spent_seconds, Some(5400));
        assert_eq!(linked.comment, Some("remote comment".to_string()));
        assert_eq!(linked.updated_at, remote_expected.updated_at);
        let updated_entries = updated.lock().unwrap();
        assert_eq!(updated_entries.len(), 1);
        assert_eq!(updated_entries[0], linked);
    }

    #[tokio::test]
    async fn test_link_draft_rejects_non_draft_or_missing_issue() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let mirror = local_entry("mirror", Some("p-existing"), Some("PROJ-1"), start, 3600);
        let no_issue = local_entry("no-issue", None, None, start, 3600);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .times(3)
                    .returning(move |id| match id {
                        "missing" => Ok(None),
                        "mirror" => Ok(Some(mirror.clone())),
                        "no-issue" => Ok(Some(no_issue.clone())),
                        other => panic!("unexpected id: {other}"),
                    });
                repo.expect_find_by_provider_id().times(0);
                repo.expect_update().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_get_worklogs_for_issue().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let missing = service.link_draft("missing", "p-1").await.unwrap_err();
        assert!(missing.is_validation_error());

        let non_draft = service.link_draft("mirror", "p-1").await.unwrap_err();
        match non_draft {
            WorklogError::ValidationError(message) => {
                assert_eq!(message, "Entry is not a draft");
            }
            other => panic!("expected ValidationError, got {other}"),
        }

        let no_issue_error = service.link_draft("no-issue", "p-1").await.unwrap_err();
        assert!(no_issue_error.is_validation_error());
    }

    #[tokio::test]
    async fn test_link_draft_remote_not_found_errors() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        let remote = remote_entry("p-other", "PROJ-1", base, 3600, None);
        let expected_since = base - Duration::days(1);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("draft-1"))
                    .times(1)
                    .returning(move |_| Ok(Some(draft.clone())));
                repo.expect_find_by_provider_id()
                    .with(eq("p-missing"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_update().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_get_worklogs_for_issue()
                    .with(eq("PROJ-1"), eq(expected_since))
                    .times(1)
                    .returning(move |_, _| Ok(vec![remote.clone()]));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service
            .link_draft("draft-1", "p-missing")
            .await
            .unwrap_err();
        match error {
            WorklogError::EntryNotFound(message) => {
                assert_eq!(message, "Remote worklog p-missing not found");
            }
            other => panic!("expected EntryNotFound, got {other}"),
        }
    }

    #[tokio::test]
    async fn test_link_draft_rejects_provider_id_already_linked_elsewhere() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let draft = local_entry(
            "draft-1",
            None,
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );
        let other = local_entry(
            "other-local",
            Some("p-1"),
            Some("PROJ-1"),
            base.with_timezone(&Local),
            3600,
        );

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("draft-1"))
                    .times(1)
                    .returning(move |_| Ok(Some(draft.clone())));
                repo.expect_find_by_provider_id()
                    .with(eq("p-1"))
                    .times(1)
                    .returning(move |_| Ok(Some(other.clone())));
                repo.expect_update().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_get_worklogs_for_issue().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service.link_draft("draft-1", "p-1").await.unwrap_err();
        match error {
            WorklogError::ValidationError(message) => {
                assert!(message.contains("p-1"));
                assert!(message.contains("other-local"));
            }
            other => panic!("expected ValidationError, got {other}"),
        }
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_edit_mirror_put_in_place_success() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let mut stored = local_entry("m1", Some("p-1"), Some("PROJ-1"), start, 3600);
        stored.tags = vec!["backend".to_string()];
        let stored_for_lookup = stored.clone();

        let mut edited = stored.clone();
        edited.started_at = start + Duration::hours(1);
        edited.stopped_at = Some(start + Duration::hours(2));
        edited.time_spent_seconds = Some(3600);
        edited.comment = Some("new comment".to_string());
        edited.tags = vec!["caller-tag".to_string()];
        edited.created_at = start + Duration::days(5);
        edited.hidden_at = Some(start);
        edited.provider_worklog_id = None;

        let sent = Arc::new(StdMutex::new(Vec::new()));
        let sent_capture = Arc::clone(&sent);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
                repo.expect_hide().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_update_worklog()
                    .times(1)
                    .returning(move |entry| {
                        sent_capture.lock().unwrap().push(entry.clone());
                        Ok(())
                    });
                tracker.expect_sync_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let before = Local::now();
        let result = service.edit_mirror(&edited).await.unwrap();
        let after = Local::now();

        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 1);
        let sent_entry = &sent[0];
        assert_eq!(sent_entry.id, Some("m1".to_string()));
        assert_eq!(sent_entry.provider_worklog_id, Some("p-1".to_string()));
        assert_eq!(sent_entry.issue_key, Some("PROJ-1".to_string()));
        assert_eq!(sent_entry.started_at, edited.started_at);
        assert_eq!(sent_entry.stopped_at, edited.stopped_at);
        assert_eq!(sent_entry.time_spent_seconds, Some(3600));
        assert_eq!(sent_entry.comment, Some("new comment".to_string()));
        assert_eq!(sent_entry.tags, vec!["backend".to_string()]);
        assert_eq!(sent_entry.created_at, stored.created_at);
        assert_eq!(sent_entry.hidden_at, None);

        assert!(result.warnings.is_empty());
        assert_eq!(result.entry.id, Some("m1".to_string()));
        assert_eq!(result.entry.provider_worklog_id, Some("p-1".to_string()));
        assert_eq!(result.entry.issue_key, Some("PROJ-1".to_string()));
        assert_eq!(result.entry.started_at, edited.started_at);
        assert_eq!(result.entry.stopped_at, edited.stopped_at);
        assert_eq!(result.entry.time_spent_seconds, Some(3600));
        assert_eq!(result.entry.comment, Some("new comment".to_string()));
        assert_eq!(result.entry.tags, vec!["backend".to_string()]);
        assert_eq!(result.entry.created_at, stored.created_at);
        assert_eq!(result.entry.hidden_at, None);
        assert!(result.entry.updated_at >= before && result.entry.updated_at <= after);

        let updated = updated.lock().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0], result.entry);
    }

    #[tokio::test]
    async fn test_edit_mirror_validation_happens_before_any_http() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-1"), Some("PROJ-1"), start, 3600);
        let valid = stored.clone();

        let mut active = valid.clone();
        active.stopped_at = None;
        active.time_spent_seconds = None;
        let mut zero_duration = valid.clone();
        zero_duration.time_spent_seconds = Some(0);
        let mut negative_duration = valid.clone();
        negative_duration.time_spent_seconds = Some(-60);
        let mut missing_issue = valid.clone();
        missing_issue.issue_key = None;
        let mut blank_issue = valid.clone();
        blank_issue.issue_key = Some("   ".to_string());

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(5)
                    .returning(move |_| Ok(Some(stored.clone())));
                repo.expect_update().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_update_worklog().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        for invalid in [
            active,
            zero_duration,
            negative_duration,
            missing_issue,
            blank_issue,
        ] {
            let error = service.edit_mirror(&invalid).await.unwrap_err();
            assert!(
                error.is_validation_error(),
                "expected validation error, got {error}"
            );
        }
    }

    #[tokio::test]
    async fn test_edit_mirror_requires_visible_mirror() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let draft = local_entry("draft", None, Some("PROJ-1"), start, 3600);
        let no_issue = local_entry("no-issue", Some("p-1"), None, start, 3600);
        let edited = local_entry("m1", Some("p-1"), Some("PROJ-1"), start, 3600);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .times(3)
                    .returning(move |id| match id {
                        "missing" => Ok(None),
                        "draft" => Ok(Some(draft.clone())),
                        "no-issue" => Ok(Some(no_issue.clone())),
                        other => panic!("unexpected id: {other}"),
                    });
                repo.expect_update().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_update_worklog().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let mut missing = edited.clone();
        missing.id = Some("missing".to_string());
        let error = service.edit_mirror(&missing).await.unwrap_err();
        assert!(matches!(error, WorklogError::EntryNotFound(_)));

        let mut draft_edit = edited.clone();
        draft_edit.id = Some("draft".to_string());
        let error = service.edit_mirror(&draft_edit).await.unwrap_err();
        assert!(error.is_validation_error());

        let mut no_issue_edit = edited;
        no_issue_edit.id = Some("no-issue".to_string());
        let error = service.edit_mirror(&no_issue_edit).await.unwrap_err();
        assert!(error.is_validation_error());
    }

    #[tokio::test]
    async fn test_edit_mirror_put_failure_leaves_local_unchanged() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-1"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();
        let mut edited = stored;
        edited.comment = Some("changed".to_string());

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_update_worklog()
                    .times(1)
                    .returning(|_| Err(WorklogError::IssueTrackerError("put boom".to_string())));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service.edit_mirror(&edited).await.unwrap_err();
        match error {
            WorklogError::IssueTrackerError(message) => {
                assert!(message.contains("put boom"));
            }
            other => panic!("expected IssueTrackerError, got {other}"),
        }
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_edit_mirror_issue_change_creates_first_then_deletes_old() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let mut stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        stored.tags = vec!["backend".to_string()];
        let stored_for_lookup = stored.clone();
        let stored_created_at = stored.created_at;

        let mut edited = stored;
        edited.issue_key = Some("PROJ-2".to_string());
        edited.comment = Some("moved".to_string());

        let order = Arc::new(StdMutex::new(Vec::new()));
        let create_order = Arc::clone(&order);
        let delete_order = Arc::clone(&order);
        let created = Arc::new(StdMutex::new(Vec::new()));
        let created_capture = Arc::clone(&created);
        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
                repo.expect_hide().times(0);
            },
            |_| {},
            move |tracker| {
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(move |entry| {
                        created_capture.lock().unwrap().push(entry.clone());
                        create_order.lock().unwrap().push("create".to_string());
                        Ok("p-new".to_string())
                    });
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(move |_, _| {
                        delete_order.lock().unwrap().push("delete".to_string());
                        Ok(())
                    });
                tracker.expect_update_worklog().times(0);
            },
        );

        let before = Local::now();
        let result = service.edit_mirror(&edited).await.unwrap();
        let after = Local::now();

        let order = order.lock().unwrap();
        assert_eq!(*order, vec!["create".to_string(), "delete".to_string()]);
        let created = created.lock().unwrap();
        assert_eq!(created.len(), 1);
        assert_eq!(created[0].id, Some("m1".to_string()));
        assert_eq!(created[0].provider_worklog_id, None);
        assert_eq!(created[0].issue_key, Some("PROJ-2".to_string()));
        assert_eq!(created[0].tags, vec!["backend".to_string()]);
        assert_eq!(created[0].created_at, stored_created_at);
        assert_eq!(created[0].hidden_at, None);

        assert!(result.warnings.is_empty());
        assert_eq!(result.entry.issue_key, Some("PROJ-2".to_string()));
        assert_eq!(result.entry.provider_worklog_id, Some("p-new".to_string()));
        assert_eq!(result.entry.tags, vec!["backend".to_string()]);
        assert_eq!(result.entry.created_at, stored_created_at);
        assert!(result.entry.updated_at >= before && result.entry.updated_at <= after);

        let updated = updated.lock().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0], result.entry);
    }

    #[tokio::test]
    async fn test_edit_mirror_issue_change_delete_failure_keeps_new_and_warns() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();
        let mut edited = stored;
        edited.issue_key = Some("PROJ-2".to_string());

        let updated = Arc::new(StdMutex::new(Vec::new()));
        let updated_capture = Arc::clone(&updated);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(1).returning(move |entry| {
                    updated_capture.lock().unwrap().push(entry.clone());
                    Ok(())
                });
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-new".to_string()));
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(|_, _| {
                        Err(WorklogError::IssueTrackerError("delete boom".to_string()))
                    });
                tracker.expect_update_worklog().times(0);
            },
        );

        let result = service.edit_mirror(&edited).await.unwrap();

        assert_eq!(
            result.warnings,
            vec![
                "Old worklog p-old on PROJ-1 could not be deleted: Issue tracker error: delete boom"
                    .to_string()
            ]
        );
        assert_eq!(result.entry.provider_worklog_id, Some("p-new".to_string()));
        assert_eq!(result.entry.issue_key, Some("PROJ-2".to_string()));
        let updated = updated.lock().unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0], result.entry);
    }

    #[tokio::test]
    #[allow(clippy::assert_is_empty)]
    async fn test_edit_mirror_issue_change_delete_not_found_is_success() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();
        let mut edited = stored;
        edited.issue_key = Some("PROJ-2".to_string());

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(1).returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Ok("p-new".to_string()));
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(|_, _| {
                        Err(WorklogError::RemoteNotFound {
                            issue_key: "PROJ-1".to_string(),
                            worklog_id: "p-old".to_string(),
                        })
                    });
                tracker.expect_update_worklog().times(0);
            },
        );

        let result = service.edit_mirror(&edited).await.unwrap();

        assert!(result.warnings.is_empty());
        assert_eq!(result.entry.provider_worklog_id, Some("p-new".to_string()));
        assert_eq!(result.entry.issue_key, Some("PROJ-2".to_string()));
    }

    #[tokio::test]
    async fn test_edit_mirror_issue_change_create_failure_leaves_old_intact() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();
        let mut edited = stored;
        edited.issue_key = Some("PROJ-2".to_string());

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_update().times(0);
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_sync_worklog()
                    .times(1)
                    .returning(|_| Err(WorklogError::IssueTrackerError("create boom".to_string())));
                tracker.expect_delete_worklog().times(0);
                tracker.expect_update_worklog().times(0);
            },
        );

        let error = service.edit_mirror(&edited).await.unwrap_err();
        match error {
            WorklogError::IssueTrackerError(message) => {
                assert!(message.contains("create boom"));
            }
            other => panic!("expected IssueTrackerError, got {other}"),
        }
    }

    #[tokio::test]
    async fn test_delete_mirror_local_hide_never_calls_jira() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_hide()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
            },
        );

        let result = service
            .delete_mirror("m1", DeleteScope::LocalHide)
            .await
            .unwrap();

        assert_eq!(
            result,
            crate::domain::DeleteResult {
                already_gone: false
            }
        );
    }

    #[tokio::test]
    async fn test_delete_mirror_local_hide_already_hidden_is_idempotent() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = hidden(local_entry(
            "m1",
            Some("p-old"),
            Some("PROJ-1"),
            start,
            3600,
        ));
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_hide()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let result = service
            .delete_mirror("m1", DeleteScope::LocalHide)
            .await
            .unwrap();

        assert_eq!(
            result,
            crate::domain::DeleteResult {
                already_gone: false
            }
        );
    }

    #[tokio::test]
    async fn test_delete_mirror_jira_success_hides_local() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_mark_remote_deleted()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(|_, _| Ok(()));
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
            },
        );

        let result = service
            .delete_mirror("m1", DeleteScope::Jira)
            .await
            .unwrap();

        assert_eq!(
            result,
            crate::domain::DeleteResult {
                already_gone: false
            }
        );
    }

    #[tokio::test]
    async fn test_delete_mirror_jira_not_found_hides_and_reports_already_gone() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_mark_remote_deleted()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(|_, _| {
                        Err(WorklogError::RemoteNotFound {
                            issue_key: "PROJ-1".to_string(),
                            worklog_id: "p-old".to_string(),
                        })
                    });
            },
        );

        let result = service
            .delete_mirror("m1", DeleteScope::Jira)
            .await
            .unwrap();

        assert_eq!(result, crate::domain::DeleteResult { already_gone: true });
    }

    #[tokio::test]
    async fn test_delete_mirror_other_error_leaves_local_visible() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker
                    .expect_delete_worklog()
                    .with(eq("PROJ-1"), eq("p-old"))
                    .times(1)
                    .returning(|_, _| {
                        Err(WorklogError::IssueTrackerError(
                            "PROJ-404 not found".to_string(),
                        ))
                    });
            },
        );

        let error = service
            .delete_mirror("m1", DeleteScope::Jira)
            .await
            .unwrap_err();

        match error {
            WorklogError::IssueTrackerError(message) => {
                assert!(message.contains("PROJ-404"));
            }
            other => panic!("expected IssueTrackerError, got {other}"),
        }
    }

    #[tokio::test]
    async fn test_delete_mirror_rejects_draft_for_jira_scope() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let draft = local_entry("draft-1", None, Some("PROJ-1"), start, 3600);
        let no_issue = local_entry("no-issue", Some("p-old"), None, start, 3600);

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .times(2)
                    .returning(move |id| match id {
                        "draft-1" => Ok(Some(draft.clone())),
                        "no-issue" => Ok(Some(no_issue.clone())),
                        other => panic!("unexpected id: {other}"),
                    });
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service
            .delete_mirror("draft-1", DeleteScope::Jira)
            .await
            .unwrap_err();
        match error {
            WorklogError::ValidationError(message) => {
                assert_eq!(message, "Entry is not a mirror");
            }
            other => panic!("expected ValidationError, got {other}"),
        }

        let error = service
            .delete_mirror("no-issue", DeleteScope::Jira)
            .await
            .unwrap_err();
        assert!(error.is_validation_error());
    }

    #[tokio::test]
    async fn test_delete_mirror_missing_entry_returns_not_found() {
        let service = create_sync_service_with_mocks(
            |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("missing"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service
            .delete_mirror("missing", DeleteScope::LocalHide)
            .await
            .unwrap_err();
        assert!(matches!(error, WorklogError::EntryNotFound(_)));
    }

    #[tokio::test]
    async fn test_hide_visible_entry_calls_repository_hide() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = local_entry("m1", Some("p-old"), Some("PROJ-1"), start, 3600);
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_hide()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
            },
        );

        service.hide("m1").await.unwrap();
    }

    #[tokio::test]
    async fn test_hide_missing_or_hidden_entry_returns_not_found() {
        let service = create_sync_service_with_mocks(
            |repo| {
                repo.expect_find_by_id()
                    .with(eq("hidden"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_hide().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service.hide("hidden").await.unwrap_err();
        assert!(matches!(error, WorklogError::EntryNotFound(_)));
    }

    #[tokio::test]
    async fn test_unhide_entry_calls_repository_unhide_without_jira() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let stored = hidden(local_entry(
            "m1",
            Some("p-old"),
            Some("PROJ-1"),
            start,
            3600,
        ));
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_unhide()
                    .with(eq("m1"))
                    .times(1)
                    .returning(|_| Ok(()));
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
                tracker.expect_sync_worklog().times(0);
                tracker.expect_update_worklog().times(0);
            },
        );

        service.unhide("m1").await.unwrap();
    }

    #[tokio::test]
    async fn test_unhide_missing_entry_returns_not_found() {
        let service = create_sync_service_with_mocks(
            |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("missing"))
                    .times(1)
                    .returning(|_| Ok(None));
                repo.expect_unhide().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service.unhide("missing").await.unwrap_err();
        assert!(matches!(error, WorklogError::EntryNotFound(_)));
    }

    #[tokio::test]
    async fn test_unhide_rejects_remote_deleted_entry() {
        let base = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        let start = base.with_timezone(&Local);
        let mut stored = hidden(local_entry(
            "m1",
            Some("p-old"),
            Some("PROJ-1"),
            start,
            3600,
        ));
        stored.mark_remote_deleted(Local::now());
        let stored_for_lookup = stored.clone();

        let service = create_sync_service_with_mocks(
            move |repo| {
                repo.expect_find_by_id_including_hidden()
                    .with(eq("m1"))
                    .times(1)
                    .returning(move |_| Ok(Some(stored_for_lookup.clone())));
                repo.expect_unhide().times(0);
            },
            |_| {},
            |tracker| {
                tracker.expect_delete_worklog().times(0);
            },
        );

        let error = service.unhide("m1").await.unwrap_err();
        assert!(matches!(error, WorklogError::ValidationError(_)));
    }
}

//! Sync command - refreshes Jira worklogs and uploads local drafts.
//!
//! Sync is additive: it refreshes local mirrors from Jira (read-only with
//! respect to Jira) and uploads local drafts. It never deletes Jira worklogs.

use chrono::{DateTime, Local};
use log::info;
use worklog_core::{DraftSkipReason, PotentialMatch, PushResult, RefreshResult, WorklogError};

use crate::services::Services;

pub struct SyncOptions {
    pub started: Option<DateTime<Local>>,
}

/// Lines to print for one sync run.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandOutput {
    pub stdout: Vec<String>,
    pub stderr: Vec<String>,
}

/// True when the refresh or draft upload reported any error.
#[must_use]
pub(crate) fn has_errors(refresh: &RefreshResult, push: &PushResult) -> bool {
    !refresh.fetch_errors.is_empty()
        || !push.fetch_errors.is_empty()
        || !push.upload_errors.is_empty()
}

#[must_use]
pub(crate) fn days_back_between(started: DateTime<Local>, now: DateTime<Local>) -> i64 {
    // Round up to whole days so the requested start instant is never dropped
    // from the refresh window; always at least one day.
    let seconds = now.signed_duration_since(started).num_seconds();
    if seconds <= 0 {
        1
    } else {
        (seconds - 1) / 86_400 + 1
    }
}

#[must_use]
pub(crate) fn days_back_from_started(started: Option<DateTime<Local>>) -> Option<i64> {
    started.map(|start| days_back_between(start, Local::now()))
}

fn skip_reason_label(reason: DraftSkipReason) -> &'static str {
    match reason {
        DraftSkipReason::Active => "active",
        DraftSkipReason::MissingIssueKey => "missing issue key",
        DraftSkipReason::InvalidDuration => "invalid duration",
        DraftSkipReason::PotentialMatch => "potential match",
        DraftSkipReason::FetchFailed => "fetch failed",
        DraftSkipReason::IssueNotFound => "issue not found in Jira",
    }
}

fn format_potential_match(potential: &PotentialMatch) -> String {
    format!(
        "Potential match: draft {} -> Jira worklog {} on {} (start diff {}m, duration {}s)",
        potential.local_id,
        potential.provider_worklog_id,
        potential.issue_key,
        potential.start_diff_minutes,
        potential.duration_secs
    )
}

#[must_use]
pub(crate) fn format_output(refresh: &RefreshResult, push: &PushResult) -> CommandOutput {
    let mut stdout = vec![format!(
        "Refresh: {} added, {} updated, {} hidden",
        refresh.added, refresh.updated, refresh.hidden_remote_removed
    )];
    for potential in &refresh.potential_matches {
        stdout.push(format_potential_match(potential));
    }
    stdout.push(format!(
        "Push drafts: {} uploaded, {} skipped",
        push.uploaded,
        push.skipped.len()
    ));
    for skip in &push.skipped {
        stdout.push(format!(
            "Skipped draft {}: {}",
            skip.local_id,
            skip_reason_label(skip.reason)
        ));
    }
    for potential in &push.potential_matches {
        stdout.push(format_potential_match(potential));
    }

    let clean = !has_errors(refresh, push)
        && refresh.added == 0
        && refresh.updated == 0
        && refresh.hidden_remote_removed == 0
        && refresh.potential_matches.is_empty()
        && push.uploaded == 0
        && push.skipped.is_empty()
        && push.potential_matches.is_empty();
    if clean {
        stdout.push("Everything is in sync".to_string());
    }

    let mut stderr = Vec::new();
    for error in &refresh.fetch_errors {
        stderr.push(format!("Fetch error: {error}"));
    }
    for error in &push.fetch_errors {
        stderr.push(format!("Fetch error: {error}"));
    }
    for error in &push.upload_errors {
        stderr.push(format!("Upload error: {error}"));
    }

    CommandOutput { stdout, stderr }
}

/// Execute the sync command: refresh from Jira, then upload local drafts.
///
/// # Errors
/// Propagates service errors and returns `WorklogError::Other` when any
/// fetch or upload errors were reported (after printing them to stderr), so
/// the process exits non-zero.
pub async fn execute(services: &Services, options: SyncOptions) -> Result<(), WorklogError> {
    let days_back = days_back_from_started(options.started);

    info!("Starting Jira refresh and draft upload");
    let refresh = services.sync.refresh(days_back).await?;
    let push = services.sync.push_drafts(&[]).await?;

    let output = format_output(&refresh, &push);
    for line in &output.stdout {
        println!("{line}");
    }
    for line in &output.stderr {
        eprintln!("{line}");
    }

    if has_errors(&refresh, &push) {
        return Err(WorklogError::Other(
            "sync completed with errors".to_string(),
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::assert_is_empty)]
    use super::*;
    use chrono::{TimeZone, Utc};
    use worklog_core::{DraftSkip, DraftSkipReason, PotentialMatch, PushResult, RefreshResult};

    fn sample_potential() -> PotentialMatch {
        PotentialMatch {
            local_id: "local-1".to_string(),
            provider_worklog_id: "remote-1".to_string(),
            issue_key: "PROJ-1".to_string(),
            started_at: Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap(),
            duration_secs: 3600,
            comment: Some("work".to_string()),
            start_diff_minutes: 5,
        }
    }

    #[test]
    fn has_errors_is_false_when_results_are_clean() {
        assert!(!has_errors(
            &RefreshResult::default(),
            &PushResult::default()
        ));
    }

    #[test]
    fn has_errors_detects_refresh_fetch_errors() {
        let refresh = RefreshResult {
            fetch_errors: vec!["PROJ-1: boom".to_string()],
            ..RefreshResult::default()
        };
        assert!(has_errors(&refresh, &PushResult::default()));
    }

    #[test]
    fn has_errors_detects_push_fetch_errors() {
        let push = PushResult {
            fetch_errors: vec!["PROJ-2: fetch down".to_string()],
            ..PushResult::default()
        };
        assert!(has_errors(&RefreshResult::default(), &push));
    }

    #[test]
    fn has_errors_detects_upload_errors() {
        let push = PushResult {
            upload_errors: vec!["draft-1: rejected".to_string()],
            ..PushResult::default()
        };
        assert!(has_errors(&RefreshResult::default(), &push));
    }

    #[test]
    fn format_output_reports_counts_without_in_sync_claim() {
        let refresh = RefreshResult {
            added: 2,
            updated: 1,
            hidden_remote_removed: 3,
            ..RefreshResult::default()
        };
        let push = PushResult {
            uploaded: 4,
            ..PushResult::default()
        };
        let output = format_output(&refresh, &push);
        assert!(output.stdout[0].contains("2 added"));
        assert!(output.stdout[0].contains("1 updated"));
        assert!(output.stdout[0].contains("3 hidden"));
        assert!(output.stdout.iter().any(|line| line.contains("4 uploaded")));
        assert!(!output
            .stdout
            .iter()
            .any(|line| line.contains("Everything is in sync")));
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn format_output_reports_everything_in_sync_when_clean_and_empty() {
        let output = format_output(&RefreshResult::default(), &PushResult::default());
        assert!(output
            .stdout
            .iter()
            .any(|line| line == "Everything is in sync"));
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn format_output_lists_skips_and_potential_matches() {
        let refresh = RefreshResult {
            potential_matches: vec![sample_potential()],
            ..RefreshResult::default()
        };
        let push = PushResult {
            skipped: vec![
                DraftSkip {
                    local_id: "draft-a".to_string(),
                    reason: DraftSkipReason::Active,
                },
                DraftSkip {
                    local_id: "draft-b".to_string(),
                    reason: DraftSkipReason::PotentialMatch,
                },
            ],
            potential_matches: vec![sample_potential()],
            ..PushResult::default()
        };
        let output = format_output(&refresh, &push);
        assert!(output
            .stdout
            .iter()
            .any(|line| line.contains("Skipped draft draft-a: active")));
        assert!(output
            .stdout
            .iter()
            .any(|line| line.contains("Skipped draft draft-b: potential match")));
        assert!(output.stdout.iter().any(|line| line.contains("local-1")
            && line.contains("remote-1")
            && line.contains("PROJ-1")));
        assert!(output.stderr.is_empty());
    }

    #[test]
    fn format_output_writes_errors_to_stderr_and_never_claims_in_sync() {
        let refresh = RefreshResult {
            fetch_errors: vec!["PROJ-1: fetch boom".to_string()],
            ..RefreshResult::default()
        };
        let push = PushResult {
            fetch_errors: vec!["PROJ-2: fetch boom".to_string()],
            upload_errors: vec!["draft-1: upload boom".to_string()],
            ..PushResult::default()
        };
        let output = format_output(&refresh, &push);
        assert!(!output
            .stdout
            .iter()
            .any(|line| line.contains("Everything is in sync")));
        assert!(output
            .stderr
            .iter()
            .any(|line| line.contains("PROJ-1: fetch boom")));
        assert!(output
            .stderr
            .iter()
            .any(|line| line.contains("PROJ-2: fetch boom")));
        assert!(output
            .stderr
            .iter()
            .any(|line| line.contains("draft-1: upload boom")));
        assert_eq!(output.stderr.len(), 3);
    }

    #[test]
    fn days_back_between_rounds_up_to_whole_days_and_at_least_one() {
        let now = Local.with_ymd_and_hms(2026, 12, 19, 12, 0, 0).unwrap();
        let ten_days_ago = Local.with_ymd_and_hms(2026, 12, 9, 12, 0, 0).unwrap();
        assert_eq!(days_back_between(ten_days_ago, now), 10);
        assert_eq!(days_back_between(now, now), 1);
        let future = now + chrono::Duration::days(2);
        assert_eq!(days_back_between(future, now), 1);

        // 23h59m59s still needs 1 day; 24h00m01s needs 2 days.
        let almost_one_day = now - chrono::Duration::days(1) + chrono::Duration::seconds(1);
        assert_eq!(days_back_between(almost_one_day, now), 1);
        let one_day_one_second = now - chrono::Duration::days(1) - chrono::Duration::seconds(1);
        assert_eq!(days_back_between(one_day_one_second, now), 2);
        let slightly_over_two_days = now - chrono::Duration::days(2) - chrono::Duration::seconds(1);
        assert_eq!(days_back_between(slightly_over_two_days, now), 3);
    }
}

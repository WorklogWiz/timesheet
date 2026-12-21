//! Delete command - deletes worklogs from both local DB and Jira
//!
//! With `--local-only` the entry is only hidden locally; Jira is never touched.

use log::info;
use worklog_core::{DeleteScope, WorklogError};

use crate::services::Services;

pub struct DeleteOptions {
    pub issue_key: String,
    pub worklog_id: String,
    pub local_only: bool,
}

/// Execute delete command - deletes the worklog from Jira and hides it locally,
/// or only hides it locally when `--local-only` is given.
pub async fn execute(services: &Services, options: DeleteOptions) -> Result<(), WorklogError> {
    // Find the local entry by provider_worklog_id
    let worklogs = services.worklog.find_by_issue(&options.issue_key).await?;

    let entry = worklogs
        .iter()
        .find(|w| {
            w.provider_worklog_id
                .as_ref()
                .is_some_and(|id| id == &options.worklog_id)
        })
        .ok_or_else(|| {
            WorklogError::EntryNotFound(format!(
                "Worklog {} not found locally for issue {}",
                options.worklog_id, options.issue_key
            ))
        })?;

    let local_id = entry
        .id
        .as_ref()
        .ok_or_else(|| WorklogError::EntryNotFound("Worklog has no local ID".to_string()))?;

    if options.local_only {
        services.worklog.delete(local_id).await?;
        info!(
            "Hid worklog {} locally (not deleted from Jira)",
            options.worklog_id
        );
        return Ok(());
    }

    let result = services
        .sync
        .delete_mirror(local_id, DeleteScope::Jira)
        .await?;
    if result.already_gone {
        eprintln!(
            "Warning: worklog {} was already gone from Jira; removed locally",
            options.worklog_id
        );
    }
    info!(
        "Deleted worklog {} from both local DB and Jira",
        options.worklog_id
    );

    Ok(())
}

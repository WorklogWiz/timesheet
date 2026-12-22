use async_trait::async_trait;
use chrono::{DateTime, Local};
use rusqlite::{params, Connection, OptionalExtension};
use std::sync::{Arc, Mutex};
use worklog_core::{WorklogEntry, WorklogResult};

const SELECT_COLUMNS: &str = "id, issue_key, started_at, stopped_at, time_spent_seconds, \
                              comment, tags, provider_worklog_id, hidden_at, created_at, \
                              updated_at, hidden_reason";

pub(crate) struct WorklogRepository {
    connection: Arc<Mutex<Connection>>,
}

#[allow(clippy::needless_pass_by_value)]
impl WorklogRepository {
    pub(crate) fn new(connection: Arc<Mutex<Connection>>) -> Self {
        Self { connection }
    }

    /// Helper to convert database errors to `WorklogError`
    fn to_worklog_error(e: rusqlite::Error) -> worklog_core::WorklogError {
        worklog_core::WorklogError::StorageError(e.to_string())
    }

    /// Helper to handle lock errors
    fn lock_error() -> worklog_core::WorklogError {
        worklog_core::WorklogError::StorageError("Database lock poisoned".to_string())
    }

    /// Helper to map a database row to a `WorklogEntry`
    fn map_row(row: &rusqlite::Row) -> rusqlite::Result<WorklogEntry> {
        Ok(WorklogEntry {
            id: row.get::<_, Option<String>>(0)?,
            issue_key: row.get(1)?,
            started_at: row.get(2)?,
            stopped_at: row.get(3)?,
            time_spent_seconds: row.get(4)?,
            comment: row.get(5)?,
            tags: row
                .get::<_, Option<String>>(6)?
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            provider_worklog_id: row.get(7)?,
            hidden_at: row.get(8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            hidden_reason: row.get(11)?,
        })
    }
}

#[async_trait]
impl worklog_core::WorklogRepository for WorklogRepository {
    async fn add(&self, entry: &WorklogEntry) -> WorklogResult<String> {
        let entry = entry.clone();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            // Generate or use existing ID
            let id = entry
                .id
                .clone()
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

            conn.execute(
                "INSERT INTO worklogs (id, issue_key, started_at, stopped_at, time_spent_seconds,
                                      comment, tags, provider_worklog_id, hidden_at,
                                      created_at, updated_at, hidden_reason)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    &id,
                    entry.issue_key,
                    entry.started_at,
                    entry.stopped_at,
                    entry.time_spent_seconds,
                    entry.comment,
                    serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".to_string()),
                    entry.provider_worklog_id,
                    entry.hidden_at,
                    entry.created_at,
                    entry.updated_at,
                    entry.hidden_reason,
                ],
            )
            .map_err(Self::to_worklog_error)?;

            // Return the ID that was inserted
            Ok(id)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn update(&self, entry: &WorklogEntry) -> WorklogResult<()> {
        let entry = entry.clone();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            conn.execute(
                "UPDATE worklogs SET issue_key = ?, started_at = ?, stopped_at = ?,
                                     time_spent_seconds = ?, comment = ?, tags = ?,
                                     provider_worklog_id = ?, hidden_at = ?, updated_at = ?,
                                     hidden_reason = ?
                 WHERE id = ?",
                params![
                    entry.issue_key,
                    entry.started_at,
                    entry.stopped_at,
                    entry.time_spent_seconds,
                    entry.comment,
                    serde_json::to_string(&entry.tags).unwrap_or_else(|_| "[]".to_string()),
                    entry.provider_worklog_id,
                    entry.hidden_at,
                    entry.updated_at,
                    entry.hidden_reason,
                    entry.id.as_deref().ok_or_else(|| {
                        worklog_core::WorklogError::ValidationError("Entry has no ID".to_string())
                    })?,
                ],
            )
            .map_err(Self::to_worklog_error)?;

            Ok(())
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_by_id(&self, id: &str) -> WorklogResult<Option<WorklogEntry>> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql =
                format!("SELECT {SELECT_COLUMNS} FROM worklogs WHERE id = ? AND hidden_at IS NULL");
            conn.query_row(&sql, params![id], Self::map_row)
                .optional()
                .map_err(Self::to_worklog_error)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_by_id_including_hidden(&self, id: &str) -> WorklogResult<Option<WorklogEntry>> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!("SELECT {SELECT_COLUMNS} FROM worklogs WHERE id = ?");
            conn.query_row(&sql, params![id], Self::map_row)
                .optional()
                .map_err(Self::to_worklog_error)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_active(&self) -> WorklogResult<Option<WorklogEntry>> {
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs \
                 WHERE stopped_at IS NULL AND provider_worklog_id IS NULL AND hidden_at IS NULL \
                 LIMIT 1"
            );
            conn.query_row(&sql, [], Self::map_row)
                .optional()
                .map_err(Self::to_worklog_error)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_all(&self) -> WorklogResult<Vec<WorklogEntry>> {
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs WHERE hidden_at IS NULL ORDER BY started_at DESC"
            );
            let mut stmt = conn.prepare(&sql).map_err(Self::to_worklog_error)?;

            let entries = stmt
                .query_map([], Self::map_row)
                .map_err(Self::to_worklog_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(Self::to_worklog_error)?;

            Ok(entries)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_all_including_hidden(&self) -> WorklogResult<Vec<WorklogEntry>> {
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!("SELECT {SELECT_COLUMNS} FROM worklogs ORDER BY started_at DESC");
            let mut stmt = conn.prepare(&sql).map_err(Self::to_worklog_error)?;

            let entries = stmt
                .query_map([], Self::map_row)
                .map_err(Self::to_worklog_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(Self::to_worklog_error)?;

            Ok(entries)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_after(&self, after: DateTime<Local>) -> WorklogResult<Vec<WorklogEntry>> {
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs \
                 WHERE started_at > ? AND hidden_at IS NULL ORDER BY started_at DESC"
            );
            let mut stmt = conn.prepare(&sql).map_err(Self::to_worklog_error)?;

            let entries = stmt
                .query_map(params![after], Self::map_row)
                .map_err(Self::to_worklog_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(Self::to_worklog_error)?;

            Ok(entries)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_by_issue(&self, issue_key: &str) -> WorklogResult<Vec<WorklogEntry>> {
        let issue_key = issue_key.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs \
                 WHERE issue_key = ? AND hidden_at IS NULL ORDER BY started_at DESC"
            );
            let mut stmt = conn.prepare(&sql).map_err(Self::to_worklog_error)?;

            let entries = stmt
                .query_map(params![issue_key], Self::map_row)
                .map_err(Self::to_worklog_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(Self::to_worklog_error)?;

            Ok(entries)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_unsynced(&self) -> WorklogResult<Vec<WorklogEntry>> {
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs
                 WHERE provider_worklog_id IS NULL
                   AND stopped_at IS NOT NULL
                   AND issue_key IS NOT NULL
                   AND hidden_at IS NULL
                 ORDER BY started_at DESC"
            );
            let mut stmt = conn.prepare(&sql).map_err(Self::to_worklog_error)?;

            let entries = stmt
                .query_map([], Self::map_row)
                .map_err(Self::to_worklog_error)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(Self::to_worklog_error)?;

            Ok(entries)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn find_by_provider_id(
        &self,
        provider_worklog_id: &str,
    ) -> WorklogResult<Option<WorklogEntry>> {
        let provider_worklog_id = provider_worklog_id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;

            let sql = format!(
                "SELECT {SELECT_COLUMNS} FROM worklogs
                 WHERE provider_worklog_id = ?
                 ORDER BY CASE WHEN hidden_at IS NULL THEN 0 ELSE 1 END,
                          updated_at DESC,
                          id ASC
                 LIMIT 1"
            );
            conn.query_row(&sql, params![provider_worklog_id], Self::map_row)
                .optional()
                .map_err(Self::to_worklog_error)
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn hide(&self, id: &str) -> WorklogResult<()> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;
            let now = Local::now();
            conn.execute(
                "UPDATE worklogs SET hidden_at = ?, hidden_reason = ?, updated_at = ? WHERE id = ?",
                params![now, worklog_core::domain::HIDDEN_REASON_LOCAL, now, id],
            )
            .map_err(Self::to_worklog_error)?;
            Ok(())
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn mark_remote_deleted(&self, id: &str) -> WorklogResult<()> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;
            let now = Local::now();
            conn.execute(
                "UPDATE worklogs SET hidden_at = ?1, hidden_reason = ?2, updated_at = ?1 WHERE id = ?3",
                params![now, worklog_core::domain::HIDDEN_REASON_REMOTE_DELETED, id],
            )
            .map_err(Self::to_worklog_error)?;
            Ok(())
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn unhide(&self, id: &str) -> WorklogResult<()> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;
            let now = Local::now();
            conn.execute(
                "UPDATE worklogs SET hidden_at = NULL, hidden_reason = NULL, updated_at = ? WHERE id = ?",
                params![now, id],
            )
            .map_err(Self::to_worklog_error)?;
            Ok(())
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }

    async fn delete_local(&self, id: &str) -> WorklogResult<()> {
        let id = id.to_string();
        let conn = self.connection.clone();

        tokio::task::spawn_blocking(move || {
            let conn = conn.lock().map_err(|_| Self::lock_error())?;
            conn.execute("DELETE FROM worklogs WHERE id = ?", params![id])
                .map_err(Self::to_worklog_error)?;
            Ok(())
        })
        .await
        .map_err(|e| worklog_core::WorklogError::StorageError(format!("Task join error: {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use worklog_core::WorklogRepository as _;

    fn test_repo() -> WorklogRepository {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::initialize_or_migrate(&mut conn).unwrap();
        WorklogRepository::new(Arc::new(Mutex::new(conn)))
    }

    fn local_time(hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2024, 1, 15, hour, 0, 0).unwrap()
    }

    fn entry(
        id: &str,
        provider: Option<&str>,
        issue: Option<&str>,
        started: DateTime<Local>,
        updated: DateTime<Local>,
        hidden: bool,
    ) -> WorklogEntry {
        WorklogEntry {
            id: Some(id.to_string()),
            issue_key: issue.map(str::to_string),
            started_at: started,
            stopped_at: Some(started + Duration::hours(1)),
            time_spent_seconds: Some(3600),
            comment: Some("work".to_string()),
            tags: vec!["tag".to_string()],
            provider_worklog_id: provider.map(str::to_string),
            hidden_at: if hidden { Some(updated) } else { None },
            hidden_reason: if hidden {
                Some(worklog_core::domain::HIDDEN_REASON_LOCAL.to_string())
            } else {
                None
            },
            created_at: started - Duration::hours(2),
            updated_at: updated,
        }
    }

    #[tokio::test]
    async fn find_by_provider_id_prefers_visible_then_newest_then_lowest_id() {
        let repo = test_repo();

        // Visible beats hidden even when hidden is newer.
        repo.add(&entry(
            "vis-old",
            Some("p-visible"),
            Some("PROJ-1"),
            local_time(8),
            local_time(9),
            false,
        ))
        .await
        .unwrap();
        repo.add(&entry(
            "hid-new",
            Some("p-visible"),
            Some("PROJ-1"),
            local_time(8),
            local_time(11),
            true,
        ))
        .await
        .unwrap();

        // Among visible rows, newest updated_at wins.
        repo.add(&entry(
            "v1",
            Some("p-newest"),
            Some("PROJ-1"),
            local_time(8),
            local_time(9),
            false,
        ))
        .await
        .unwrap();
        repo.add(&entry(
            "v2",
            Some("p-newest"),
            Some("PROJ-1"),
            local_time(8),
            local_time(10),
            false,
        ))
        .await
        .unwrap();

        // Tie on updated_at chooses lowest id (including hidden-only duplicates).
        repo.add(&entry(
            "b",
            Some("p-tie"),
            Some("PROJ-1"),
            local_time(8),
            local_time(9),
            true,
        ))
        .await
        .unwrap();
        repo.add(&entry(
            "a",
            Some("p-tie"),
            Some("PROJ-1"),
            local_time(8),
            local_time(9),
            true,
        ))
        .await
        .unwrap();

        // Hidden-only duplicates: newest updated_at wins.
        repo.add(&entry(
            "h-old",
            Some("p-hidden"),
            Some("PROJ-1"),
            local_time(8),
            local_time(9),
            true,
        ))
        .await
        .unwrap();
        repo.add(&entry(
            "h-new",
            Some("p-hidden"),
            Some("PROJ-1"),
            local_time(8),
            local_time(10),
            true,
        ))
        .await
        .unwrap();

        let canonical = repo
            .find_by_provider_id("p-visible")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(canonical.id.as_deref(), Some("vis-old"));

        let canonical = repo.find_by_provider_id("p-newest").await.unwrap().unwrap();
        assert_eq!(canonical.id.as_deref(), Some("v2"));

        let canonical = repo.find_by_provider_id("p-tie").await.unwrap().unwrap();
        assert_eq!(canonical.id.as_deref(), Some("a"));

        let canonical = repo.find_by_provider_id("p-hidden").await.unwrap().unwrap();
        assert_eq!(canonical.id.as_deref(), Some("h-new"));

        assert!(repo.find_by_provider_id("missing").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn visible_queries_exclude_hidden_and_including_hidden_includes_them() {
        let repo = test_repo();
        repo.add(&entry(
            "visible",
            Some("p1"),
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        ))
        .await
        .unwrap();
        repo.add(&entry(
            "hidden",
            Some("p2"),
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            true,
        ))
        .await
        .unwrap();

        let all = repo.find_all().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id.as_deref(), Some("visible"));

        let all_including = repo.find_all_including_hidden().await.unwrap();
        assert_eq!(all_including.len(), 2);

        assert!(repo.find_by_id("hidden").await.unwrap().is_none());
        assert!(repo.find_by_id("visible").await.unwrap().is_some());

        let hidden = repo
            .find_by_id_including_hidden("hidden")
            .await
            .unwrap()
            .unwrap();
        assert!(hidden.is_hidden());
        assert!(repo
            .find_by_id_including_hidden("visible")
            .await
            .unwrap()
            .is_some());

        // find_after and find_by_issue exclude hidden rows
        let after = repo.find_after(local_time(0)).await.unwrap();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].id.as_deref(), Some("visible"));

        let by_issue = repo.find_by_issue("PROJ-1").await.unwrap();
        assert_eq!(by_issue.len(), 1);
        assert_eq!(by_issue[0].id.as_deref(), Some("visible"));
    }

    #[tokio::test]
    async fn find_active_excludes_hidden_and_mirrors() {
        let repo = test_repo();

        // A mirror with NULL stopped_at (e.g. malformed legacy data) is never an active timer.
        let mut active_mirror = entry(
            "active-mirror",
            Some("jira-1"),
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        );
        active_mirror.stopped_at = None;
        active_mirror.time_spent_seconds = None;
        repo.add(&active_mirror).await.unwrap();
        assert!(repo.find_active().await.unwrap().is_none());

        // Hidden active timer
        let mut hidden = entry(
            "hidden-active",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            true,
        );
        hidden.stopped_at = None;
        hidden.time_spent_seconds = None;
        repo.add(&hidden).await.unwrap();

        assert!(repo.find_active().await.unwrap().is_none());

        // Visible active timer
        let mut visible = entry(
            "visible-active",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        );
        visible.stopped_at = None;
        visible.time_spent_seconds = None;
        repo.add(&visible).await.unwrap();

        let active = repo.find_active().await.unwrap().unwrap();
        assert_eq!(active.id.as_deref(), Some("visible-active"));
    }

    #[tokio::test]
    async fn find_unsynced_selects_only_visible_completed_drafts() {
        let repo = test_repo();

        // Valid draft
        repo.add(&entry(
            "draft-ok",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        ))
        .await
        .unwrap();

        // Active draft (not stopped)
        let mut active = entry(
            "draft-active",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        );
        active.stopped_at = None;
        active.time_spent_seconds = None;
        repo.add(&active).await.unwrap();

        // Draft without issue key
        repo.add(&entry(
            "draft-no-issue",
            None,
            None,
            local_time(9),
            local_time(10),
            false,
        ))
        .await
        .unwrap();

        // Mirror
        repo.add(&entry(
            "mirror",
            Some("jira-1"),
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        ))
        .await
        .unwrap();

        // Hidden draft
        repo.add(&entry(
            "draft-hidden",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            true,
        ))
        .await
        .unwrap();

        let unsynced = repo.find_unsynced().await.unwrap();
        assert_eq!(unsynced.len(), 1);
        assert_eq!(unsynced[0].id.as_deref(), Some("draft-ok"));
    }

    #[tokio::test]
    async fn hide_unhide_and_delete_local() {
        let repo = test_repo();
        repo.add(&entry(
            "id-1",
            Some("p1"),
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        ))
        .await
        .unwrap();

        repo.hide("id-1").await.unwrap();
        assert!(repo.find_by_id("id-1").await.unwrap().is_none());
        let hidden = repo
            .find_by_id_including_hidden("id-1")
            .await
            .unwrap()
            .unwrap();
        assert!(hidden.is_hidden());
        assert_eq!(hidden.provider_worklog_id.as_deref(), Some("p1"));

        repo.unhide("id-1").await.unwrap();
        let restored = repo.find_by_id("id-1").await.unwrap().unwrap();
        assert!(!restored.is_hidden());
        assert!(restored.hidden_at.is_none());

        repo.delete_local("id-1").await.unwrap();
        assert!(repo
            .find_by_id_including_hidden("id-1")
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn add_and_update_round_trip() {
        let repo = test_repo();
        let mut e = entry(
            "id-1",
            None,
            Some("PROJ-1"),
            local_time(9),
            local_time(10),
            false,
        );
        repo.add(&e).await.unwrap();

        e.provider_worklog_id = Some("jira-9".to_string());
        e.tags = vec!["a".to_string(), "b".to_string()];
        e.comment = Some("updated".to_string());
        e.time_spent_seconds = Some(1800);
        e.updated_at = local_time(12);
        repo.update(&e).await.unwrap();

        let loaded = repo.find_by_id("id-1").await.unwrap().unwrap();
        assert_eq!(loaded.provider_worklog_id.as_deref(), Some("jira-9"));
        assert_eq!(loaded.tags, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(loaded.comment.as_deref(), Some("updated"));
        assert_eq!(loaded.time_spent_seconds, Some(1800));
        assert_eq!(loaded.updated_at, local_time(12));
        assert_eq!(loaded.created_at, e.created_at);
    }
}

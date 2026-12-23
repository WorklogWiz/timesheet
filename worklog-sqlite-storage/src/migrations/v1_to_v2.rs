//! Migration from legacy schema v1 (separate `worklog`/`timer` tables) to schema v2
//! (mirror/draft model).
//!
//! This migration:
//! - Creates the v2 tables (`worklogs`, `issues`, `users`)
//! - Converts legacy `worklog` rows into mirrors
//! - Classifies legacy `timer` rows into active drafts, stopped unsynced drafts, or skips
//!   already-synced timers (whose Jira worklog already migrated as a mirror)
//! - Converts `issue` + `component` + `issue_component` into `issues.tags`
//! - Copies `user` rows into `users`
//! - Drops legacy tables
//!
//! It performs no network calls and is atomic (runs inside the caller's transaction).

use chrono::Local;
use log::{debug, info};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use worklog_core::WorklogError;

#[allow(clippy::needless_pass_by_value)]
fn storage_error(e: rusqlite::Error) -> WorklogError {
    WorklogError::StorageError(e.to_string())
}

fn table_exists(conn: &Connection, name: &str) -> Result<bool, WorklogError> {
    conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
        params![name],
        |row| row.get(0),
    )
    .map_err(storage_error)
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool, WorklogError> {
    let sql = format!("SELECT COUNT(*) > 0 FROM pragma_table_info('{table}') WHERE name = ?1");
    conn.query_row(&sql, params![column], |row| row.get(0))
        .map_err(storage_error)
}

/// Migrate from legacy v1 to the v2 mirror/draft schema.
pub fn migrate(tx: &Transaction) -> Result<(), WorklogError> {
    info!("Starting v1 → v2 migration (mirror/draft model)");

    crate::migrations::create_v2_schema(tx)?;

    let mirrors = migrate_worklogs(tx)?;
    let (active_drafts, completed_drafts, skipped_timers) = migrate_timers(tx)?;
    let issues = migrate_issues_with_tags(tx)?;
    let users = migrate_users(tx)?;

    drop_legacy_tables(tx)?;

    info!(
        "V1 → v2 migration complete: mirrors={mirrors}, drafts_active={active_drafts}, \
         drafts_completed={completed_drafts}, synced_timers_skipped={skipped_timers}, \
         issues={issues}, users={users}"
    );
    Ok(())
}

fn migrate_worklogs(tx: &Transaction) -> Result<usize, WorklogError> {
    if !table_exists(tx, "worklog")? {
        info!("No legacy worklog table; 0 mirrors migrated");
        return Ok(0);
    }

    let now = Local::now().to_rfc3339();

    let has_jira_id = column_exists(tx, "worklog", "jira_worklog_id")?;
    let provider_expr = if has_jira_id {
        "COALESCE(NULLIF(jira_worklog_id, ''), CAST(id AS TEXT))".to_string()
    } else {
        "CAST(id AS TEXT)".to_string()
    };
    let issue_key_expr = if column_exists(tx, "worklog", "issue_key")? {
        "issue_key"
    } else {
        "NULL"
    };
    let time_expr = if column_exists(tx, "worklog", "time_spent_seconds")? {
        "time_spent_seconds"
    } else {
        "NULL"
    };
    let comment_expr = if column_exists(tx, "worklog", "comment")? {
        "comment"
    } else {
        "NULL"
    };
    let created_expr = if column_exists(tx, "worklog", "created")? {
        "COALESCE(created, ?1)"
    } else {
        "?1"
    };
    let updated_expr = if column_exists(tx, "worklog", "updated")? {
        "COALESCE(updated, ?1)"
    } else {
        created_expr
    };

    let skipped: i64 = tx
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM worklog WHERE {provider_expr} IS NULL OR {provider_expr} = ''"
            ),
            [],
            |row| row.get(0),
        )
        .map_err(storage_error)?;
    if skipped > 0 {
        info!(
            "Skipping {skipped} legacy worklog rows with neither jira_worklog_id nor id (never create drafts from mirrors)"
        );
    }

    let sql = format!(
        r"
        INSERT INTO worklogs (
            id, issue_key, started_at, stopped_at, time_spent_seconds,
            comment, tags, provider_worklog_id, hidden_at, created_at, updated_at
        )
        SELECT
            'worklog_' || CAST(id AS TEXT),
            {issue_key_expr},
            started,
            COALESCE(
                CASE
                    WHEN {time_expr} IS NOT NULL
                    THEN datetime(started, '+' || {time_expr} || ' seconds')
                    ELSE NULL
                END,
                started
            ),
            {time_expr},
            {comment_expr},
            '[]',
            {provider_expr},
            NULL,
            {created_expr},
            {updated_expr}
        FROM worklog
        WHERE {provider_expr} IS NOT NULL AND {provider_expr} != ''
        "
    );

    let count = tx.execute(&sql, params![now]).map_err(storage_error)?;
    info!("Migrated {count} legacy worklog rows to mirrors");
    Ok(count)
}

#[allow(clippy::too_many_lines)]
fn migrate_timers(tx: &Transaction) -> Result<(usize, usize, i64), WorklogError> {
    if !table_exists(tx, "timer")? {
        info!("No legacy timer table; 0 drafts created");
        return Ok((0, 0, 0));
    }

    let now = Local::now().to_rfc3339();

    let end_expr = if column_exists(tx, "timer", "end")? {
        "end"
    } else {
        "NULL"
    };
    let synced_expr = if column_exists(tx, "timer", "synced")? {
        "synced"
    } else {
        "0"
    };
    let issue_key_expr = if column_exists(tx, "timer", "issue_key")? {
        "issue_key"
    } else {
        "NULL"
    };
    let comment_expr = if column_exists(tx, "timer", "comment")? {
        "comment"
    } else {
        "NULL"
    };
    let created_expr = if column_exists(tx, "timer", "created")? {
        "COALESCE(created, ?1)"
    } else {
        "?1"
    };
    let duration_expr = format!(
        "CASE WHEN (CAST(strftime('%s', {end_expr}) AS INTEGER) - CAST(strftime('%s', started) AS INTEGER)) > 0 \
         THEN CAST(strftime('%s', {end_expr}) AS INTEGER) - CAST(strftime('%s', started) AS INTEGER) \
         ELSE NULL END"
    );

    // Active timers -> active drafts
    let active_sql = format!(
        r"
        INSERT INTO worklogs (
            id, issue_key, started_at, stopped_at, time_spent_seconds,
            comment, tags, provider_worklog_id, hidden_at, created_at, updated_at
        )
        SELECT
            'timer_' || CAST(id AS TEXT),
            {issue_key_expr},
            started,
            NULL,
            NULL,
            {comment_expr},
            '[]',
            NULL,
            NULL,
            {created_expr},
            {created_expr}
        FROM timer
        WHERE {end_expr} IS NULL
        "
    );
    let active = tx
        .execute(&active_sql, params![now])
        .map_err(storage_error)?;

    // Completed, unsynced timers -> stopped drafts
    let completed_sql = format!(
        r"
        INSERT INTO worklogs (
            id, issue_key, started_at, stopped_at, time_spent_seconds,
            comment, tags, provider_worklog_id, hidden_at, created_at, updated_at
        )
        SELECT
            'timer_' || CAST(id AS TEXT),
            {issue_key_expr},
            started,
            {end_expr},
            {duration_expr},
            {comment_expr},
            '[]',
            NULL,
            NULL,
            {created_expr},
            COALESCE({end_expr}, {created_expr})
        FROM timer
        WHERE {end_expr} IS NOT NULL
          AND COALESCE({synced_expr}, 0) != 1
        "
    );
    let completed = tx
        .execute(&completed_sql, params![now])
        .map_err(storage_error)?;

    // Completed, already-synced timers -> skipped (their Jira worklog migrated as a mirror)
    let skipped: i64 = tx
        .query_row(
            &format!(
                "SELECT COUNT(*) FROM timer WHERE {end_expr} IS NOT NULL AND COALESCE({synced_expr}, 0) = 1"
            ),
            [],
            |row| row.get(0),
        )
        .map_err(storage_error)?;
    if skipped > 0 {
        info!(
            "Skipping {skipped} completed timer rows marked synced=1 (their Jira worklog migrated from worklog rows; never re-uploaded as drafts)"
        );
    }

    info!(
        "Timers migrated: active_drafts={active}, completed_unsynced_drafts={completed}, synced_skipped={skipped}"
    );
    Ok((active, completed, skipped))
}

fn migrate_issues_with_tags(tx: &Transaction) -> Result<usize, WorklogError> {
    if !table_exists(tx, "issue")? {
        info!("No legacy issue table; 0 issues migrated");
        return Ok(0);
    }

    let now = Local::now().to_rfc3339();

    let key_column = if column_exists(tx, "issue", "issue_key")? {
        "issue_key"
    } else if column_exists(tx, "issue", "key")? {
        "key"
    } else {
        return Err(WorklogError::StorageError(
            "Legacy issue table has neither 'issue_key' nor 'key' column".to_string(),
        ));
    };

    let mut stmt = tx
        .prepare(&format!("SELECT {key_column}, summary FROM issue"))
        .map_err(storage_error)?;
    let issues: Vec<(String, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .map_err(storage_error)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(storage_error)?;
    drop(stmt);

    let count = issues.len();
    for (issue_key, summary) in issues {
        let tags = components_for_issue(tx, key_column, &issue_key)?;
        let tags_json = serde_json::to_string(&tags).map_err(|e| {
            WorklogError::StorageError(format!("Failed to serialize issue tags: {e}"))
        })?;
        tx.execute(
            r"
            INSERT INTO issues (issue_key, summary, description, tags, provider_id, created_at, updated_at)
            VALUES (?1, ?2, NULL, ?3, NULL, ?4, ?4)
            ",
            params![issue_key, summary, tags_json, now],
        )
        .map_err(storage_error)?;
    }

    info!("Migrated {count} legacy issues with component tags");
    Ok(count)
}

fn components_for_issue(
    tx: &Transaction,
    key_column: &str,
    issue_key: &str,
) -> Result<Vec<String>, WorklogError> {
    if !table_exists(tx, "component")? || !table_exists(tx, "issue_component")? {
        return Ok(vec![]);
    }

    let has_issue_id_col = column_exists(tx, "issue_component", "issue_id")?;
    if has_issue_id_col {
        if !column_exists(tx, "issue", "id")? {
            return Ok(vec![]);
        }
        let issue_id: Option<i64> = tx
            .query_row(
                &format!("SELECT id FROM issue WHERE {key_column} = ?1"),
                params![issue_key],
                |row| row.get(0),
            )
            .optional()
            .map_err(storage_error)?;
        let Some(issue_id) = issue_id else {
            return Ok(vec![]);
        };
        let mut stmt = tx
            .prepare(
                "SELECT c.name
                 FROM component c
                 JOIN issue_component ic ON c.id = ic.component_id
                 WHERE ic.issue_id = ?1
                 ORDER BY c.name",
            )
            .map_err(storage_error)?;
        let names = stmt
            .query_map(params![issue_id], |row| row.get(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(storage_error)?;
        Ok(names)
    } else if column_exists(tx, "issue_component", "key")? {
        let mut stmt = tx
            .prepare(
                "SELECT c.name
                 FROM component c
                 JOIN issue_component ic ON c.id = ic.component_id
                 WHERE ic.key = ?1
                 ORDER BY c.name",
            )
            .map_err(storage_error)?;
        let names = stmt
            .query_map(params![issue_key], |row| row.get(0))
            .map_err(storage_error)?
            .collect::<Result<Vec<String>, _>>()
            .map_err(storage_error)?;
        Ok(names)
    } else {
        Ok(vec![])
    }
}

fn migrate_users(tx: &Transaction) -> Result<usize, WorklogError> {
    if !table_exists(tx, "user")? {
        info!("No legacy user table; 0 users migrated");
        return Ok(0);
    }

    let now = Local::now().to_rfc3339();

    let id_column = if column_exists(tx, "user", "id")? {
        "id"
    } else if column_exists(tx, "user", "account_id")? {
        "account_id"
    } else {
        return Err(WorklogError::StorageError(
            "Legacy user table has neither 'id' nor 'account_id' column".to_string(),
        ));
    };

    let email_expr = if column_exists(tx, "user", "email")? {
        "COALESCE(email, '')"
    } else {
        "''"
    };

    let timezone_expr = if column_exists(tx, "user", "timezone")? {
        "COALESCE(timezone, 'UTC')"
    } else {
        "'UTC'"
    };

    let sql = format!(
        r"
        INSERT INTO users (id, display_name, email, timezone, created_at, updated_at)
        SELECT {id_column}, display_name, {email_expr}, {timezone_expr}, ?1, ?1
        FROM user
        "
    );
    let count = tx.execute(&sql, params![now]).map_err(storage_error)?;
    info!("Migrated {count} legacy users");
    Ok(count)
}

fn drop_legacy_tables(tx: &Transaction) -> Result<(), WorklogError> {
    debug!("Dropping legacy v1 tables");
    for table in [
        "issue_component",
        "component",
        "worklog",
        "timer",
        "issue",
        "user",
    ] {
        tx.execute(&format!("DROP TABLE IF EXISTS {table}"), [])
            .map_err(storage_error)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::type_complexity)]
mod tests {
    use crate::migrations::{initialize_or_migrate, schema_version};
    use rusqlite::{params, Connection};

    fn table_exists(conn: &Connection, name: &str) -> bool {
        conn.query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |row| row.get(0),
        )
        .unwrap()
    }

    fn columns(conn: &Connection, table: &str) -> Vec<String> {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        stmt.query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    }

    fn expected_v2_worklog_columns() -> Vec<String> {
        [
            "id",
            "issue_key",
            "started_at",
            "stopped_at",
            "time_spent_seconds",
            "comment",
            "tags",
            "provider_worklog_id",
            "hidden_at",
            "hidden_reason",
            "created_at",
            "updated_at",
        ]
        .into_iter()
        .map(String::from)
        .collect()
    }

    fn assert_legacy_tables_dropped(conn: &Connection) {
        for table in [
            "worklog",
            "timer",
            "issue",
            "component",
            "issue_component",
            "user",
        ] {
            assert!(
                !table_exists(conn, table),
                "legacy table {table} should be dropped"
            );
        }
        assert!(
            !table_exists(conn, "worklog_tombstones"),
            "tombstones table must not exist"
        );
        for table in ["worklogs", "issues", "users"] {
            assert!(table_exists(conn, table), "table {table} should exist");
        }
    }

    /// Variant A: `worklog.id` is the Jira worklog ID, `issue.key` is the issue key,
    /// `issue_component` references `issue.id`, `user` uses `account_id` and has no timezone.
    fn legacy_v1_variant_a(conn: &Connection) {
        conn.execute_batch(
            r"
            CREATE TABLE worklog (
                id INTEGER PRIMARY KEY,
                issue_key TEXT,
                issue_id INTEGER,
                author TEXT,
                created DATETIME,
                updated DATETIME,
                started DATETIME,
                time_spent TEXT,
                time_spent_seconds INTEGER,
                comment TEXT
            );
            CREATE TABLE timer (
                id INTEGER PRIMARY KEY,
                issue_key TEXT,
                created DATETIME,
                started DATETIME,
                end DATETIME,
                synced INTEGER,
                comment TEXT
            );
            CREATE TABLE issue (
                id INTEGER PRIMARY KEY,
                key TEXT NOT NULL UNIQUE,
                summary TEXT NOT NULL
            );
            CREATE TABLE component (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );
            CREATE TABLE issue_component (
                issue_id INTEGER NOT NULL,
                component_id INTEGER NOT NULL
            );
            CREATE TABLE user (
                account_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                email TEXT
            );

            INSERT INTO user (account_id, display_name, email)
            VALUES ('acc-1', 'Alice', 'alice@example.com');

            INSERT INTO issue (id, key, summary) VALUES
                (1, 'PROJ-1', 'First issue'),
                (2, 'PROJ-2', 'Second issue');

            INSERT INTO component (id, name) VALUES
                (1, 'Backend'),
                (2, 'API'),
                (3, 'Docs');

            INSERT INTO issue_component (issue_id, component_id) VALUES
                (1, 1), (1, 2), (2, 3);

            INSERT INTO worklog (
                id, issue_key, issue_id, author, created, updated, started,
                time_spent, time_spent_seconds, comment
            ) VALUES
                (501, 'PROJ-1', 1, 'Alice',
                 '2024-01-15T09:00:00+00:00', '2024-01-15T11:05:00+00:00',
                 '2024-01-15T09:00:00+00:00', '2h', 7200, 'Mirror work'),
                (502, 'PROJ-2', 2, 'Alice',
                 '2024-01-16T10:00:00+00:00', '2024-01-16T11:00:00+00:00',
                 '2024-01-16T10:00:00+00:00', '1h', 3600, 'Other mirror'),
                (503, 'PROJ-1', 1, 'Alice',
                 '2024-01-16T12:00:00+00:00', '2024-01-16T12:00:00+00:00',
                 '2024-01-16T12:00:00+00:00', NULL, NULL, 'Null duration work');

            INSERT INTO timer (id, issue_key, created, started, end, synced, comment) VALUES
                (1, 'PROJ-1', '2024-01-17T08:00:00+00:00', '2024-01-17T08:00:00+00:00',
                 NULL, 0, 'Active timer'),
                (2, 'PROJ-2', '2024-01-17T09:00:00+00:00', '2024-01-17T09:00:00+00:00',
                 '2024-01-17T10:30:00+00:00', 0, 'Unsynced timer'),
                (3, 'PROJ-1', '2024-01-17T11:00:00+00:00', '2024-01-17T11:00:00+00:00',
                 '2024-01-17T12:00:00+00:00', 1, 'Synced timer'),
                (4, 'PROJ-1', '2024-01-18T09:00:00+00:00', '2024-01-18T09:00:00+00:00',
                 '2024-01-18T09:00:00+00:00', 0, 'Zero timer'),
                (5, 'PROJ-2', '2024-01-19T09:00:00+00:00', '2024-01-19T10:00:00+00:00',
                 '2024-01-19T09:30:00+00:00', 0, 'Negative timer');
            ",
        )
        .unwrap();
    }

    /// Variant B: `worklog` has a separate `jira_worklog_id` column, `issue` uses
    /// `issue_key`, `issue_component` references `key`, `user` uses `id` + `timezone`.
    fn legacy_v1_variant_b(conn: &Connection) {
        conn.execute_batch(
            r"
            CREATE TABLE worklog (
                id INTEGER PRIMARY KEY,
                issue_key TEXT,
                started DATETIME NOT NULL,
                time_spent_seconds INTEGER NOT NULL,
                comment TEXT NOT NULL,
                created DATETIME,
                updated DATETIME,
                jira_worklog_id TEXT
            );
            CREATE TABLE timer (
                id INTEGER PRIMARY KEY,
                issue_key TEXT,
                created DATETIME,
                started DATETIME,
                end DATETIME,
                synced INTEGER,
                comment TEXT
            );
            CREATE TABLE issue (
                id INTEGER PRIMARY KEY,
                issue_key TEXT NOT NULL UNIQUE,
                summary TEXT NOT NULL
            );
            CREATE TABLE component (
                id INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );
            CREATE TABLE issue_component (
                id INTEGER PRIMARY KEY,
                key TEXT NOT NULL,
                component_id INTEGER NOT NULL
            );
            CREATE TABLE user (
                id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                email TEXT,
                timezone TEXT
            );

            INSERT INTO user (id, display_name, email, timezone)
            VALUES ('u-b', 'Bob', 'bob@example.com', 'Europe/Oslo');

            INSERT INTO issue (id, issue_key, summary)
            VALUES (1, 'PROJ-9', 'Variant B issue');

            INSERT INTO component (id, name) VALUES (1, 'Platform');

            INSERT INTO issue_component (id, key, component_id)
            VALUES (1, 'PROJ-9', 1);

            INSERT INTO worklog (
                id, issue_key, started, time_spent_seconds, comment,
                created, updated, jira_worklog_id
            ) VALUES
                (
                    1, 'PROJ-9', '2024-02-01T12:00:00+00:00', 1800, 'Variant B work',
                    '2024-02-01T12:00:00+00:00', '2024-02-01T12:30:00+00:00', 'jira-777'
                ),
                (
                    2, 'PROJ-9', '2024-02-02T09:00:00+00:00', 900, 'Null jira id work',
                    '2024-02-02T09:00:00+00:00', '2024-02-02T09:15:00+00:00', NULL
                );
            ",
        )
        .unwrap();
    }

    #[test]
    fn migrates_v1_worklogs_to_mirrors_variant_a() {
        let mut conn = Connection::open_in_memory().unwrap();
        legacy_v1_variant_a(&conn);

        initialize_or_migrate(&mut conn).unwrap();

        assert_eq!(schema_version(&conn).unwrap(), 3);
        assert_eq!(columns(&conn, "worklogs"), expected_v2_worklog_columns());
        assert_legacy_tables_dropped(&conn);

        let row: (
            String,
            String,
            String,
            Option<String>,
            i32,
            String,
            String,
            Option<String>,
            String,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT id, issue_key, started_at, stopped_at, time_spent_seconds,
                        comment, tags, hidden_at, provider_worklog_id,
                        created_at, updated_at
                 FROM worklogs WHERE provider_worklog_id = '501'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                        row.get(10)?,
                    ))
                },
            )
            .unwrap();

        assert_eq!(row.0, "worklog_501");
        assert_eq!(row.1, "PROJ-1");
        assert_eq!(row.2, "2024-01-15T09:00:00+00:00");
        assert_eq!(row.3.as_deref(), Some("2024-01-15 11:00:00"));
        assert_eq!(row.4, 7200);
        assert_eq!(row.5, "Mirror work");
        assert_eq!(row.6, "[]");
        assert_eq!(row.7, None);
        assert_eq!(row.8, "501");
        assert_eq!(row.9, "2024-01-15T09:00:00+00:00");
        assert_eq!(row.10, "2024-01-15T11:05:00+00:00");

        // Second fixture row is also migrated, using its old id as provider ID.
        let second_provider: String = conn
            .query_row(
                "SELECT provider_worklog_id FROM worklogs WHERE id = 'worklog_502'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(second_provider, "502");

        // NULL-duration worklog becomes a mirror with duration NULL and
        // stopped_at falling back to started (never an active-looking row).
        let null_duration: (String, Option<i32>, Option<String>, String, Option<String>) = conn
            .query_row(
                "SELECT provider_worklog_id, time_spent_seconds, stopped_at, started_at, hidden_at
                 FROM worklogs WHERE id = 'worklog_503'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(null_duration.0, "503");
        assert_eq!(null_duration.1, None);
        assert_eq!(
            null_duration.2.as_deref(),
            Some("2024-01-16T12:00:00+00:00")
        );
        assert_eq!(null_duration.3, "2024-01-16T12:00:00+00:00");
        assert_eq!(null_duration.4, None);

        let active_mirrors: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM worklogs
                 WHERE provider_worklog_id IS NOT NULL AND stopped_at IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(active_mirrors, 0, "no migrated mirror may look active");
    }

    #[test]
    fn migrates_v1_worklogs_to_mirrors_variant_b() {
        let mut conn = Connection::open_in_memory().unwrap();
        legacy_v1_variant_b(&conn);

        initialize_or_migrate(&mut conn).unwrap();

        assert_eq!(schema_version(&conn).unwrap(), 3);
        assert_legacy_tables_dropped(&conn);

        let row: (
            String,
            String,
            String,
            Option<String>,
            i32,
            String,
            String,
            Option<String>,
            String,
            String,
        ) = conn
            .query_row(
                "SELECT id, provider_worklog_id, issue_key, stopped_at,
                        time_spent_seconds, comment, tags, hidden_at,
                        created_at, updated_at
                 FROM worklogs WHERE provider_worklog_id = 'jira-777'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                        row.get(7)?,
                        row.get(8)?,
                        row.get(9)?,
                    ))
                },
            )
            .unwrap();

        assert_eq!(row.0, "worklog_1");
        assert_eq!(row.1, "jira-777");
        assert_eq!(row.2, "PROJ-9");
        assert_eq!(row.3.as_deref(), Some("2024-02-01 12:30:00"));
        assert_eq!(row.4, 1800);
        assert_eq!(row.5, "Variant B work");
        assert_eq!(row.6, "[]");
        assert_eq!(row.7, None);
        assert_eq!(row.8, "2024-02-01T12:00:00+00:00");
        assert_eq!(row.9, "2024-02-01T12:30:00+00:00");

        // A variant-B row with a NULL jira_worklog_id falls back to the numeric
        // id as its provider worklog ID and becomes a mirror, never a draft.
        let fallback: (String, String, Option<String>, i32, String) = conn
            .query_row(
                "SELECT id, issue_key, provider_worklog_id, time_spent_seconds, comment
                 FROM worklogs WHERE id = 'worklog_2'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(fallback.0, "worklog_2");
        assert_eq!(fallback.1, "PROJ-9");
        assert_eq!(fallback.2.as_deref(), Some("2"));
        assert_eq!(fallback.3, 900);
        assert_eq!(fallback.4, "Null jira id work");

        let draft_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM worklogs WHERE provider_worklog_id IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(draft_count, 0, "variant B has no draft rows");
    }

    #[test]
    fn skips_legacy_worklog_rows_without_provider_id_or_id() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r"
            CREATE TABLE worklog (
                id TEXT,
                issue_key TEXT,
                started DATETIME,
                time_spent_seconds INTEGER,
                comment TEXT,
                created DATETIME,
                updated DATETIME,
                jira_worklog_id TEXT
            );
            INSERT INTO worklog (id, issue_key, started, time_spent_seconds, comment, created, updated, jira_worklog_id)
            VALUES
                ('a', 'PROJ-1', '2024-01-15T09:00:00+00:00', 3600, 'valid', '2024-01-15T09:00:00+00:00', '2024-01-15T10:00:00+00:00', NULL),
                (NULL, 'PROJ-1', '2024-01-16T09:00:00+00:00', 3600, 'no provider', '2024-01-16T09:00:00+00:00', '2024-01-16T10:00:00+00:00', NULL),
                ('b', 'PROJ-1', '2024-01-17T09:00:00+00:00', 3600, 'empty jira id', '2024-01-17T09:00:00+00:00', '2024-01-17T10:00:00+00:00', '');
            ",
        )
        .unwrap();

        initialize_or_migrate(&mut conn).unwrap();

        let rows: Vec<(String, Option<String>)> = conn
            .prepare("SELECT id, provider_worklog_id FROM worklogs ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("worklog_a".to_string(), Some("a".to_string())),
                ("worklog_b".to_string(), Some("b".to_string())),
            ]
        );
    }

    #[test]
    fn migrates_active_unsynced_and_synced_timers() {
        let mut conn = Connection::open_in_memory().unwrap();
        legacy_v1_variant_a(&conn);

        initialize_or_migrate(&mut conn).unwrap();

        // 3 worklog mirrors + 4 drafts (active, completed unsynced, zero and negative duration)
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM worklogs", [], |row| row.get(0))
            .unwrap();
        assert_eq!(total, 7);

        let drafts: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM worklogs WHERE provider_worklog_id IS NULL",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(drafts, 4);

        // Active timer -> active draft
        let active: (
            Option<String>,
            Option<i32>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT stopped_at, time_spent_seconds, issue_key, comment,
                        started_at, provider_worklog_id
                 FROM worklogs WHERE id = 'timer_1'",
                [],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(active.0, None);
        assert_eq!(active.1, None);
        assert_eq!(active.2.as_deref(), Some("PROJ-1"));
        assert_eq!(active.3.as_deref(), Some("Active timer"));
        assert_eq!(active.4.as_deref(), Some("2024-01-17T08:00:00+00:00"));
        assert_eq!(active.5, None);

        // Completed unsynced timer -> stopped draft with positive duration
        let unsynced: (Option<String>, Option<i32>, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT stopped_at, time_spent_seconds, issue_key, comment
                 FROM worklogs WHERE id = 'timer_2'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(unsynced.0.as_deref(), Some("2024-01-17T10:30:00+00:00"));
        assert_eq!(unsynced.1, Some(5400));
        assert_eq!(unsynced.2.as_deref(), Some("PROJ-2"));
        assert_eq!(unsynced.3.as_deref(), Some("Unsynced timer"));

        // Zero-duration timer -> stopped draft with NULL duration
        let zero: (Option<String>, Option<i32>) = conn
            .query_row(
                "SELECT stopped_at, time_spent_seconds FROM worklogs WHERE id = 'timer_4'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(zero.0.as_deref(), Some("2024-01-18T09:00:00+00:00"));
        assert_eq!(zero.1, None);

        // Negative-duration timer -> stopped draft with NULL duration
        let negative: (Option<String>, Option<i32>, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT stopped_at, time_spent_seconds, issue_key, provider_worklog_id
                 FROM worklogs WHERE id = 'timer_5'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(negative.0.as_deref(), Some("2024-01-19T09:30:00+00:00"));
        assert_eq!(negative.1, None);
        assert_eq!(negative.2.as_deref(), Some("PROJ-2"));
        assert_eq!(negative.3, None);

        // Completed synced timer -> skipped (no draft)
        let synced_timer_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM worklogs WHERE id = 'timer_3'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(synced_timer_rows, 0);
    }

    #[test]
    fn migrates_issues_components_to_tags_and_users() {
        // Variant A
        let mut conn_a = Connection::open_in_memory().unwrap();
        legacy_v1_variant_a(&conn_a);
        initialize_or_migrate(&mut conn_a).unwrap();

        let tags_json: String = conn_a
            .query_row(
                "SELECT tags FROM issues WHERE issue_key = 'PROJ-1'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap();
        assert_eq!(tags, vec!["API".to_string(), "Backend".to_string()]);

        let (summary, tags_json): (String, String) = conn_a
            .query_row(
                "SELECT summary, tags FROM issues WHERE issue_key = 'PROJ-2'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(summary, "Second issue");
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap();
        assert_eq!(tags, vec!["Docs".to_string()]);

        let user_a: (String, String, Option<String>, Option<String>) = conn_a
            .query_row(
                "SELECT id, display_name, email, timezone FROM users WHERE id = 'acc-1'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(user_a.0, "acc-1");
        assert_eq!(user_a.1, "Alice");
        assert_eq!(user_a.2.as_deref(), Some("alice@example.com"));
        assert_eq!(user_a.3.as_deref(), Some("UTC"));

        // Variant B
        let mut conn_b = Connection::open_in_memory().unwrap();
        legacy_v1_variant_b(&conn_b);
        initialize_or_migrate(&mut conn_b).unwrap();

        let tags_json: String = conn_b
            .query_row(
                "SELECT tags FROM issues WHERE issue_key = 'PROJ-9'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap();
        assert_eq!(tags, vec!["Platform".to_string()]);

        let user_b: (String, String, Option<String>, Option<String>) = conn_b
            .query_row(
                "SELECT id, display_name, email, timezone FROM users WHERE id = 'u-b'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .unwrap();
        assert_eq!(user_b.0, "u-b");
        assert_eq!(user_b.1, "Bob");
        assert_eq!(user_b.2.as_deref(), Some("bob@example.com"));
        assert_eq!(user_b.3.as_deref(), Some("Europe/Oslo"));
    }

    #[test]
    fn fresh_db_creates_v2_schema() {
        let mut conn = Connection::open_in_memory().unwrap();

        initialize_or_migrate(&mut conn).unwrap();

        assert_eq!(schema_version(&conn).unwrap(), 3);
        assert!(table_exists(&conn, "worklogs"));
        assert!(table_exists(&conn, "issues"));
        assert!(table_exists(&conn, "users"));
        assert_eq!(columns(&conn, "worklogs"), expected_v2_worklog_columns());
        assert!(!table_exists(&conn, "worklog_tombstones"));
        assert!(!table_exists(&conn, "worklog"));

        // Re-running initialization is a no-op.
        initialize_or_migrate(&mut conn).unwrap();
        assert_eq!(schema_version(&conn).unwrap(), 3);
    }

    #[test]
    fn rejects_unknown_schema_version_with_dev_db_message() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version (version INTEGER PRIMARY KEY);
             INSERT INTO schema_version (version) VALUES (4);",
        )
        .unwrap();

        let err = initialize_or_migrate(&mut conn).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("Unsupported schema version 4"),
            "unexpected error: {message}"
        );
        assert!(message.contains("delete"), "unexpected error: {message}");

        let stored: i32 = conn
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(stored, 4);
    }

    #[test]
    fn migration_is_atomic_on_failure() {
        let mut conn = Connection::open_in_memory().unwrap();
        // Legacy `worklog` has no `started` column, so migration fails mid-transaction.
        conn.execute_batch(
            "CREATE TABLE worklog (id INTEGER PRIMARY KEY, issue_key TEXT);
             INSERT INTO worklog (id, issue_key) VALUES (1, 'PROJ-1');
             CREATE TABLE timer (id INTEGER PRIMARY KEY, issue_key TEXT, started DATETIME);",
        )
        .unwrap();

        let err = initialize_or_migrate(&mut conn).unwrap_err();
        assert!(err.is_storage_error(), "unexpected error: {err}");

        // Transaction rolled back: version still detected as v1, legacy tables intact,
        // no v2 tables or version row were left behind.
        assert_eq!(schema_version(&conn).unwrap(), 1);
        assert!(table_exists(&conn, "worklog"));
        assert!(!table_exists(&conn, "worklogs"));
        assert!(!table_exists(&conn, "issues"));
        assert!(!table_exists(&conn, "users"));
        assert!(!table_exists(&conn, "schema_version"));
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM worklog", [], |row| row.get(0))
            .unwrap();
        assert_eq!(rows, 1);
    }
}

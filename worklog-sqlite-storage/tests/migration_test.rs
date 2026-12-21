//! End-to-end migration tests through `SqliteStorage`:
//! 1. A legacy v1 database file is backed up and migrated to schema v2.
//! 2. An explicit unsupported schema version (dev DB) is rejected with a clear message.

use chrono::Datelike;
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use worklog_sqlite_storage::{SqliteStorage, WorklogStorage};

fn temp_db_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("timesheet_{name}_{}.db", uuid::Uuid::new_v4()))
}

fn sqlite_url(path: &Path) -> String {
    format!("sqlite://{}", path.display())
}

fn backup_files_for(path: &Path) -> Vec<PathBuf> {
    let stem = path.file_stem().unwrap().to_string_lossy().into_owned();
    let prefix = format!("{stem}.backup.");
    let dir = path.parent().unwrap();
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|p| {
            p.extension().is_some_and(|ext| ext == "db")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&prefix))
        })
        .collect()
}

fn cleanup(path: &Path) {
    let _ = std::fs::remove_file(path);
    for backup in backup_files_for(path) {
        let _ = std::fs::remove_file(backup);
    }
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
        params![name],
        |row| row.get(0),
    )
    .unwrap()
}

fn create_legacy_v1(path: &Path) {
    let conn = Connection::open(path).expect("Failed to create legacy database");
    conn.execute_batch(
        r"
        CREATE TABLE user (
            account_id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            email TEXT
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

        INSERT INTO user (account_id, display_name, email)
        VALUES ('acc-1', 'Alice', 'alice@example.com');

        INSERT INTO issue (id, key, summary) VALUES
            (1, 'PROJ-123', 'Implement user authentication'),
            (2, 'PROJ-456', 'Fix memory leak in parser');

        INSERT INTO component (id, name) VALUES
            (1, 'Backend'),
            (2, 'API');

        INSERT INTO issue_component (issue_id, component_id) VALUES
            (1, 1), (1, 2), (2, 1);

        INSERT INTO worklog (
            id, issue_key, issue_id, author, created, updated, started,
            time_spent, time_spent_seconds, comment
        ) VALUES
            (1001, 'PROJ-123', 1, 'Alice',
             '2024-01-15T09:00:00+00:00', '2024-01-15T11:05:00+00:00',
             '2024-01-15T09:00:00+00:00', '2h', 7200, 'Implemented OAuth flow'),
            (1002, 'PROJ-456', 2, 'Alice',
             '2024-01-15T14:00:00+00:00', '2024-01-15T15:00:00+00:00',
             '2024-01-15T14:00:00+00:00', '1h', 3600, 'Fixed parser bug');

        INSERT INTO timer (id, issue_key, created, started, end, synced, comment) VALUES
            (1, 'PROJ-456', '2024-01-17T09:30:00+00:00', '2024-01-17T09:30:00+00:00',
             NULL, 0, 'Writing README'),
            (2, 'PROJ-456', '2024-01-17T11:00:00+00:00', '2024-01-17T11:00:00+00:00',
             '2024-01-17T12:00:00+00:00', 0, 'Code review'),
            (3, 'PROJ-123', '2024-01-17T12:00:00+00:00', '2024-01-17T12:00:00+00:00',
             '2024-01-17T13:00:00+00:00', 1, 'Already synced timer');
        ",
    )
    .expect("Failed to populate legacy v1 database");
}

#[tokio::test]
async fn test_migration_v1_to_v2_through_storage_with_backup() {
    let db_path = temp_db_path("migration_v1_to_v2");
    cleanup(&db_path);
    create_legacy_v1(&db_path);

    let storage = SqliteStorage::from_url(&sqlite_url(&db_path), None)
        .expect("Storage initialization should migrate legacy v1 database");

    // A backup was created before migration.
    let backups = backup_files_for(&db_path);
    assert_eq!(backups.len(), 1, "expected exactly one backup file");
    assert!(backups[0].exists());

    // Repositories can read migrated rows (including parsed timestamps).
    let repo = storage.worklog_repository();
    let all = repo.find_all().await.unwrap();
    assert_eq!(all.len(), 4, "2 mirrors + 2 drafts");

    let mirrors: Vec<_> = all.iter().filter(|e| e.is_mirror()).collect();
    assert_eq!(mirrors.len(), 2);
    for mirror in &mirrors {
        assert_eq!(mirror.started_at.year(), 2024);
        assert!(mirror.stopped_at.is_some());
        assert!(mirror.hidden_at.is_none());
        assert_eq!(mirror.tags.len(), 0);
    }

    let drafts: Vec<_> = all.iter().filter(|e| e.is_draft()).collect();
    assert_eq!(drafts.len(), 2, "active and completed unsynced drafts");
    assert!(drafts
        .iter()
        .any(|e| e.is_active() && e.time_spent_seconds.is_none()));

    drop(storage);

    // Verify raw schema/data
    {
        let conn = Connection::open(&db_path).unwrap();
        let version: i32 = conn
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 2);

        assert!(table_exists(&conn, "worklogs"));
        assert!(table_exists(&conn, "issues"));
        assert!(table_exists(&conn, "users"));
        for legacy in [
            "worklog",
            "timer",
            "issue",
            "component",
            "issue_component",
            "user",
            "worklog_tombstones",
        ] {
            assert!(!table_exists(&conn, legacy), "{legacy} should not exist");
        }

        let provider_ids: Vec<String> = conn
            .prepare("SELECT provider_worklog_id FROM worklogs WHERE provider_worklog_id IS NOT NULL ORDER BY provider_worklog_id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(provider_ids, vec!["1001".to_string(), "1002".to_string()]);

        let synced_timer_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM worklogs WHERE id = 'timer_3'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(synced_timer_rows, 0, "synced timer must not become a draft");

        let tags_json: String = conn
            .query_row(
                "SELECT tags FROM issues WHERE issue_key = 'PROJ-123'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap();
        assert_eq!(tags, vec!["API".to_string(), "Backend".to_string()]);

        let user_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |row| row.get(0))
            .unwrap();
        assert_eq!(user_count, 1);
    }

    // Re-opening is idempotent and does not create another backup.
    let storage2 = SqliteStorage::from_url(&sqlite_url(&db_path), None).unwrap();
    drop(storage2);
    assert_eq!(backup_files_for(&db_path).len(), 1);

    cleanup(&db_path);
}

#[test]
fn test_migration_failure_reports_backup_path_and_keeps_backup() {
    let db_path = temp_db_path("migration_failure_backup");
    cleanup(&db_path);
    {
        let conn = Connection::open(&db_path).unwrap();
        // Legacy `worklog` is missing `started`, so migration fails after backup.
        conn.execute_batch(
            "CREATE TABLE worklog (id INTEGER PRIMARY KEY, issue_key TEXT);
             INSERT INTO worklog (id, issue_key) VALUES (1, 'PROJ-1');",
        )
        .unwrap();
    }

    let Err(err) = SqliteStorage::from_url(&sqlite_url(&db_path), None) else {
        panic!("expected migration failure")
    };
    let message = err.to_string();
    assert!(
        message.contains("Migration failed"),
        "unexpected error: {message}"
    );
    assert!(
        message.contains("Backup saved at"),
        "unexpected error: {message}"
    );
    let backups = backup_files_for(&db_path);
    assert_eq!(backups.len(), 1, "backup must remain for recovery");
    assert!(
        message.contains(&backups[0].display().to_string()),
        "error should name backup path: {message}"
    );

    // Schema was not upgraded by the failed migration.
    let conn = Connection::open(&db_path).unwrap();
    assert!(!table_exists(&conn, "schema_version"));
    assert!(!table_exists(&conn, "worklogs"));
    assert!(table_exists(&conn, "worklog"));
    drop(conn);
    cleanup(&db_path);
}

#[test]
fn test_storage_rejects_dev_schema_version() {
    let db_path = temp_db_path("migration_reject_dev");
    cleanup(&db_path);
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE schema_version (version INTEGER PRIMARY KEY);
             INSERT INTO schema_version (version) VALUES (4);",
        )
        .unwrap();
    }

    let Err(err) = SqliteStorage::from_url(&sqlite_url(&db_path), None) else {
        panic!("expected unsupported schema version error")
    };
    let message = err.to_string();
    assert!(
        message.contains("Unsupported schema version 4"),
        "unexpected error: {message}"
    );
    assert!(message.contains("delete"), "unexpected error: {message}");
    assert_eq!(
        backup_files_for(&db_path).len(),
        0,
        "no backup should be created for a rejected dev database"
    );

    cleanup(&db_path);
}

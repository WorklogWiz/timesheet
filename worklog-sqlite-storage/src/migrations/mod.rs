//! Database migration module
//!
//! This module handles database schema versioning and migrations:
//! - Schema v3: Jira-canonical mirror/draft model with hidden reasons
//! - Legacy v1 (separate `worklog`/`timer` tables) migrates directly to the current schema
//! - v2 databases gain the `hidden_reason` column
//! - Fresh databases are created at the current schema
//! - Unknown explicit schema versions (dev-only intermediates) are rejected

use chrono::Local;
use log::{debug, info};
use rusqlite::{params, Connection, Transaction};
use std::path::{Path, PathBuf};
use worklog_core::WorklogError;

pub mod v1_to_v2;

/// Current schema version
pub const CURRENT_SCHEMA_VERSION: i32 = 3;

/// Initialize or upgrade the database schema
///
/// This function:
/// 1. Checks the current schema version
/// 2. Creates the v2 schema for fresh databases or runs the legacy v1 → v2 migration
/// 3. Updates the schema version
///
/// Backup handling happens in `SqliteStorage::from_url` before this function is
/// called for file-backed v1 databases.
///
/// # Errors
/// Returns error if:
/// - The database has an unsupported explicit schema version
/// - Any migration SQL statement fails (the transaction is rolled back)
pub fn initialize_or_migrate(conn: &mut Connection) -> Result<(), WorklogError> {
    let current_version = schema_version(conn)?;

    if current_version == CURRENT_SCHEMA_VERSION {
        debug!("Database already at version {CURRENT_SCHEMA_VERSION}");
        return Ok(());
    }

    info!("Database migration needed: v{current_version} → v{CURRENT_SCHEMA_VERSION}");

    // Run migrations in a transaction so failures roll back completely.
    let tx = conn
        .transaction()
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    match current_version {
        0 => {
            info!("Creating fresh schema");
            create_v2_schema(&tx)?;
        }
        1 => {
            info!("Migrating legacy v1 schema to current schema (mirror/draft model)");
            v1_to_v2::migrate(&tx)?;
        }
        2 => {
            info!("Migrating schema v2 to v3 (hidden reasons)");
            migrate_v2_to_v3(&tx)?;
        }
        other => {
            return Err(unsupported_version_error(other));
        }
    }

    set_schema_version(&tx, CURRENT_SCHEMA_VERSION)?;
    tx.commit()
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    info!("Migration complete: now at v{CURRENT_SCHEMA_VERSION}");
    Ok(())
}

/// Get the current schema version
///
/// Returns:
/// - `1` when there is no `schema_version` table but a legacy `worklog` table exists
/// - `0` when there is no `schema_version` table and no legacy `worklog` table (fresh DB)
/// - the stored version when a `schema_version` table exists
///
/// Explicit versions other than 2 or `CURRENT_SCHEMA_VERSION` are rejected with a
/// clear message telling the user to delete their dev database.
///
/// # Errors
/// Returns `WorklogError::StorageError` if the version cannot be read or is unsupported.
pub fn schema_version(conn: &Connection) -> Result<i32, WorklogError> {
    let table_exists: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='schema_version'",
            [],
            |row| row.get(0),
        )
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    if !table_exists {
        let legacy_schema_exists: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='worklog'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| WorklogError::StorageError(e.to_string()))?;

        return Ok(i32::from(legacy_schema_exists));
    }

    let version: i32 = conn
        .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    if version != CURRENT_SCHEMA_VERSION && version != 2 {
        return Err(unsupported_version_error(version));
    }

    Ok(version)
}

fn unsupported_version_error(version: i32) -> WorklogError {
    WorklogError::StorageError(format!(
        "Unsupported schema version {version}; this database appears to be from a dev build — delete it to recreate the schema"
    ))
}

/// Set the schema version
fn set_schema_version(conn: &Transaction, version: i32) -> Result<(), WorklogError> {
    conn.execute(
        "CREATE TABLE IF NOT EXISTS schema_version (version INTEGER PRIMARY KEY)",
        [],
    )
    .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    conn.execute("DELETE FROM schema_version", [])
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;
    conn.execute(
        "INSERT INTO schema_version (version) VALUES (?1)",
        params![version],
    )
    .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    Ok(())
}

/// Create the v2 (mirror/draft) schema from scratch.
///
/// Used both for fresh databases and by the legacy v1 → v2 migration.
pub(crate) fn create_v2_schema(conn: &Connection) -> Result<(), WorklogError> {
    conn.execute(
        r"
        CREATE TABLE IF NOT EXISTS worklogs (
            id TEXT PRIMARY KEY,
            issue_key TEXT,
            started_at DATETIME NOT NULL,
            stopped_at DATETIME,
            time_spent_seconds INTEGER,
            comment TEXT,
            tags TEXT DEFAULT '[]',
            provider_worklog_id TEXT,
            hidden_at DATETIME,
            hidden_reason TEXT,
            created_at DATETIME NOT NULL,
            updated_at DATETIME NOT NULL
        )
        ",
        [],
    )
    .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    conn.execute(
        r"
        CREATE TABLE IF NOT EXISTS issues (
            issue_key TEXT PRIMARY KEY,
            summary TEXT NOT NULL,
            description TEXT,
            tags TEXT DEFAULT '[]',
            provider_id TEXT,
            created_at DATETIME NOT NULL,
            updated_at DATETIME NOT NULL
        )
        ",
        [],
    )
    .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    conn.execute(
        r"
        CREATE TABLE IF NOT EXISTS users (
            id TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            email TEXT,
            timezone TEXT,
            created_at DATETIME NOT NULL,
            updated_at DATETIME NOT NULL
        )
        ",
        [],
    )
    .map_err(|e| WorklogError::StorageError(e.to_string()))?;

    for sql in [
        "CREATE INDEX IF NOT EXISTS idx_worklogs_issue_key ON worklogs(issue_key)",
        "CREATE INDEX IF NOT EXISTS idx_worklogs_started_at ON worklogs(started_at)",
        "CREATE INDEX IF NOT EXISTS idx_worklogs_provider_worklog_id ON worklogs(provider_worklog_id)",
        "CREATE INDEX IF NOT EXISTS idx_worklogs_hidden_at ON worklogs(hidden_at)",
    ] {
        conn.execute(sql, [])
            .map_err(|e| WorklogError::StorageError(e.to_string()))?;
    }

    Ok(())
}

/// Upgrade v2 databases by adding the `hidden_reason` column.
fn migrate_v2_to_v3(conn: &Transaction) -> Result<(), WorklogError> {
    conn.execute("ALTER TABLE worklogs ADD COLUMN hidden_reason TEXT", [])
        .map_err(|e| WorklogError::StorageError(e.to_string()))?;
    Ok(())
}

/// Create a consistent online backup of the database.
///
/// Uses `SQLite`'s `VACUUM INTO`, which snapshots committed data (including
/// rows still in the WAL) through a fresh connection instead of copying the
/// database file. Backup filename:
/// `database_name.backup.YYYY-MM-DD_HH-MM-SS.mmm.db` (with a numeric suffix if
/// that name already exists). Returns the backup path, or `None` when there is
/// no database file yet.
#[allow(clippy::missing_errors_doc)]
pub fn create_backup(db_path: &Path) -> Result<Option<PathBuf>, WorklogError> {
    if !db_path.exists() {
        debug!("No database to backup");
        return Ok(None);
    }

    let stem = db_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| WorklogError::StorageError("Invalid database path".to_string()))?;
    let timestamp = Local::now().format("%Y-%m-%d_%H-%M-%S%.3f");
    let mut backup_path = db_path.with_file_name(format!("{stem}.backup.{timestamp}.db"));
    let mut suffix = 1_u32;
    while backup_path.exists() {
        backup_path = db_path.with_file_name(format!("{stem}.backup.{timestamp}-{suffix}.db"));
        suffix += 1;
    }

    info!("Creating backup: {}", backup_path.display());
    let conn = Connection::open(db_path).map_err(|e| {
        WorklogError::StorageError(format!("Failed to open database for backup: {e}"))
    })?;
    let _ = conn.busy_timeout(std::time::Duration::from_secs(5));
    let target = backup_path.to_string_lossy().into_owned();
    conn.execute("VACUUM INTO ?1", params![target])
        .map_err(|e| WorklogError::StorageError(format!("Failed to create backup: {e}")))?;

    Ok(Some(backup_path))
}

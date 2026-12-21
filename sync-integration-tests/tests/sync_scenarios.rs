//! End-to-end sync scenarios against a mock Jira server (mockito).
//!
//! These tests exercise the real `SyncService` -> `JiraAdapter` -> HTTP stack
//! starting from a migrated legacy v1 database, and assert at the wire level
//! that refresh and draft upload never issue mutating requests they must not:
//! - refresh never issues POST, PUT, or DELETE;
//! - `push_drafts` only POSTs (never PUT or DELETE).

use chrono::{DateTime, Duration, SecondsFormat, Utc};
use jira::{Credentials, Jira};
use mockito::{Matcher, Server};
use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use worklog_core::domain::WorklogEntry;
use worklog_core::services::SyncService;
use worklog_core::WorklogStorage;
use worklog_jira_adapter::JiraAdapter;
use worklog_sqlite_storage::SqliteStorage;

const ACCOUNT_ID: &str = "user-123";
const MY_SELF_JSON: &str = r#"{"self":"http://example.com/user","accountId":"user-123","emailAddress":"user@example.com","displayName":"Test User","timeZone":"UTC"}"#;

struct FixtureTimes {
    mirror_start: DateTime<Utc>,
    mirror_end: DateTime<Utc>,
    draft_start: DateTime<Utc>,
    draft_end: DateTime<Utc>,
}

fn temp_db_path(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    std::env::temp_dir().join(format!(
        "timesheet_sync_it_{name}_{}_{nanos}.db",
        std::process::id()
    ))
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

fn sqlite_url(path: &Path) -> String {
    format!("sqlite://{}", path.display())
}

/// Create a legacy v1 database with one synced worklog mirror and one
/// completed unsynced timer, both with recent timestamps so they fall inside
/// the default 30-day refresh window.
fn create_legacy_v1(path: &Path) -> FixtureTimes {
    let now = Utc::now();
    let mirror_start = now - Duration::days(2);
    let mirror_end = mirror_start + Duration::hours(1);
    let draft_start = now - Duration::hours(6);
    let draft_end = draft_start + Duration::minutes(30);

    let conn = Connection::open(path).expect("create legacy database");
    conn.execute_batch(
        r"
        CREATE TABLE worklog (
            id INTEGER PRIMARY KEY,
            issue_key TEXT,
            started DATETIME,
            time_spent_seconds INTEGER,
            comment TEXT,
            created DATETIME,
            updated DATETIME
        );
        CREATE TABLE timer (
            id INTEGER PRIMARY KEY,
            issue_key TEXT,
            started DATETIME,
            end DATETIME,
            synced INTEGER,
            comment TEXT,
            created DATETIME
        );
        ",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO worklog (id, issue_key, started, time_spent_seconds, comment, created, updated)
         VALUES (?1, 'PROJ-1', ?2, 3600, 'Legacy mirror work', ?2, ?3)",
        params![
            501_i64,
            mirror_start.to_rfc3339_opts(SecondsFormat::Secs, false),
            mirror_end.to_rfc3339_opts(SecondsFormat::Secs, false),
        ],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO timer (id, issue_key, started, end, synced, comment, created)
         VALUES (?1, 'PROJ-2', ?2, ?3, 0, 'Unsynced timer', ?2)",
        params![
            2_i64,
            draft_start.to_rfc3339_opts(SecondsFormat::Secs, false),
            draft_end.to_rfc3339_opts(SecondsFormat::Secs, false),
        ],
    )
    .unwrap();

    FixtureTimes {
        mirror_start,
        mirror_end,
        draft_start,
        draft_end,
    }
}

fn worklog_json(
    id: &str,
    started: DateTime<Utc>,
    updated: DateTime<Utc>,
    seconds: i32,
    comment: &str,
) -> String {
    serde_json::json!({
        "id": id,
        "author": {
            "accountId": ACCOUNT_ID,
            "displayName": "Test User",
            "emailAddress": "user@example.com"
        },
        "created": started.to_rfc3339_opts(SecondsFormat::Secs, true),
        "updated": updated.to_rfc3339_opts(SecondsFormat::Secs, true),
        "started": started.to_rfc3339_opts(SecondsFormat::Secs, true),
        "timeSpent": "1h",
        "timeSpentSeconds": seconds,
        "issueId": "10001",
        "comment": comment
    })
    .to_string()
}

fn worklogs_page(start_at: usize, max_results: usize, total: usize, worklogs: &[String]) -> String {
    serde_json::json!({
        "startAt": start_at,
        "maxResults": max_results,
        "total": total,
        "worklogs": worklogs.iter().map(|w| serde_json::from_str::<serde_json::Value>(w).unwrap()).collect::<Vec<_>>()
    })
    .to_string()
}

fn worklog_path(issue_key: &str) -> Matcher {
    Matcher::Regex(format!(
        r"^/rest/api/latest/issue/{issue_key}/worklog(\?.*)?$"
    ))
}

fn build_sync(storage: &SqliteStorage, server_url: &str) -> SyncService {
    let jira = Jira::new(
        server_url,
        Credentials::Basic("user@example.com".to_string(), "token".to_string()),
    )
    .unwrap();
    SyncService::new(
        storage.worklog_repository(),
        storage.issue_repository(),
        Arc::new(JiraAdapter::new(jira)),
    )
}

async fn mock_myself(server: &mut Server) {
    server
        .mock("GET", "/rest/api/latest/myself")
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(MY_SELF_JSON)
        .create_async()
        .await;
}

async fn mock_recently_worked_issues_empty(server: &mut Server) {
    server
        .mock(
            "GET",
            Matcher::Regex(r"^/rest/api/latest/search/jql(\?.*)?$".to_string()),
        )
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(r#"{"issues":[],"nextPageToken":null}"#)
        .create_async()
        .await;
}

async fn forbid_remote_mutation(server: &mut Server) -> Vec<mockito::Mock> {
    let mut mocks = Vec::new();
    for method in ["DELETE", "PUT"] {
        mocks.push(
            server
                .mock(method, Matcher::Any)
                .with_status(500)
                .expect(0)
                .create_async()
                .await,
        );
    }
    mocks
}

async fn assert_forbidden(mocks: Vec<mockito::Mock>) {
    for mock in mocks {
        mock.assert_async().await;
    }
}

#[tokio::test]
async fn sync_service_constructs_against_v2_storage() {
    let storage = SqliteStorage::from_url("sqlite://:memory:", None).unwrap();
    let worklog_repo = storage.worklog_repository();
    let issue_repo = storage.issue_repository();

    // Fresh storage uses the v2 schema and can persist a draft.
    let draft = WorklogEntry::start_now(Some("BTS-1".to_string()), Some("draft".to_string()));
    let id = worklog_repo.add(&draft).await.unwrap();
    let loaded = worklog_repo.find_by_id(&id).await.unwrap().unwrap();
    assert!(loaded.is_draft());

    let jira = Jira::new(
        "http://localhost",
        Credentials::Basic("test@example.com".to_string(), "token".to_string()),
    )
    .unwrap();
    let _sync = SyncService::new(worklog_repo, issue_repo, Arc::new(JiraAdapter::new(jira)));
}

#[tokio::test]
async fn legacy_v1_refresh_is_read_only_and_keeps_mirror_visible() {
    let db_path = temp_db_path("refresh");
    cleanup(&db_path);
    let times = create_legacy_v1(&db_path);
    let mut server = Server::new_async().await;
    let storage = SqliteStorage::from_url(&sqlite_url(&db_path), None).unwrap();

    let no_post = server
        .mock("POST", Matcher::Any)
        .with_status(500)
        .expect(0)
        .create_async()
        .await;
    let forbidden = forbid_remote_mutation(&mut server).await;
    mock_recently_worked_issues_empty(&mut server).await;
    mock_myself(&mut server).await;
    server
        .mock("GET", worklog_path("PROJ-1"))
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklogs_page(
            0,
            5000,
            1,
            &[worklog_json(
                "501",
                times.mirror_start,
                times.mirror_end,
                3600,
                "Legacy mirror work",
            )],
        ))
        .create_async()
        .await;
    server
        .mock("GET", worklog_path("PROJ-2"))
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklogs_page(0, 5000, 0, &[]))
        .create_async()
        .await;

    let sync = build_sync(&storage, &server.url());
    let result = sync.refresh(Some(30)).await.unwrap();

    assert!(result.fetch_errors.is_empty(), "{:?}", result.fetch_errors);
    assert_eq!(result.added, 0);
    assert_eq!(result.hidden_remote_removed, 0);

    let repo = storage.worklog_repository();
    let mirror = repo
        .find_by_provider_id("501")
        .await
        .unwrap()
        .expect("existing mirror must stay visible");
    assert_eq!(mirror.id.as_deref(), Some("worklog_501"));
    assert_eq!(mirror.issue_key.as_deref(), Some("PROJ-1"));
    assert!(mirror.is_mirror());
    assert!(!mirror.is_hidden());

    let draft = repo
        .find_by_id("timer_2")
        .await
        .unwrap()
        .expect("unsynced timer draft must remain");
    assert!(draft.is_draft());
    assert_eq!(draft.issue_key.as_deref(), Some("PROJ-2"));

    no_post.assert_async().await;
    assert_forbidden(forbidden).await;
    drop(storage);
    cleanup(&db_path);
}

#[tokio::test]
async fn legacy_v1_push_drafts_uploads_unsynced_timer_without_delete() {
    let db_path = temp_db_path("push");
    cleanup(&db_path);
    let times = create_legacy_v1(&db_path);
    let mut server = Server::new_async().await;
    let storage = SqliteStorage::from_url(&sqlite_url(&db_path), None).unwrap();

    let forbidden = forbid_remote_mutation(&mut server).await;
    mock_myself(&mut server).await;
    server
        .mock("GET", worklog_path("PROJ-2"))
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklogs_page(0, 5000, 0, &[]))
        .create_async()
        .await;
    let posted = server
        .mock("POST", "/rest/api/latest/issue/PROJ-2/worklog")
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklog_json(
            "9001",
            times.draft_start,
            times.draft_end,
            1800,
            "Uploaded draft",
        ))
        .expect(1)
        .create_async()
        .await;

    let sync = build_sync(&storage, &server.url());
    let result = sync.push_drafts(&[]).await.unwrap();

    assert!(result.fetch_errors.is_empty(), "{:?}", result.fetch_errors);
    assert!(
        result.upload_errors.is_empty(),
        "{:?}",
        result.upload_errors
    );
    assert_eq!(result.uploaded, 1);
    assert_eq!(result.skipped.len(), 0);

    let repo = storage.worklog_repository();
    let uploaded = repo
        .find_by_provider_id("9001")
        .await
        .unwrap()
        .expect("uploaded draft must become a mirror");
    assert_eq!(uploaded.id.as_deref(), Some("timer_2"));
    assert_eq!(uploaded.issue_key.as_deref(), Some("PROJ-2"));
    assert!(uploaded.is_mirror());
    let existing = repo
        .find_by_provider_id("501")
        .await
        .unwrap()
        .expect("existing mirror must remain untouched");
    assert_eq!(existing.id.as_deref(), Some("worklog_501"));
    let all = repo.find_all_including_hidden().await.unwrap();
    assert_eq!(all.len(), 2, "no duplicate rows created");

    posted.assert_async().await;
    assert_forbidden(forbidden).await;
    drop(storage);
    cleanup(&db_path);
}

#[tokio::test]
async fn legacy_v1_refresh_then_push_end_to_end() {
    let db_path = temp_db_path("end_to_end");
    cleanup(&db_path);
    let times = create_legacy_v1(&db_path);
    let mut server = Server::new_async().await;
    let storage = SqliteStorage::from_url(&sqlite_url(&db_path), None).unwrap();

    let forbidden = forbid_remote_mutation(&mut server).await;
    mock_recently_worked_issues_empty(&mut server).await;
    mock_myself(&mut server).await;
    server
        .mock("GET", worklog_path("PROJ-1"))
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklogs_page(
            0,
            5000,
            1,
            &[worklog_json(
                "501",
                times.mirror_start,
                times.mirror_end,
                3600,
                "Legacy mirror work",
            )],
        ))
        .expect(1)
        .create_async()
        .await;
    server
        .mock("GET", worklog_path("PROJ-2"))
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklogs_page(0, 5000, 0, &[]))
        .create_async()
        .await;
    let posted = server
        .mock("POST", "/rest/api/latest/issue/PROJ-2/worklog")
        .with_status(200)
        .with_header("content-type", "application/json")
        .with_body(worklog_json(
            "9001",
            times.draft_start,
            times.draft_end,
            1800,
            "Uploaded draft",
        ))
        .expect(1)
        .create_async()
        .await;

    let sync = build_sync(&storage, &server.url());
    let refresh = sync.refresh(Some(30)).await.unwrap();
    assert!(
        refresh.fetch_errors.is_empty(),
        "{:?}",
        refresh.fetch_errors
    );
    assert_eq!(refresh.added, 0);
    assert_eq!(refresh.hidden_remote_removed, 0);

    let push = sync.push_drafts(&[]).await.unwrap();
    assert!(push.fetch_errors.is_empty(), "{:?}", push.fetch_errors);
    assert!(push.upload_errors.is_empty(), "{:?}", push.upload_errors);
    assert_eq!(push.uploaded, 1);

    let repo = storage.worklog_repository();
    let mirror = repo
        .find_by_provider_id("501")
        .await
        .unwrap()
        .expect("mirror must stay visible after refresh and push");
    assert_eq!(mirror.id.as_deref(), Some("worklog_501"));
    assert!(!mirror.is_hidden());
    let uploaded = repo
        .find_by_provider_id("9001")
        .await
        .unwrap()
        .expect("timer draft must upload");
    assert_eq!(uploaded.id.as_deref(), Some("timer_2"));
    let all = repo.find_all_including_hidden().await.unwrap();
    assert_eq!(
        all.len(),
        2,
        "one mirror + one uploaded draft, no duplicates"
    );

    posted.assert_async().await;
    assert_forbidden(forbidden).await;
    drop(storage);
    cleanup(&db_path);
}

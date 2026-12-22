//! Jira adapter implementation

use crate::conversions;
use async_trait::async_trait;
use jira::{Credentials, Jira};
use log::debug;
use std::collections::HashMap;
use std::sync::Arc;
use worklog_core::{
    traits::IssueTrackerClient, Issue, User, WorklogEntry, WorklogError, WorklogResult,
};

/// Jira implementation of `IssueTrackerClient`
///
/// This adapter bridges the generic worklog domain with Jira's specific API,
/// handling type conversions and API communication.
pub struct JiraAdapter {
    client: Arc<Jira>,
    projects: Vec<String>,
}

impl JiraAdapter {
    /// Create a new Jira adapter from a Jira client
    #[must_use]
    pub fn new(client: Jira) -> Self {
        Self {
            client: Arc::new(client),
            projects: Vec::new(),
        }
    }

    /// Create a new Jira adapter from configuration
    ///
    /// # Arguments
    /// * `base_url` - Jira base URL (e.g., "<https://your-domain.atlassian.net>")
    /// * `username` - Jira username/email
    /// * `token` - Jira API token
    ///
    /// # Errors
    /// Returns error if the Jira client cannot be created
    pub fn from_config(
        base_url: impl AsRef<str>,
        username: impl Into<String>,
        token: impl Into<String>,
    ) -> WorklogResult<Self> {
        let credentials = Credentials::Basic(username.into(), token.into());
        let client = Jira::new(base_url.as_ref(), credentials)
            .map_err(|e| WorklogError::ConfigError(format!("Failed to create Jira client: {e}")))?;

        Ok(Self::new(client))
    }

    /// Get a reference to the underlying Jira client
    ///
    /// This is useful for Jira-specific operations not covered by the generic trait.
    #[must_use]
    pub fn client(&self) -> &Jira {
        &self.client
    }

    /// Test Jira connection with credentials
    ///
    /// This method tests the connection without creating a full adapter instance.
    ///
    /// # Arguments
    /// * `base_url` - Jira base URL
    /// * `username` - Jira username/email
    /// * `token` - Jira API token
    ///
    /// # Returns
    /// The display name of the connected user on success
    ///
    /// # Errors
    /// Returns error if connection fails or credentials are invalid
    pub async fn test_connection(
        base_url: impl AsRef<str>,
        username: impl Into<String>,
        token: impl Into<String>,
    ) -> WorklogResult<String> {
        let credentials = Credentials::Basic(username.into(), token.into());
        let client = Jira::new(base_url.as_ref(), credentials)
            .map_err(|e| WorklogError::ConfigError(format!("Failed to create Jira client: {e}")))?;

        let user = client
            .get_current_user()
            .await
            .map_err(|e| WorklogError::AuthenticationError(format!("Connection failed: {e}")))?;

        Ok(user.display_name)
    }

    /// List all Jira projects visible to the authenticated user.
    ///
    /// Private projects are excluded (Jira filters them server-side and they
    /// are filtered again defensively) and the result is sorted by project key.
    ///
    /// # Errors
    /// Returns an error if the Jira project search request fails.
    pub async fn list_projects(&self) -> WorklogResult<Vec<(String, String)>> {
        let projects = self.client.get_projects(Vec::new()).await.map_err(|e| {
            WorklogError::IssueTrackerError(format!("Failed to fetch projects: {e}"))
        })?;

        let mut projects: Vec<(String, String)> = projects
            .into_iter()
            .filter(|project| !project.is_private)
            .map(|project| (project.key, project.name))
            .collect();
        projects.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(projects)
    }
}

#[async_trait]
impl IssueTrackerClient for JiraAdapter {
    fn from_url(url: &str, config: &HashMap<String, String>) -> WorklogResult<Self> {
        // Parse Jira URL (e.g., "jira://company.atlassian.net")
        if !url.starts_with("jira://") {
            return Err(WorklogError::ConfigError(format!(
                "Invalid Jira URL format: {url}. Expected format: jira://company.atlassian.net"
            )));
        }

        let base_url = url.strip_prefix("jira://").unwrap();

        // Extract required config
        let username = config.get("username").ok_or_else(|| {
            WorklogError::ConfigError("Missing 'username' in Jira config".to_string())
        })?;

        let token = config.get("token").ok_or_else(|| {
            WorklogError::ConfigError("Missing 'token' in Jira config".to_string())
        })?;

        // Build full HTTPS URL
        let full_url = if base_url.starts_with("http://") || base_url.starts_with("https://") {
            base_url.to_string()
        } else {
            format!("https://{base_url}")
        };

        // Create Jira client
        let credentials = Credentials::Basic(username.clone(), token.clone());
        let client = Jira::new(&full_url, credentials)
            .map_err(|e| WorklogError::ConfigError(format!("Failed to create Jira client: {e}")))?;

        let projects = config
            .get("projects")
            .map_or_else(Vec::new, |raw| parse_project_keys(raw));

        Ok(Self {
            client: Arc::new(client),
            projects,
        })
    }

    fn tracker_name(&self) -> &'static str {
        "Jira"
    }

    async fn get_issue(&self, key: &str) -> WorklogResult<Issue> {
        debug!("Fetching Jira issue: {key}");

        let issue_key = jira::models::core::IssueKey::new(key);
        let jira_issue = self
            .client
            .get_issue_summary(&issue_key)
            .await
            .map_err(|e| {
                WorklogError::IssueTrackerError(format!("Failed to fetch issue {key}: {e}"))
            })?;

        Ok(conversions::issue_from_jira(&jira_issue))
    }

    async fn search_issues(&self, query: &str, limit: usize) -> WorklogResult<Vec<Issue>> {
        debug!("Searching Jira with JQL: {query}");

        // For Jira, the query is JQL (Jira Query Language)
        let jira_issues = self
            .client
            .fetch_with_jql(query, vec!["key", "summary"])
            .await
            .map_err(|e| {
                WorklogError::IssueTrackerError(format!("Failed to search issues: {e}"))
            })?;

        // Take only the requested limit
        let issues: Vec<Issue> = jira_issues
            .iter()
            .take(limit)
            .map(conversions::issue_from_jira)
            .collect();

        debug!("Found {} issues", issues.len());
        Ok(issues)
    }

    async fn sync_worklog(&self, entry: &WorklogEntry) -> WorklogResult<String> {
        debug!("Syncing worklog entry to Jira: {:?}", entry.id);

        // Validation
        if entry.is_active() {
            return Err(WorklogError::CannotSync(
                "Cannot sync active worklog entry (timer still running)".to_string(),
            ));
        }

        let issue_key = entry.issue_key.as_ref().ok_or_else(|| {
            WorklogError::CannotSync("Worklog entry has no issue_key".to_string())
        })?;

        let time_spent_seconds = entry.time_spent_seconds.ok_or_else(|| {
            WorklogError::CannotSync("Worklog entry has no time_spent_seconds".to_string())
        })?;

        // Create worklog in Jira
        let jira_worklog = self
            .client
            .insert_worklog(
                issue_key,
                entry.started_at,
                time_spent_seconds,
                entry.comment.as_deref().unwrap_or(""),
            )
            .await
            .map_err(|e| {
                WorklogError::IssueTrackerError(format!("Failed to create worklog in Jira: {e}"))
            })?;

        debug!("Created Jira worklog: {}", jira_worklog.id);
        Ok(jira_worklog.id)
    }

    async fn update_worklog(&self, entry: &WorklogEntry) -> WorklogResult<()> {
        debug!("Updating worklog entry in Jira: {:?}", entry.id);

        // Validation before any Jira mutation
        if entry.is_active() {
            return Err(WorklogError::CannotSync(
                "Cannot update active worklog entry (timer still running)".to_string(),
            ));
        }

        let issue_key = entry.issue_key.as_ref().ok_or_else(|| {
            WorklogError::CannotSync("Worklog entry has no issue_key".to_string())
        })?;

        let worklog_id = entry.provider_worklog_id.as_ref().ok_or_else(|| {
            WorklogError::CannotSync("Worklog entry has no provider_worklog_id".to_string())
        })?;

        let time_spent_seconds = entry.time_spent_seconds.ok_or_else(|| {
            WorklogError::CannotSync("Worklog entry has no time_spent_seconds".to_string())
        })?;

        if time_spent_seconds <= 0 {
            return Err(WorklogError::ValidationError(
                "Worklog entry duration must be positive".to_string(),
            ));
        }

        self.client
            .update_worklog(
                issue_key,
                worklog_id,
                entry.started_at,
                time_spent_seconds,
                entry.comment.as_deref().unwrap_or(""),
            )
            .await
            .map_err(|e| match e {
                jira::JiraError::NotFound(_) => WorklogError::RemoteNotFound {
                    issue_key: issue_key.clone(),
                    worklog_id: worklog_id.clone(),
                },
                other => WorklogError::IssueTrackerError(format!(
                    "Failed to update worklog in Jira: {other}"
                )),
            })?;

        debug!("Updated Jira worklog {worklog_id} on issue {issue_key}");
        Ok(())
    }

    async fn get_current_user(&self) -> WorklogResult<User> {
        debug!("Fetching current Jira user");

        let jira_user = self.client.get_current_user().await.map_err(|e| {
            WorklogError::AuthenticationError(format!("Failed to fetch current user: {e}"))
        })?;

        Ok(conversions::user_from_jira(jira_user))
    }

    async fn check_connection(&self) -> WorklogResult<bool> {
        debug!("Checking Jira connection");

        match self.client.get_current_user().await {
            Ok(_) => {
                debug!("Jira connection successful");
                Ok(true)
            }
            Err(e) => Err(WorklogError::IssueTrackerError(format!(
                "Jira connection failed: {e}"
            ))),
        }
    }

    async fn search_issues_in_project(
        &self,
        project_key: &str,
        all_users: Option<bool>,
    ) -> WorklogResult<Vec<Issue>> {
        debug!("Searching issues in project: {project_key} (all_users filter: {all_users:?})");

        let jira_issues = self
            .client
            .get_issue_summaries(&[project_key], &[], all_users)
            .await
            .map_err(|e| {
                WorklogError::IssueTrackerError(format!("Failed to search issues: {e}"))
            })?;

        Ok(jira_issues
            .iter()
            .map(conversions::issue_from_jira)
            .collect())
    }

    async fn get_worklogs_for_issue(
        &self,
        issue_key: &str,
        since: chrono::DateTime<chrono::Utc>,
    ) -> WorklogResult<Vec<WorklogEntry>> {
        debug!("Fetching worklogs for {issue_key} since {since}");

        // Convert UTC to Local for Jira client
        let since_local = chrono::DateTime::<chrono::Local>::from(since);

        // Get worklogs from Jira (filtered for current user)
        let jira_worklogs = self
            .client
            .get_work_logs_for_current_user(issue_key, Some(since_local))
            .await
            .map_err(|e| match e {
                jira::JiraError::NotFound(_) => WorklogError::IssueNotFound(issue_key.to_string()),
                other => {
                    WorklogError::IssueTrackerError(format!("Failed to fetch worklogs: {other}"))
                }
            })?;

        debug!("Retrieved {} worklogs from Jira", jira_worklogs.len());

        // Convert Jira worklogs to WorklogEntry format
        let mut entries = Vec::new();
        for jira_wl in jira_worklogs {
            let started_local = jira_wl.started.with_timezone(&chrono::Local);
            let stopped_local = (jira_wl.started
                + chrono::Duration::seconds(i64::from(jira_wl.timeSpentSeconds)))
            .with_timezone(&chrono::Local);

            let created_local = jira_wl.created.with_timezone(&chrono::Local);
            let updated_local = jira_wl.updated.with_timezone(&chrono::Local);

            let entry = WorklogEntry {
                id: None, // Will be assigned by local DB
                issue_key: Some(issue_key.to_string()),
                started_at: started_local,
                stopped_at: Some(stopped_local),
                time_spent_seconds: Some(jira_wl.timeSpentSeconds),
                comment: jira_wl.comment,
                tags: vec![],
                provider_worklog_id: Some(jira_wl.id),
                hidden_at: None,
                hidden_reason: None,
                created_at: created_local,
                updated_at: updated_local, // Use Jira's updated timestamp
            };
            entries.push(entry);
        }

        debug!("Converted to {} WorklogEntry objects", entries.len());
        Ok(entries)
    }

    async fn delete_worklog(&self, issue_key: &str, worklog_id: &str) -> WorklogResult<()> {
        debug!("Deleting worklog {worklog_id} from issue {issue_key}");

        self.client
            .delete_worklog(issue_key.to_string(), worklog_id.to_string())
            .await
            .map_err(|e| match e {
                jira::JiraError::NotFound(_) => WorklogError::RemoteNotFound {
                    issue_key: issue_key.to_string(),
                    worklog_id: worklog_id.to_string(),
                },
                other => {
                    WorklogError::IssueTrackerError(format!("Failed to delete worklog: {other}"))
                }
            })?;

        Ok(())
    }

    async fn get_recently_worked_issues(&self) -> WorklogResult<Vec<Issue>> {
        let jql = recently_worked_issues_jql(&self.projects);

        let jira_issues = self
            .client
            .fetch_with_jql::<jira::models::issue::IssueSummary>(&jql, vec!["key", "summary"])
            .await
            .map_err(|e| WorklogError::IssueTrackerError(format!("JQL query failed: {e}")))?;

        // Convert Jira IssueSummary to worklog_core::Issue
        let issues = jira_issues
            .into_iter()
            .map(|summary| conversions::issue_from_jira(&summary))
            .collect();

        Ok(issues)
    }
}

fn parse_project_keys(raw: &str) -> Vec<String> {
    let mut projects = Vec::new();
    for part in raw.split(',') {
        let key = part.trim().to_uppercase();
        if !key.is_empty() && !projects.contains(&key) {
            projects.push(key);
        }
    }
    projects
}

fn recently_worked_issues_jql(projects: &[String]) -> String {
    let mut jql = "worklogAuthor = currentUser()".to_string();
    if !projects.is_empty() {
        jql.push_str(" AND project in (");
        jql.push_str(&projects.join(", "));
        jql.push(')');
    }
    jql.push_str(" ORDER BY updated DESC");
    jql
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Local, TimeZone};
    use mockito::{Matcher, Server};

    fn worklog_json(time_spent_seconds: i32, comment: &str) -> String {
        format!(
            r#"{{
                "id": "wl-1",
                "author": {{
                    "accountId": "user123",
                    "displayName": "Test User",
                    "emailAddress": "user@example.com"
                }},
                "created": "2024-01-15T10:00:00.000+0000",
                "updated": "2024-01-15T10:00:00.000+0000",
                "started": "2024-01-15T09:00:00.000+0000",
                "timeSpent": "1h 30m",
                "timeSpentSeconds": {time_spent_seconds},
                "issueId": "12345",
                "comment": "{comment}"
            }}"#
        )
    }

    fn stopped_entry(
        issue_key: Option<&str>,
        provider_worklog_id: Option<&str>,
        time_spent_seconds: Option<i32>,
    ) -> WorklogEntry {
        let started = Local.with_ymd_and_hms(2024, 1, 15, 9, 0, 0).unwrap();
        WorklogEntry {
            id: Some("local-1".to_string()),
            issue_key: issue_key.map(str::to_string),
            started_at: started,
            stopped_at: Some(started + Duration::seconds(3600)),
            time_spent_seconds,
            comment: Some("Updated work".to_string()),
            tags: vec![],
            provider_worklog_id: provider_worklog_id.map(str::to_string),
            hidden_at: None,
            hidden_reason: None,
            created_at: started,
            updated_at: started,
        }
    }

    fn test_adapter(url: &str) -> JiraAdapter {
        let client = Jira::new(
            url,
            Credentials::Basic("user@example.com".to_string(), "token".to_string()),
        )
        .unwrap();
        JiraAdapter::new(client)
    }

    #[test]
    fn test_recently_worked_issues_jql_projects_filter() {
        assert_eq!(
            recently_worked_issues_jql(&[]),
            "worklogAuthor = currentUser() ORDER BY updated DESC"
        );
        assert_eq!(
            recently_worked_issues_jql(&["TIME".to_string(), "BTS".to_string()]),
            "worklogAuthor = currentUser() AND project in (TIME, BTS) ORDER BY updated DESC"
        );
        assert_eq!(
            parse_project_keys(" time, BTS ,, TIME "),
            vec!["TIME".to_string(), "BTS".to_string()]
        );
        assert!(parse_project_keys("  ,  ").is_empty());
    }

    #[tokio::test]
    async fn test_update_worklog_sends_put_and_maps_404() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let started = Local.with_ymd_and_hms(2024, 1, 15, 9, 0, 0).unwrap();
        let expected_started = started.format("%Y-%m-%dT%H:%M:%S.%3f%z").to_string();

        let success = server
            .mock("PUT", "/rest/api/latest/issue/ISSUE-1/worklog/wl-1")
            .match_body(Matcher::PartialJsonString(format!(
                r#"{{"timeSpentSeconds": 5400, "comment": "Updated work", "started": "{expected_started}"}}"#
            )))
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(worklog_json(5400, "Updated work"))
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let entry = stopped_entry(Some("ISSUE-1"), Some("wl-1"), Some(5400));
        adapter.update_worklog(&entry).await.unwrap();
        success.assert_async().await;

        let not_found = server
            .mock("PUT", "/rest/api/latest/issue/ISSUE-1/worklog/wl-missing")
            .with_status(404)
            .with_header("content-type", "application/json")
            .with_body(r#"{"errorMessages":["Worklog not found"],"errors":{}}"#)
            .create_async()
            .await;

        let missing = stopped_entry(Some("ISSUE-1"), Some("wl-missing"), Some(5400));
        let err = adapter.update_worklog(&missing).await.unwrap_err();
        not_found.assert_async().await;

        match err {
            WorklogError::RemoteNotFound {
                issue_key,
                worklog_id,
            } => {
                assert_eq!(issue_key, "ISSUE-1");
                assert_eq!(worklog_id, "wl-missing");
            }
            other => panic!("expected RemoteNotFound, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_update_worklog_validates_before_http() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let no_requests = server
            .mock("PUT", Matcher::Regex(".*".to_string()))
            .expect(0)
            .with_status(200)
            .create_async()
            .await;

        let adapter = test_adapter(&url);

        let mut active = stopped_entry(Some("ISSUE-1"), Some("wl-1"), Some(3600));
        active.stopped_at = None;
        let err = adapter.update_worklog(&active).await.unwrap_err();
        assert!(matches!(err, WorklogError::CannotSync(_)), "got {err:?}");

        let no_issue = stopped_entry(None, Some("wl-1"), Some(3600));
        let err = adapter.update_worklog(&no_issue).await.unwrap_err();
        assert!(matches!(err, WorklogError::CannotSync(_)), "got {err:?}");

        let no_provider_id = stopped_entry(Some("ISSUE-1"), None, Some(3600));
        let err = adapter.update_worklog(&no_provider_id).await.unwrap_err();
        assert!(matches!(err, WorklogError::CannotSync(_)), "got {err:?}");

        let no_duration = stopped_entry(Some("ISSUE-1"), Some("wl-1"), None);
        let err = adapter.update_worklog(&no_duration).await.unwrap_err();
        assert!(matches!(err, WorklogError::CannotSync(_)), "got {err:?}");

        let zero_duration = stopped_entry(Some("ISSUE-1"), Some("wl-1"), Some(0));
        let err = adapter.update_worklog(&zero_duration).await.unwrap_err();
        assert!(
            matches!(err, WorklogError::ValidationError(_)),
            "got {err:?}"
        );

        no_requests.assert_async().await;
    }

    #[tokio::test]
    async fn test_delete_worklog_maps_404_to_remote_not_found() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let ok = server
            .mock("DELETE", "/rest/api/latest/issue/ISSUE-1/worklog/wl-1")
            .with_status(204)
            .create_async()
            .await;

        let not_found = server
            .mock("DELETE", "/rest/api/latest/issue/ISSUE-1/worklog/wl-gone")
            .with_status(404)
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        adapter.delete_worklog("ISSUE-1", "wl-1").await.unwrap();
        ok.assert_async().await;

        let err = adapter
            .delete_worklog("ISSUE-1", "wl-gone")
            .await
            .unwrap_err();
        not_found.assert_async().await;

        match err {
            WorklogError::RemoteNotFound {
                issue_key,
                worklog_id,
            } => {
                assert_eq!(issue_key, "ISSUE-1");
                assert_eq!(worklog_id, "wl-gone");
            }
            other => panic!("expected RemoteNotFound, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn test_update_worklog_maps_other_errors_to_tracker_error() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let failing = server
            .mock("PUT", "/rest/api/latest/issue/ISSUE-1/worklog/wl-1")
            .with_status(400)
            .with_header("content-type", "application/json")
            .with_body(r#"{"errorMessages":["bad request"],"errors":{}}"#)
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let entry = stopped_entry(Some("ISSUE-1"), Some("wl-1"), Some(5400));
        let err = adapter.update_worklog(&entry).await.unwrap_err();
        failing.assert_async().await;

        assert!(err.is_tracker_error(), "got {err:?}");
        assert!(!err.is_remote_not_found());
    }

    #[tokio::test]
    async fn test_delete_worklog_maps_other_errors_to_tracker_error() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let failing = server
            .mock("DELETE", "/rest/api/latest/issue/ISSUE-1/worklog/wl-1")
            .with_status(400)
            .with_header("content-type", "application/json")
            .with_body(r#"{"errorMessages":["bad request"],"errors":{}}"#)
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let err = adapter.delete_worklog("ISSUE-1", "wl-1").await.unwrap_err();
        failing.assert_async().await;

        assert!(err.is_tracker_error(), "got {err:?}");
    }

    #[tokio::test]
    async fn test_get_worklogs_for_issue_404_maps_to_issue_not_found() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let _not_found = server
            .mock(
                "GET",
                Matcher::Regex(r"^/rest/api/latest/issue/ISSUE-404/worklog(\?.*)?$".to_string()),
            )
            .with_status(404)
            .with_header("content-type", "application/json")
            .with_body(r#"{"errorMessages":["Issue does not exist or you do not have permission to see it."],"errors":{}}"#)
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let since = chrono::Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let err = adapter
            .get_worklogs_for_issue("ISSUE-404", since)
            .await
            .unwrap_err();

        assert!(
            matches!(&err, WorklogError::IssueNotFound(key) if key == "ISSUE-404"),
            "expected IssueNotFound, got {err:?}"
        );
    }

    #[tokio::test]
    async fn test_get_worklogs_for_issue_maps_fields() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let _myself = server
            .mock("GET", "/rest/api/latest/myself")
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{"self":"http://example.com/user","accountId":"user123","emailAddress":"user@example.com","displayName":"Test User","timeZone":"UTC"}"#,
            )
            .create_async()
            .await;
        let _worklogs = server
            .mock(
                "GET",
                Matcher::Regex(r"^/rest/api/latest/issue/ISSUE-1/worklog(\?.*)?$".to_string()),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(format!(
                r#"{{"startAt": 0, "maxResults": 5000, "total": 1, "worklogs": [{}]}}"#,
                worklog_json(3600, "Mapped work")
            ))
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let since = chrono::Utc.with_ymd_and_hms(2024, 1, 1, 0, 0, 0).unwrap();
        let entries = adapter
            .get_worklogs_for_issue("ISSUE-1", since)
            .await
            .unwrap();

        assert_eq!(entries.len(), 1);
        let entry = &entries[0];
        assert_eq!(entry.provider_worklog_id.as_deref(), Some("wl-1"));
        assert_eq!(entry.issue_key.as_deref(), Some("ISSUE-1"));
        assert_eq!(entry.time_spent_seconds, Some(3600));
        assert_eq!(entry.comment.as_deref(), Some("Mapped work"));
        assert!(entry.hidden_at.is_none());
        assert_eq!(entry.tags.len(), 0);
        assert!(entry.is_mirror());

        let expected_updated = chrono::Utc
            .with_ymd_and_hms(2024, 1, 15, 10, 0, 0)
            .unwrap()
            .with_timezone(&Local);
        assert_eq!(entry.updated_at, expected_updated);
        assert!(entry.stopped_at.is_some());
    }

    #[tokio::test]
    async fn test_list_projects_filters_private_and_sorts_by_key() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let projects_mock = server
            .mock(
                "GET",
                Matcher::Regex(
                    r"^/rest/api/latest/project/search\?maxResults=50&startAt=0$".to_string(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{
                    "nextPage": null,
                    "startAt": 0,
                    "maxResults": 50,
                    "total": 3,
                    "isLast": true,
                    "values": [
                        {"id": "1", "key": "ZED", "name": "Zed Project", "self": "http://example.com/1", "isPrivate": false},
                        {"id": "2", "key": "ALP", "name": "Alpha Project", "self": "http://example.com/2", "isPrivate": false},
                        {"id": "3", "key": "SEC", "name": "Secret Project", "self": "http://example.com/3", "isPrivate": true}
                    ]
                }"#,
            )
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let projects = adapter.list_projects().await.unwrap();
        projects_mock.assert_async().await;

        assert_eq!(
            projects,
            vec![
                ("ALP".to_string(), "Alpha Project".to_string()),
                ("ZED".to_string(), "Zed Project".to_string()),
            ]
        );
    }

    #[tokio::test]
    async fn test_list_projects_follows_next_page_and_sorts() {
        let mut server = Server::new_async().await;
        let url = server.url();

        let first_page = server
            .mock(
                "GET",
                Matcher::Regex(
                    r"^/rest/api/latest/project/search\?maxResults=50&startAt=0$".to_string(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{
                    "nextPage": "/project/search?maxResults=50&startAt=50",
                    "startAt": 0,
                    "maxResults": 50,
                    "total": 3,
                    "isLast": false,
                    "values": [
                        {"id": "1", "key": "ZED", "name": "Zed Project", "self": "http://example.com/1", "isPrivate": false},
                        {"id": "2", "key": "SEC", "name": "Secret Project", "self": "http://example.com/2", "isPrivate": true}
                    ]
                }"#,
            )
            .create_async()
            .await;

        let second_page = server
            .mock(
                "GET",
                Matcher::Regex(
                    r"^/rest/api/latest/project/search\?maxResults=50&startAt=50$".to_string(),
                ),
            )
            .with_status(200)
            .with_header("content-type", "application/json")
            .with_body(
                r#"{
                    "nextPage": null,
                    "startAt": 50,
                    "maxResults": 50,
                    "total": 3,
                    "isLast": true,
                    "values": [
                        {"id": "3", "key": "ALP", "name": "Alpha Project", "self": "http://example.com/3", "isPrivate": false}
                    ]
                }"#,
            )
            .create_async()
            .await;

        let adapter = test_adapter(&url);
        let projects = adapter.list_projects().await.unwrap();
        first_page.assert_async().await;
        second_page.assert_async().await;

        assert_eq!(
            projects,
            vec![
                ("ALP".to_string(), "Alpha Project".to_string()),
                ("ZED".to_string(), "Zed Project".to_string()),
            ]
        );
    }
}

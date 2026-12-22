import { invoke } from '@tauri-apps/api/core';
import type { TaskSession, TimeCode, JiraConfig, OAuthConfig, OAuthTokenResponse, OAuthFlowResult, JiraIssue, JiraProjectInfo, AppInfo, RefreshResult, PushResult, WorklogEntry, SleepAction, SyncStatus } from './types';

export const api = {
  // Timer commands
  startTimer: (issueKey?: string, comment?: string) =>
    invoke<string>('start_timer', { issueKey: issueKey || null, comment: comment || null }),
  // Preserve an explicit empty string so the backend can clear a comment.
  stopTimer: (comment?: string) =>
    invoke<TaskSession>('stop_timer', { comment: comment ?? null }),
  updateActiveTimer: (issueKey: string | null, comment: string | null) =>
    invoke<TaskSession>('update_active_timer', { issueKey, comment }),
  discardActiveTimer: () => invoke<void>('discard_active_timer'),
  sleepAction: (action: SleepAction) => invoke<void>('sleep_action', { action }),
  getActiveTimer: () => invoke<TaskSession | null>('get_active_timer'),
  getCurrentTime: () => invoke<string>('get_current_time'),
  isInProgress: () => invoke<boolean>('is_in_progress'),

  // Session commands
  getAllSessions: () => invoke<TaskSession[]>('get_all_sessions'),
  getSession: (id: string) => invoke<TaskSession | null>('get_session', { id }),
  addSession: (startDate: string, endDate: string | null, issueKey: string | null, comment: string | null) =>
    invoke<string>('add_session', { startDate, endDate, issueKey, comment }),
  updateSession: (id: string, startDate: string, endDate: string | null, issueKey: string | null, comment: string | null) =>
    invoke<string[]>('update_session', { id, startDate, endDate, issueKey, comment }),
  updateSessionTags: (id: string, tags: string[]) =>
    invoke<void>('update_session_tags', { id, tags }),
  deleteSession: (id: string, scope: 'local' | 'jira' = 'local') =>
    invoke<void>('delete_session', { id, scope }),
  getHiddenSessions: () => invoke<TaskSession[]>('get_hidden_sessions'),
  restoreSession: (id: string) => invoke<void>('restore_session', { id }),
  assignIssueToSession: (sessionId: string, issueKey: string) =>
    invoke<string[]>('assign_issue_to_session', { sessionId, issueKey }),

  // TimeCode commands
  addTimeCode: (sessionId: string, timeCode: TimeCode) =>
    invoke<void>('add_time_code', { sessionId, timeCode }),
  updateTimeCode: (timeCode: TimeCode) => invoke<void>('update_time_code', { timeCode }),
  deleteTimeCode: (id: string) => invoke<void>('delete_time_code', { id }),

  // Jira sync (mirror/draft model)
  refreshFromJira: (daysBack?: number) =>
    invoke<RefreshResult>('refresh_from_jira', { daysBack: daysBack ?? null }),
  refreshAllFromJira: () => invoke<RefreshResult>('refresh_all_from_jira'),
  pushDrafts: (forceDraftIds?: string[]) =>
    invoke<PushResult>('push_drafts', { forceDraftIds: forceDraftIds ?? null }),
  linkDraft: (localId: string, providerWorklogId: string) =>
    invoke<WorklogEntry>('link_draft', { localId, providerWorklogId }),
  getSyncStatus: () => invoke<SyncStatus>('get_sync_status'),

  // Jira configuration
  getJiraConfig: () => invoke<JiraConfig | null>('get_jira_config'),
  saveJiraConfig: (config: JiraConfig) => invoke<void>('save_jira_config', { config }),
  testJiraConnection: (config: JiraConfig) => invoke<string>('test_jira_connection', { config }),
  removeJiraConfig: () => invoke<void>('remove_jira_config'),

  // OAuth flow
  startOAuthFlow: (oauthConfig: OAuthConfig) => invoke<OAuthFlowResult>('start_oauth_flow', { oauthConfig }),
  exchangeOAuthCode: (code: string, redirectUri: string, oauthConfig: OAuthConfig) =>
    invoke<OAuthTokenResponse>('exchange_oauth_code', { code, redirectUri, oauthConfig }),
  getOAuthUserInfo: (accessToken: string) => invoke<string>('get_oauth_user_info', { accessToken }),

  // Jira issues
  getAllJiraIssues: () => invoke<JiraIssue[]>('get_all_jira_issues'),
  listJiraProjects: () => invoke<JiraProjectInfo[]>('list_jira_projects'),

  // Connection health
  verifyJiraConnection: () => invoke<void>('verify_jira_connection'),

  // App info and data/recovery
  getAppInfo: () => invoke<AppInfo>('get_app_info'),
  backupDatabaseNow: () => invoke<string | null>('backup_database_now'),
  openBackupFolder: () => invoke<void>('open_backup_folder'),
  exportSessions: (format: 'csv' | 'json') => invoke<string>('export_sessions', { format }),
};

// Standalone API functions for convenience
export async function getActiveTimer(): Promise<TaskSession | null> {
  return api.getActiveTimer();
}

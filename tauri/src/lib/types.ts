export interface TaskSession {
  id: string;
  issue_key: string | null; // Optional - can be assigned later
  start_date: string;
  end_date: string | null;
  comment: string | null;
  in_progress: boolean;
  synced_to_tracker: boolean; // Whether this has been synced to the issue tracker
  tracker_worklog_id: string | null; // Issue tracker's worklog ID if synced
  time_codes: TimeCode[];
  hidden_reason?: 'local' | 'remote_deleted' | null;
}

export interface TimeCode {
  id: string;
  name: string;
  start_date: string;
  end_date: string;
}

export interface JiraConfig {
  url: string;
  user: string;
  auth_type: 'token' | 'oauth';
  token: string;
  projects: string[];
}

export interface OAuthConfig {
  client_id: string;
  client_secret: string;
}

export interface OAuthTokenResponse {
  access_token: string;
  refresh_token?: string;
  expires_in: number;
}

export interface OAuthFlowResult {
  code: string;
  redirect_uri: string;
}

export interface JiraIssue {
  key: string;
  summary: string;
  from_cache: boolean;
}

export interface PotentialMatch {
  local_id: string;
  provider_worklog_id: string;
  issue_key: string;
  started_at: string;
  duration_secs: number;
  comment: string | null;
  start_diff_minutes: number;
}

export type DraftSkipReason =
  | 'Active'
  | 'MissingIssueKey'
  | 'InvalidDuration'
  | 'PotentialMatch'
  | 'FetchFailed'
  | 'IssueNotFound';

export interface DraftSkip {
  local_id: string;
  reason: DraftSkipReason;
}

export interface RefreshResult {
  added: number;
  updated: number;
  hidden_remote_removed: number;
  fetch_errors: string[];
  potential_matches: PotentialMatch[];
  missing_issues: string[];
}

export interface PushResult {
  uploaded: number;
  skipped: DraftSkip[];
  potential_matches: PotentialMatch[];
  upload_errors: string[];
  fetch_errors: string[];
}

export interface WorklogEntry {
  id: string | null;
  issue_key: string | null;
  started_at: string;
  stopped_at: string | null;
  time_spent_seconds: number | null;
  comment: string | null;
  tags: string[];
  provider_worklog_id: string | null;
  hidden_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface LinkDiff {
  field: string;
  local: string;
  remote: string;
}

export interface SyncStatus {
  last_success_at: string | null;
  last_error: string | null;
  draft_count: number;
  hidden_count: number;
  syncing: boolean;
}

export interface SyncProgressEvent {
  phase: 'fetch' | 'upload';
  message: string;
}

export interface JiraProjectInfo {
  key: string;
  name: string;
}

export interface AppInfo {
  version: string;
  database_path: string;
  config_path: string;
}

export type SleepAction =
  | 'continue'
  | 'stop'
  | 'stop_at_sleep'
  | 'worked_other'
  | 'stop_start_new';

export type Route = '/sessions' | '/week' | '/settings';

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { api, getActiveTimer } from './api';
import type { JiraConfig, OAuthConfig, TimeCode } from './types';

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

const timeCode: TimeCode = {
  id: 'tc-1',
  name: 'DEV',
  start_date: '2026-12-22T09:00:00Z',
  end_date: '2026-12-22T10:00:00Z',
};

const config: JiraConfig = {
  url: 'https://example.atlassian.net',
  user: 'dev@example.com',
  auth_type: 'token',
  token: 'secret',
  projects: ['ABC'],
};

const oauthConfig: OAuthConfig = {
  client_id: 'client-1',
  client_secret: 'secret-1',
};

describe('api', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset().mockResolvedValue(undefined);
  });

  it('maps timer and session commands to Tauri invoke payloads', async () => {
    await api.startTimer('ABC-1', 'note');
    expect(invoke).toHaveBeenLastCalledWith('start_timer', {
      issueKey: 'ABC-1',
      comment: 'note',
    });
    await api.startTimer();
    expect(invoke).toHaveBeenLastCalledWith('start_timer', {
      issueKey: null,
      comment: null,
    });
    await api.stopTimer('');
    expect(invoke).toHaveBeenLastCalledWith('stop_timer', { comment: '' });
    await api.updateActiveTimer(null, 'note');
    expect(invoke).toHaveBeenLastCalledWith('update_active_timer', {
      issueKey: null,
      comment: 'note',
    });
    await api.discardActiveTimer();
    expect(invoke).toHaveBeenLastCalledWith('discard_active_timer');
    await api.sleepAction('stop_at_sleep');
    expect(invoke).toHaveBeenLastCalledWith('sleep_action', { action: 'stop_at_sleep' });
    await api.getActiveTimer();
    expect(invoke).toHaveBeenLastCalledWith('get_active_timer');
    await getActiveTimer();
    expect(invoke).toHaveBeenLastCalledWith('get_active_timer');
    await api.getCurrentTime();
    expect(invoke).toHaveBeenLastCalledWith('get_current_time');
    await api.isInProgress();
    expect(invoke).toHaveBeenLastCalledWith('is_in_progress');

    await api.getAllSessions();
    expect(invoke).toHaveBeenLastCalledWith('get_all_sessions');
    await api.getSession('s1');
    expect(invoke).toHaveBeenLastCalledWith('get_session', { id: 's1' });
    await api.addSession('start', 'end', 'ABC-1', 'note');
    expect(invoke).toHaveBeenLastCalledWith('add_session', {
      startDate: 'start',
      endDate: 'end',
      issueKey: 'ABC-1',
      comment: 'note',
    });
    await api.updateSession('s1', 'start', null, 'ABC-1', 'note');
    expect(invoke).toHaveBeenLastCalledWith('update_session', {
      id: 's1',
      startDate: 'start',
      endDate: null,
      issueKey: 'ABC-1',
      comment: 'note',
    });
    await api.updateSessionTags('s1', ['billable']);
    expect(invoke).toHaveBeenLastCalledWith('update_session_tags', {
      id: 's1',
      tags: ['billable'],
    });
    await api.deleteSession('s1');
    expect(invoke).toHaveBeenLastCalledWith('delete_session', { id: 's1', scope: 'local' });
    await api.deleteSession('s1', 'jira');
    expect(invoke).toHaveBeenLastCalledWith('delete_session', { id: 's1', scope: 'jira' });
    await api.getHiddenSessions();
    expect(invoke).toHaveBeenLastCalledWith('get_hidden_sessions');
    await api.restoreSession('s1');
    expect(invoke).toHaveBeenLastCalledWith('restore_session', { id: 's1' });
    await api.assignIssueToSession('s1', 'ABC-1');
    expect(invoke).toHaveBeenLastCalledWith('assign_issue_to_session', {
      sessionId: 's1',
      issueKey: 'ABC-1',
    });

    await api.addTimeCode('s1', timeCode);
    expect(invoke).toHaveBeenLastCalledWith('add_time_code', {
      sessionId: 's1',
      timeCode,
    });
    await api.updateTimeCode(timeCode);
    expect(invoke).toHaveBeenLastCalledWith('update_time_code', { timeCode });
    await api.deleteTimeCode('tc-1');
    expect(invoke).toHaveBeenLastCalledWith('delete_time_code', { id: 'tc-1' });
  });

  it('maps sync, Jira, and OAuth commands', async () => {
    await api.refreshFromJira();
    expect(invoke).toHaveBeenLastCalledWith('refresh_from_jira', { daysBack: null });
    await api.refreshFromJira(30);
    expect(invoke).toHaveBeenLastCalledWith('refresh_from_jira', { daysBack: 30 });
    await api.refreshAllFromJira();
    expect(invoke).toHaveBeenLastCalledWith('refresh_all_from_jira');
    await api.pushDrafts();
    expect(invoke).toHaveBeenLastCalledWith('push_drafts', { forceDraftIds: null });
    await api.pushDrafts(['draft-1']);
    expect(invoke).toHaveBeenLastCalledWith('push_drafts', { forceDraftIds: ['draft-1'] });
    await api.linkDraft('draft-1', 'remote-1');
    expect(invoke).toHaveBeenLastCalledWith('link_draft', {
      localId: 'draft-1',
      providerWorklogId: 'remote-1',
    });
    await api.getSyncStatus();
    expect(invoke).toHaveBeenLastCalledWith('get_sync_status');

    await api.getJiraConfig();
    expect(invoke).toHaveBeenLastCalledWith('get_jira_config');
    await api.saveJiraConfig(config);
    expect(invoke).toHaveBeenLastCalledWith('save_jira_config', { config });
    await api.testJiraConnection(config);
    expect(invoke).toHaveBeenLastCalledWith('test_jira_connection', { config });
    await api.removeJiraConfig();
    expect(invoke).toHaveBeenLastCalledWith('remove_jira_config');

    await api.startOAuthFlow(oauthConfig);
    expect(invoke).toHaveBeenLastCalledWith('start_oauth_flow', { oauthConfig });
    await api.exchangeOAuthCode('code-1', 'http://127.0.0.1/callback', oauthConfig);
    expect(invoke).toHaveBeenLastCalledWith('exchange_oauth_code', {
      code: 'code-1',
      redirectUri: 'http://127.0.0.1/callback',
      oauthConfig,
    });
    await api.getOAuthUserInfo('access-token');
    expect(invoke).toHaveBeenLastCalledWith('get_oauth_user_info', {
      accessToken: 'access-token',
    });
    await api.getAllJiraIssues();
    expect(invoke).toHaveBeenLastCalledWith('get_all_jira_issues');
    await api.listJiraProjects();
    expect(invoke).toHaveBeenLastCalledWith('list_jira_projects');
    await api.verifyJiraConnection();
    expect(invoke).toHaveBeenLastCalledWith('verify_jira_connection');
  });

  it('maps app info, backup, and export commands', async () => {
    await api.getAppInfo();
    expect(invoke).toHaveBeenLastCalledWith('get_app_info');
    await api.backupDatabaseNow();
    expect(invoke).toHaveBeenLastCalledWith('backup_database_now');
    await api.openBackupFolder();
    expect(invoke).toHaveBeenLastCalledWith('open_backup_folder');
    await api.exportSessions('csv');
    expect(invoke).toHaveBeenLastCalledWith('export_sessions', { format: 'csv' });
    await api.exportSessions('json');
    expect(invoke).toHaveBeenLastCalledWith('export_sessions', { format: 'json' });
  });
});

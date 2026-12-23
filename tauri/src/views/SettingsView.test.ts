import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { invoke } from '@tauri-apps/api/core';
import { isPermissionGranted, requestPermission } from '@tauri-apps/plugin-notification';
import SettingsView from './SettingsView.svelte';
import { api } from '../lib/api';
import { preferences } from '../lib/stores';
import { applyThemePreference } from '../lib/theme';
import { pushToast } from '../lib/toasts';
import type { AppInfo, JiraConfig } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getJiraConfig: vi.fn(),
    saveJiraConfig: vi.fn(),
    testJiraConnection: vi.fn(),
    removeJiraConfig: vi.fn(),
    verifyJiraConnection: vi.fn(),
    startOAuthFlow: vi.fn(),
    exchangeOAuthCode: vi.fn(),
    getOAuthUserInfo: vi.fn(),
    listJiraProjects: vi.fn(),
    getAppInfo: vi.fn(),
    backupDatabaseNow: vi.fn(),
    openBackupFolder: vi.fn(),
    exportSessions: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-notification', () => ({
  isPermissionGranted: vi.fn(),
  requestPermission: vi.fn(),
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
}));

vi.mock('../lib/theme', () => ({
  applyThemePreference: vi.fn(),
}));

const jiraConfig: JiraConfig = {
  url: 'https://example.atlassian.net',
  user: 'dev@example.com',
  auth_type: 'token',
  token: '***',
  projects: ['ABC'],
};

const appInfo: AppInfo = {
  version: '0.1.0',
  database_path: '/tmp/timesheet/worklog.db',
  config_path: '/tmp/timesheet/config',
};

describe('SettingsView', () => {
  beforeEach(() => {
    preferences.reset();
    vi.mocked(api.getJiraConfig).mockResolvedValue(null);
    vi.mocked(api.verifyJiraConnection).mockResolvedValue(undefined);
    vi.mocked(api.saveJiraConfig).mockResolvedValue(undefined);
    vi.mocked(api.testJiraConnection).mockResolvedValue('Connected successfully as: Dev');
    vi.mocked(api.removeJiraConfig).mockResolvedValue(undefined);
    vi.mocked(api.listJiraProjects).mockResolvedValue([
      { key: 'ABC', name: 'Alpha Board' },
      { key: 'XYZ', name: 'Xylophone' },
    ]);
    vi.mocked(api.getAppInfo).mockResolvedValue(appInfo);
    vi.mocked(api.backupDatabaseNow).mockResolvedValue('/tmp/timesheet/worklog.backup.db');
    vi.mocked(api.openBackupFolder).mockResolvedValue(undefined);
    vi.mocked(api.exportSessions).mockResolvedValue('/tmp/timesheet/exports/export.csv');
    vi.mocked(isPermissionGranted).mockResolvedValue(true);
    vi.mocked(requestPermission).mockResolvedValue('granted');
    vi.mocked(invoke).mockResolvedValue(undefined);
  });

  it('renders the six settings sections', async () => {
    render(SettingsView);

    expect(screen.getByRole('heading', { name: 'Jira connection' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Projects / Spaces' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Preferences' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Data & recovery' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Notifications & sleep' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'About' })).toBeInTheDocument();
    expect(await screen.findByText(/Restart required to apply Jira connection changes/)).toBeInTheDocument();
  });

  it('persists preferences immediately and applies theme changes', async () => {
    render(SettingsView);

    await fireEvent.click(screen.getByLabelText('Use 24-hour clock'));
    expect(get(preferences).use24HourFormat).toBe(true);

    await fireEvent.click(screen.getByRole('radio', { name: 'Dark' }));
    expect(get(preferences).themePreference).toBe('dark');
    expect(applyThemePreference).toHaveBeenCalledWith('dark');

    await fireEvent.change(screen.getByLabelText('First day of week'), {
      target: { value: '0' },
    });
    expect(get(preferences).firstDayOfWeek).toBe(0);

    const defaultProject = screen.getByLabelText('Default project for timer');
    await fireEvent.input(defaultProject, { target: { value: 'abc' } });
    await fireEvent.change(defaultProject);
    expect(get(preferences).defaultProject).toBe('ABC');

    await fireEvent.click(screen.getByLabelText('Confirm before deleting from Jira'));
    expect(get(preferences).confirmJiraDelete).toBe(false);

    expect(pushToast).toHaveBeenCalledWith('Preferences saved', 'success');
  });

  it('loads projects, toggles selection, and saves with the token placeholder preserved', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SettingsView);

    expect(await screen.findByText('Connected to https://example.atlassian.net')).toBeInTheDocument();
    const options = await screen.findByRole('group', { name: 'Available projects' });
    expect(within(options).getByRole('button', { name: /ABC/ })).toHaveAttribute(
      'aria-pressed',
      'true'
    );

    await fireEvent.click(within(options).getByRole('button', { name: /XYZ/ }));
    await fireEvent.click(screen.getByRole('button', { name: 'Save Projects' }));

    await waitFor(() => {
      expect(api.saveJiraConfig).toHaveBeenCalledWith({
        ...jiraConfig,
        projects: ['ABC', 'XYZ'],
        token: '***',
      });
    });
  });

  it('shows a manual project fallback when project fetch fails', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.listJiraProjects).mockRejectedValue(new Error('Jira credentials are missing'));

    render(SettingsView);

    expect(await screen.findByText('Jira credentials are missing')).toBeInTheDocument();
    await fireEvent.input(screen.getByLabelText('Add project keys manually'), {
      target: { value: 'time, bts' },
    });
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));

    const selected = screen.getByRole('group', { name: 'Selected projects' });
    expect(within(selected).getByText('TIME')).toBeInTheDocument();
    expect(within(selected).getByText('BTS')).toBeInTheDocument();
  });

  it('confirms Jira removal with the shared ConfirmDialog instead of window.confirm', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    const confirmSpy = vi.spyOn(window, 'confirm');

    render(SettingsView);
    await screen.findByText('Connected to https://example.atlassian.net');

    await fireEvent.click(screen.getByRole('button', { name: 'Remove Configuration' }));
    expect(confirmSpy).not.toHaveBeenCalled();
    expect(api.removeJiraConfig).not.toHaveBeenCalled();

    const dialog = screen.getByRole('dialog', { name: 'Remove Jira configuration?' });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Remove' }));

    await waitFor(() => {
      expect(api.removeJiraConfig).toHaveBeenCalledTimes(1);
    });
    expect(screen.queryByRole('dialog', { name: 'Remove Jira configuration?' })).not.toBeInTheDocument();
  });

  it('supports backup, open folder, export, and copyable data paths', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });

    render(SettingsView);
    expect(await screen.findByText('/tmp/timesheet/worklog.db')).toBeInTheDocument();
    expect(screen.getByText('Configuration folder')).toBeInTheDocument();
    expect(screen.getByText('/tmp/timesheet/config')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Copy database path' }));
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('/tmp/timesheet/worklog.db');
    });

    await fireEvent.click(screen.getByRole('button', { name: 'Backup now' }));
    expect(await screen.findByText(/Backup created: .*worklog\.backup\.db/)).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Open backup folder' }));
    expect(await screen.findByText('Opened the backup folder.')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
    expect(await screen.findByText(/Exported CSV to/)).toBeInTheDocument();
    expect(api.exportSessions).toHaveBeenCalledWith('csv');

    await fireEvent.click(screen.getByRole('button', { name: 'Export JSON' }));
    await waitFor(() => {
      expect(api.exportSessions).toHaveBeenCalledWith('json');
    });
  });

  it('shows notification permission status and sends a test notification', async () => {
    render(SettingsView);

    expect(await screen.findByText('Notifications are allowed.')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Test sleep notification' }));
    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('test_sleep_notification');
    });
  });

  it('shows app version in About', async () => {
    render(SettingsView);

    expect(await screen.findByText('Timesheet version 0.1.0')).toBeInTheDocument();
    expect(screen.queryByText('Build 0.1.0')).not.toBeInTheDocument();
    expect(screen.getByText('Updates are not supported in this build.')).toBeInTheDocument();
  });

  it('completes the Atlassian OAuth flow and saves the connection', async () => {
    vi.mocked(api.startOAuthFlow).mockResolvedValue({
      code: 'auth-code',
      redirect_uri: 'http://127.0.0.1:8080/callback',
    });
    vi.mocked(api.exchangeOAuthCode).mockResolvedValue({
      access_token: 'oauth-token',
      expires_in: 3600,
    });
    vi.mocked(api.getOAuthUserInfo).mockResolvedValue(
      JSON.stringify({
        email: 'dev@example.com',
        displayName: 'Dev',
        jiraUrl: 'https://example.atlassian.net',
      })
    );
    render(SettingsView);

    await fireEvent.click(screen.getByLabelText('OAuth 2.0'));
    await fireEvent.input(screen.getByLabelText('Client ID'), { target: { value: 'client-1' } });
    await fireEvent.input(screen.getByLabelText('Client Secret'), {
      target: { value: 'secret-1' },
    });
    await fireEvent.click(screen.getByRole('button', { name: 'Connect with Atlassian OAuth' }));

    await waitFor(() =>
      expect(api.saveJiraConfig).toHaveBeenCalledWith({
        url: 'https://example.atlassian.net',
        user: 'dev@example.com',
        auth_type: 'oauth',
        token: 'oauth-token',
        projects: [],
      })
    );
    expect(api.exchangeOAuthCode).toHaveBeenCalledWith(
      'auth-code',
      'http://127.0.0.1:8080/callback',
      { client_id: 'client-1', client_secret: 'secret-1' }
    );
    expect(pushToast).toHaveBeenCalledWith('Jira configuration saved', 'success');
  });

  it('validates OAuth credentials and reports failures', async () => {
    render(SettingsView);
    await fireEvent.click(screen.getByLabelText('OAuth 2.0'));

    await fireEvent.click(screen.getByRole('button', { name: 'Connect with Atlassian OAuth' }));
    expect(await screen.findByText('Please enter both Client ID and Client Secret')).toBeInTheDocument();

    await fireEvent.input(screen.getByLabelText('Client ID'), { target: { value: 'client-1' } });
    await fireEvent.input(screen.getByLabelText('Client Secret'), { target: { value: 'secret-1' } });
    vi.mocked(api.startOAuthFlow).mockRejectedValue(new Error('browser blocked'));
    await fireEvent.click(screen.getByRole('button', { name: 'Connect with Atlassian OAuth' }));

    expect(await screen.findByText('OAuth failed: Error: browser blocked')).toBeInTheDocument();
    expect(api.saveJiraConfig).not.toHaveBeenCalled();
  });

  it('tests Jira credentials and reports connection errors', async () => {
    render(SettingsView);

    await fireEvent.input(screen.getByLabelText('Jira URL'), {
      target: { value: 'https://example.atlassian.net' },
    });
    await fireEvent.input(screen.getByLabelText('Email / Username'), {
      target: { value: 'dev@example.com' },
    });
    await fireEvent.input(screen.getByLabelText('API Token'), { target: { value: 'secret' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Test Connection' }));

    await waitFor(() =>
      expect(api.testJiraConnection).toHaveBeenCalledWith(
        expect.objectContaining({ user: 'dev@example.com', token: 'secret' })
      )
    );
    expect(await screen.findByText('Connected successfully as: Dev')).toBeInTheDocument();

    vi.mocked(api.testJiraConnection).mockRejectedValueOnce(new Error('timeout'));
    await fireEvent.click(screen.getByRole('button', { name: 'Test Connection' }));
    expect(await screen.findByText('Connection test failed: Error: timeout')).toBeInTheDocument();
  });

  it('requires a token when testing a stored placeholder configuration', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SettingsView);
    await screen.findByText('Connected to https://example.atlassian.net');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit Configuration' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Test Connection' }));

    expect(await screen.findByText('Please enter a token or OAuth token first')).toBeInTheDocument();
    expect(api.testJiraConnection).not.toHaveBeenCalled();
  });

  it('shows stored connection errors and retries verification', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.verifyJiraConnection)
      .mockRejectedValueOnce(new Error('401 Unauthorized'))
      .mockResolvedValueOnce(undefined);
    render(SettingsView);

    expect(await screen.findByText('Cannot reach https://example.atlassian.net')).toBeInTheDocument();
    expect(screen.getByText('401 Unauthorized')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));

    expect(await screen.findByText('Connected to https://example.atlassian.net')).toBeInTheDocument();
  });

  it('reports data recovery and notification permission errors', async () => {
    vi.mocked(api.backupDatabaseNow).mockResolvedValue(null);
    vi.mocked(api.openBackupFolder).mockRejectedValue(new Error('denied'));
    vi.mocked(api.exportSessions).mockRejectedValue(new Error('disk full'));
    vi.mocked(isPermissionGranted).mockResolvedValue(false);
    vi.mocked(requestPermission).mockResolvedValue('denied');
    render(SettingsView);

    expect(await screen.findByText('Notifications are not enabled yet.')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Enable notifications' }));
    expect(
      await screen.findByText('Notifications are blocked. Allow them in system settings.')
    ).toBeInTheDocument();
    expect(pushToast).toHaveBeenCalledWith('Notification permission was not granted', 'error');

    await fireEvent.click(screen.getByRole('button', { name: 'Backup now' }));
    expect(
      await screen.findByText('No database file exists yet, so there is nothing to back up.')
    ).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Open backup folder' }));
    expect(await screen.findByText('Could not open backup folder: denied')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Export CSV' }));
    expect(await screen.findByText('Export failed: disk full')).toBeInTheDocument();
  });

  it('shows app info errors and retries loading paths', async () => {
    vi.mocked(api.getAppInfo)
      .mockRejectedValueOnce(new Error('config unavailable'))
      .mockResolvedValueOnce(appInfo);
    render(SettingsView);

    expect(await screen.findByText('config unavailable')).toBeInTheDocument();
    expect(screen.getByText('Version unavailable')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));

    expect(await screen.findByText('/tmp/timesheet/worklog.db')).toBeInTheDocument();
  });

  it('reports configuration save and removal failures', async () => {
    vi.mocked(api.saveJiraConfig).mockRejectedValueOnce(new Error('disk full'));
    const { unmount } = render(SettingsView);
    await fireEvent.input(screen.getByLabelText('Jira URL'), {
      target: { value: 'https://example.atlassian.net' },
    });
    await fireEvent.input(screen.getByLabelText('Email / Username'), {
      target: { value: 'dev@example.com' },
    });
    await fireEvent.input(screen.getByLabelText('API Token'), { target: { value: 'token' } });
    await fireEvent.click(screen.getByRole('button', { name: 'Save Configuration' }));
    expect(await screen.findByText('Failed to save configuration: Error: disk full')).toBeInTheDocument();
    unmount();

    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.removeJiraConfig).mockRejectedValueOnce(new Error('locked'));
    render(SettingsView);
    await screen.findByText('Connected to https://example.atlassian.net');
    await fireEvent.click(screen.getByRole('button', { name: 'Remove Configuration' }));
    const dialog = screen.getByRole('dialog', { name: 'Remove Jira configuration?' });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Remove' }));
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'Failed to remove configuration: Error: locked'
    );
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Remove Jira configuration?' })).not.toBeInTheDocument();
  });

  it('adds manual projects with Enter and ignores empty input', async () => {
    render(SettingsView);
    await fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect(screen.queryByText('TIME')).not.toBeInTheDocument();

    const input = screen.getByLabelText('Add project keys manually');
    await fireEvent.input(input, { target: { value: 'time, bts' } });
    await fireEvent.keyDown(input, { key: 'Enter' });
    const selected = screen.getByRole('group', { name: 'Selected projects' });
    expect(within(selected).getByText('TIME')).toBeInTheDocument();
    expect(within(selected).getByText('BTS')).toBeInTheDocument();
  });

  it('copies via the legacy fallback and reports copy failures', async () => {
    const execCommand = vi.fn().mockReturnValueOnce(true).mockReturnValueOnce(false);
    Object.defineProperty(document, 'execCommand', { value: execCommand, configurable: true });
    Object.defineProperty(navigator, 'clipboard', { value: undefined, configurable: true });
    render(SettingsView);
    await screen.findByText('/tmp/timesheet/worklog.db');

    await fireEvent.click(screen.getByRole('button', { name: 'Copy database path' }));
    await waitFor(() => expect(pushToast).toHaveBeenCalledWith('Database path copied', 'success'));
    await fireEvent.click(screen.getByRole('button', { name: 'Copy configuration folder' }));
    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith('Could not copy configuration folder', 'error')
    );
  });

  it('reports backup and notification failures and enables notifications', async () => {
    vi.mocked(api.backupDatabaseNow).mockRejectedValueOnce(new Error('disk full'));
    vi.mocked(invoke).mockRejectedValueOnce(new Error('not allowed'));
    vi.mocked(isPermissionGranted).mockResolvedValue(false);
    vi.mocked(requestPermission).mockResolvedValueOnce('granted');
    render(SettingsView);

    await fireEvent.click(screen.getByRole('button', { name: 'Backup now' }));
    expect(await screen.findByText('Backup failed: disk full')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Test sleep notification' }));
    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith(
        'Failed to send test notification: not allowed',
        'error'
      )
    );

    await fireEvent.click(screen.getByRole('button', { name: 'Enable notifications' }));
    expect(await screen.findByText('Notifications are allowed.')).toBeInTheDocument();
    expect(pushToast).toHaveBeenCalledWith('Notifications enabled', 'success');
  });

  it('handles notification request errors and theme System/Light selection', async () => {
    vi.mocked(isPermissionGranted).mockResolvedValue(false);
    vi.mocked(requestPermission).mockRejectedValueOnce(new Error('no prompt'));
    render(SettingsView);

    expect(await screen.findByText('Notifications are not enabled yet.')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Enable notifications' }));
    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith(
        'Could not request notification permission: no prompt',
        'error'
      )
    );
    await fireEvent.click(screen.getByRole('radio', { name: 'Dark' }));
    await fireEvent.click(screen.getByRole('radio', { name: 'System' }));
    expect(applyThemePreference).toHaveBeenCalledWith('system');
    await fireEvent.click(screen.getByRole('radio', { name: 'Light' }));
    expect(applyThemePreference).toHaveBeenCalledWith('light');
  });

  it('cancels editing existing Jira configuration in token and OAuth modes', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SettingsView);
    await screen.findByText('Connected to https://example.atlassian.net');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit Configuration' }));
    await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByText('Connected to https://example.atlassian.net')).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Edit Configuration' }));
    await fireEvent.click(screen.getByLabelText('OAuth 2.0'));
    await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByText('Connected to https://example.atlassian.net')).toBeInTheDocument();
  });

  it('shows All projects when configured without a project filter', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue({ ...jiraConfig, projects: [] });
    render(SettingsView);

    expect(await screen.findByText('Projects: All projects')).toBeInTheDocument();
  });
});

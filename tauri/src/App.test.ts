import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import App from './App.svelte';
import { api } from './lib/api';
import { sleepPrompt } from './lib/stores';
import { weekStart } from './lib/weekNavigation';
import { formatWeekTitle } from './lib/week';
import type { TaskSession } from './lib/types';

vi.mock('./lib/api', () => ({
  api: {
    getActiveTimer: vi.fn(),
    getCurrentTime: vi.fn(),
    isInProgress: vi.fn(),
    getAllSessions: vi.fn(),
    getSession: vi.fn(),
    addSession: vi.fn(),
    updateSession: vi.fn(),
    updateSessionTags: vi.fn(),
    deleteSession: vi.fn(),
    getHiddenSessions: vi.fn(),
    restoreSession: vi.fn(),
    assignIssueToSession: vi.fn(),
    getAllJiraIssues: vi.fn(),
    listJiraProjects: vi.fn(),
    getSyncStatus: vi.fn(),
    getJiraConfig: vi.fn(),
    getAppInfo: vi.fn(),
    backupDatabaseNow: vi.fn(),
    openBackupFolder: vi.fn(),
    exportSessions: vi.fn(),
    sleepAction: vi.fn(),
    startTimer: vi.fn(),
    stopTimer: vi.fn(),
    updateActiveTimer: vi.fn(),
    discardActiveTimer: vi.fn(),
  },
}));

const eventHandlers = new Map<string, Array<(event: { payload: unknown }) => void>>();
const unlisten = vi.fn();

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async (event: string, handler: (event: { payload: unknown }) => void) => {
    const list = eventHandlers.get(event) ?? [];
    list.push(handler);
    eventHandlers.set(event, list);
    return unlisten;
  }),
  emit: vi.fn(() => Promise.resolve()),
}));

vi.mock('@tauri-apps/plugin-notification', () => ({
  isPermissionGranted: vi.fn().mockResolvedValue(true),
  requestPermission: vi.fn().mockResolvedValue('granted'),
  sendNotification: vi.fn(),
}));

function trigger(event: string, payload: unknown = null) {
  for (const handler of eventHandlers.get(event) ?? []) {
    handler({ payload });
  }
}

function makeSession(overrides: Partial<TaskSession> = {}): TaskSession {
  const end = new Date();
  const start = new Date(end.getTime() - 60 * 60 * 1000);
  return {
    id: 'session-1',
    issue_key: 'ABC-1',
    start_date: start.toISOString(),
    end_date: end.toISOString(),
    comment: 'Worked on feature',
    in_progress: false,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
    ...overrides,
  };
}

describe('App view routing', () => {
  beforeEach(() => {
    eventHandlers.clear();
    sleepPrompt.set(null);
    window.location.hash = '';

    if (typeof window.matchMedia !== 'function') {
      window.matchMedia = vi.fn().mockImplementation((query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        addListener: vi.fn(),
        removeListener: vi.fn(),
        dispatchEvent: vi.fn(),
      }));
    }

    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:00:00');
    vi.mocked(api.isInProgress).mockResolvedValue(false);
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.getHiddenSessions).mockResolvedValue([]);
    vi.mocked(api.getSyncStatus).mockResolvedValue({
      last_success_at: null,
      last_error: null,
      draft_count: 0,
      hidden_count: 0,
      syncing: false,
    });
    vi.mocked(api.getJiraConfig).mockResolvedValue(null);
    vi.mocked(api.getAppInfo).mockResolvedValue({
      version: '0.1.0',
      database_path: '/tmp/worklog.db',
      config_path: '/tmp/config.toml',
    });
  });

  it('keeps Sessions search, selection, expanded weeks, and inline draft across route switches', async () => {
    window.location.hash = '#/sessions';
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    render(App);

    const search = (await screen.findByLabelText('Search sessions')) as HTMLInputElement;
    await fireEvent.input(search, { target: { value: 'feature' } });
    expect(search.value).toBe('feature');

    const checkbox = screen.getByLabelText('Select session ABC-1') as HTMLInputElement;
    await fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(true);

    await fireEvent.click(screen.getByRole('button', { name: 'Edit comment: Worked on feature' }));
    const draftInput = screen.getByPlaceholderText('What did you work on?');
    await fireEvent.input(draftInput, { target: { value: 'Unsaved draft' } });

    window.location.hash = '#/week';
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await waitFor(() => {
      const panes = document.querySelectorAll<HTMLElement>('.view-pane');
      expect(panes[0]?.hidden).toBe(true);
      expect(panes[1]?.hidden).toBe(false);
    });

    window.location.hash = '#/sessions';
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await waitFor(() => {
      const panes = document.querySelectorAll<HTMLElement>('.view-pane');
      expect(panes[0]?.hidden).toBe(false);
    });

    expect(screen.getByLabelText('Search sessions')).toHaveValue('feature');
    expect(screen.getByLabelText('Select session ABC-1')).toBeChecked();
    expect(screen.getByPlaceholderText('What did you work on?')).toHaveValue('Unsaved draft');
  });

  it('opens the add-session editor after open-add-session from another route', async () => {
    window.location.hash = '#/week';
    render(App);
    expect((await screen.findAllByRole('button', { name: 'Start timer' })).length).toBeGreaterThan(0);

    trigger('open-add-session');
    window.dispatchEvent(new HashChangeEvent('hashchange'));

    expect(await screen.findByRole('dialog', { name: 'New session' })).toBeInTheDocument();
    await waitFor(() => {
      const panes = document.querySelectorAll<HTMLElement>('.view-pane');
      expect(panes[0]?.hidden).toBe(false);
    });
  });

  it('clears a pending sleep prompt when the backend reports sleep-handled', async () => {
    window.location.hash = '#/week';
    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'PROJ-1' });
    render(App);
    expect(await screen.findByRole('dialog', { name: 'System wake detected' })).toBeInTheDocument();

    trigger('sleep-handled', 'stop_at_sleep');

    await waitFor(() => {
      expect(
        screen.queryByRole('dialog', { name: 'System wake detected' })
      ).not.toBeInTheDocument();
    });
  });

  it('toggles the sidebar from the unified toolbar', async () => {
    window.location.hash = '#/sessions';
    render(App);

    const collapse = await screen.findByRole('button', { name: 'Collapse sidebar' });
    expect(collapse).toHaveAttribute('aria-controls', 'app-sidebar');
    await fireEvent.click(collapse);

    const expand = screen.getByRole('button', { name: 'Expand sidebar' });
    expect(expand).toHaveAttribute('aria-expanded', 'false');
    expect(document.getElementById('app-sidebar')).toHaveClass('collapsed');
  });

  it('shows week navigation as a separate group in the title bar on Week view', async () => {
    weekStart.set(new Date(2026, 11, 14));
    window.location.hash = '#/week';
    render(App);

    const nav = await screen.findByRole('group', { name: 'Week navigation' });
    expect(nav).toBeInTheDocument();
    expect(nav.closest('.toolbar-leading')).not.toBeNull();
    expect(
      screen.getByRole('heading', { name: formatWeekTitle(new Date(2026, 11, 14)) })
    ).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous week' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next week' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Today' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Jump to now' })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Next week' }));
    await waitFor(() => {
      expect(
        screen.getByRole('heading', { name: formatWeekTitle(new Date(2026, 11, 21)) })
      ).toBeInTheDocument();
    });
  });

  it('opens the new-session editor from the title bar Add session icon button', async () => {
    window.location.hash = '#/week';
    render(App);

    const toolbar = document.querySelector<HTMLElement>('.unified-toolbar');
    expect(toolbar).not.toBeNull();
    await fireEvent.click(within(toolbar!).getByRole('button', { name: 'Add session' }));

    expect(await screen.findByRole('dialog', { name: 'New session' })).toBeInTheDocument();
    await waitFor(() => {
      expect(window.location.hash).toBe('#/sessions');
    });
  });

  it('changes the Sessions filter from the title-bar dropdown', async () => {
    window.location.hash = '#/sessions';
    render(App);

    await fireEvent.click(await screen.findByRole('button', { name: /Filter sessions: All/ }));
    expect(screen.getByRole('menuitem', { name: 'Hidden sessions' })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('menuitemradio', { name: 'Drafts' }));

    await waitFor(() => {
      expect(screen.getByRole('button', { name: /Filter sessions: Drafts/ })).toBeInTheDocument();
    });
  });

  it('opens the Sync dialog when the tray requests open-sync-dialog', async () => {
    window.location.hash = '#/sessions';
    render(App);
    await screen.findByLabelText('Search sessions');

    trigger('open-sync-dialog');

    expect(await screen.findByRole('dialog', { name: 'Sync with Jira' })).toBeInTheDocument();
  });
});

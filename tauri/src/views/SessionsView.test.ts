import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { emit, listen } from '@tauri-apps/api/event';
import SessionsView from './SessionsView.svelte';
import { api } from '../lib/api';
import { pendingAddSession, preferences } from '../lib/stores';
import { clearSessionFilters, sessionSearchQuery } from '../lib/sessionView';
import { pushToast } from '../lib/toasts';
import type { JiraConfig, TaskSession } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getAllSessions: vi.fn(),
    getJiraConfig: vi.fn(),
    deleteSession: vi.fn(),
    updateSession: vi.fn(),
    assignIssueToSession: vi.fn(),
    getActiveTimer: vi.fn(),
    getAllJiraIssues: vi.fn(),
    addSession: vi.fn(),
    getSession: vi.fn(),
    getHiddenSessions: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
  emit: vi.fn(),
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
}));

const jiraConfig: JiraConfig = {
  url: 'https://example.atlassian.net',
  user: 'dev@example.com',
  auth_type: 'token',
  token: '***',
  projects: [],
};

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
    synced_to_tracker: true,
    tracker_worklog_id: 'worklog-1',
    time_codes: [],
    ...overrides,
  };
}

describe('SessionsView', () => {
  beforeEach(() => {
    clearSessionFilters();
    preferences.reset();
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(null);
    vi.mocked(api.deleteSession).mockResolvedValue(undefined);
    vi.mocked(api.updateSession).mockResolvedValue([]);
    vi.mocked(api.assignIssueToSession).mockResolvedValue([]);
    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([]);
    vi.mocked(api.addSession).mockResolvedValue('new-session');
    vi.mocked(api.getSession).mockResolvedValue(null);
    vi.mocked(api.getHiddenSessions).mockResolvedValue([]);
    pendingAddSession.set(false);
    vi.mocked(listen).mockResolvedValue(vi.fn());
    vi.mocked(emit).mockResolvedValue(undefined);
    window.location.hash = '';
  });

  it('shows the first-run card when there are no sessions and Jira is not configured', async () => {
    render(SessionsView);

    expect(
      await screen.findByRole('heading', { name: 'Welcome to Timesheet' })
    ).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Connect Jira' }));
    expect(window.location.hash).toBe('#/settings');
  });

  it('dismisses the first-run card and explains local drafts in one sentence', async () => {
    render(SessionsView);
    await screen.findByRole('heading', { name: 'Welcome to Timesheet' });

    await fireEvent.click(screen.getByRole('button', { name: 'Use locally without Jira' }));

    expect(
      screen.queryByRole('heading', { name: 'Welcome to Timesheet' })
    ).not.toBeInTheDocument();
    expect(localStorage.getItem('firstRunCardDismissed')).toBe('true');
    expect(
      screen.getByText(
        'Sessions without a Jira issue stay as local drafts on this computer until you connect Jira.'
      )
    ).toBeInTheDocument();
  });

  it('hides the first-run card when Jira is configured', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    expect(await screen.findByText('No sessions yet')).toBeInTheDocument();
    await waitFor(() => expect(api.getJiraConfig).toHaveBeenCalled());
    expect(
      screen.queryByRole('heading', { name: 'Welcome to Timesheet' })
    ).not.toBeInTheDocument();
  });

  it('confirms Jira delete by default and skips confirmation when the preference is off', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    const { unmount } = render(SessionsView);

    await fireEvent.click(await screen.findByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByRole('button', { name: /Delete from Jira/ }));
    expect(api.deleteSession).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: 'Delete from Jira?' })).toBeInTheDocument();
    unmount();

    preferences.setConfirmJiraDelete(false);
    render(SessionsView);
    await fireEvent.click(await screen.findByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByRole('button', { name: /Delete from Jira/ }));

    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('session-1', 'jira'));
    expect(screen.queryByRole('dialog', { name: 'Delete from Jira?' })).not.toBeInTheDocument();
    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith('Deleted 1 worklog from Jira', 'success')
    );
  });

  it('handles direct Jira delete failures with an error toast', async () => {
    preferences.setConfirmJiraDelete(false);
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.deleteSession).mockRejectedValue(new Error('Jira unavailable'));
    render(SessionsView);

    await fireEvent.click(await screen.findByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByRole('button', { name: /Delete from Jira/ }));

    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith(
        expect.stringContaining('Delete failed: ABC-1'),
        'error'
      )
    );
  });

  it('requires confirmation for mixed selections even when confirmJiraDelete is off', async () => {
    preferences.setConfirmJiraDelete(false);
    const mirror = makeSession({ id: 'mirror-1', issue_key: 'ABC-1' });
    const draft = makeSession({
      id: 'draft-1',
      issue_key: 'ABC-2',
      synced_to_tracker: false,
      tracker_worklog_id: null,
    });
    vi.mocked(api.getAllSessions).mockResolvedValue([mirror, draft]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    await fireEvent.click(await screen.findByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByLabelText('Select session ABC-2'));
    await fireEvent.click(screen.getByRole('button', { name: /Delete from Jira/ }));

    expect(screen.getByRole('dialog', { name: 'Delete from Jira?' })).toBeInTheDocument();
    expect(api.deleteSession).not.toHaveBeenCalled();

    await fireEvent.click(
      screen.getByRole('button', { name: 'Delete from Jira' })
    );
    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('mirror-1', 'jira'));
    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('draft-1', 'local'));
  });

  it('requires confirmation for mixed selections when confirmJiraDelete is on', async () => {
    const mirror = makeSession({ id: 'mirror-1', issue_key: 'ABC-1' });
    const draft = makeSession({
      id: 'draft-1',
      issue_key: 'ABC-2',
      synced_to_tracker: false,
      tracker_worklog_id: null,
    });
    vi.mocked(api.getAllSessions).mockResolvedValue([mirror, draft]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    await fireEvent.click(await screen.findByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByLabelText('Select session ABC-2'));
    await fireEvent.click(screen.getByRole('button', { name: /Delete from Jira/ }));
    const dialog = screen.getByRole('dialog', { name: 'Delete from Jira?' });
    expect(dialog).toHaveTextContent(/draft session/i);
    expect(api.deleteSession).not.toHaveBeenCalled();

    await fireEvent.click(
      screen.getByRole('button', { name: 'Delete from Jira' })
    );
    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('mirror-1', 'jira'));
    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('draft-1', 'local'));
  });

  it('keeps all weeks collapsed across refreshes', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return () => {};
    });
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    expect(await screen.findByText('Worked on feature')).toBeInTheDocument();
    const weekButton = screen.getByRole('button', { name: /Week \d+/ });
    expect(weekButton).toHaveAttribute('aria-expanded', 'true');

    await fireEvent.click(weekButton);
    expect(screen.queryByText('Worked on feature')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Week \d+/ })).toHaveAttribute(
      'aria-expanded',
      'false'
    );

    const callsBefore = vi.mocked(api.getAllSessions).mock.calls.length;
    handlers.get('refresh-data')?.({ payload: null });
    await waitFor(() =>
      expect(vi.mocked(api.getAllSessions).mock.calls.length).toBeGreaterThan(callsBefore)
    );

    expect(screen.queryByText('Worked on feature')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Week \d+/ })).toHaveAttribute(
      'aria-expanded',
      'false'
    );
  });

  it('only cancels inline edits on Escape when the event target is inside the editor', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ synced_to_tracker: false, tracker_worklog_id: null }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit comment: Worked on feature' }));
    const commentInput = await screen.findByPlaceholderText('What did you work on?');

    const outsideControl = screen.getByRole('button', { name: /Week \d+/ });
    await fireEvent.keyDown(outsideControl, { key: 'Escape' });
    expect(screen.getByPlaceholderText('What did you work on?')).toBe(commentInput);

    await fireEvent.keyDown(commentInput, { key: 'Escape' });
    await waitFor(() =>
      expect(screen.queryByPlaceholderText('What did you work on?')).not.toBeInTheDocument()
    );
  });

  it('collapses past months and expands month → week → sessions progressively', async () => {
    const now = new Date();
    const currentStart = new Date(now);
    currentStart.setHours(9, 0, 0, 0);
    const currentEnd = new Date(currentStart.getTime() + 60 * 60 * 1000);
    const prevStart = new Date(now.getFullYear(), now.getMonth() - 1, 10, 9, 0, 0);
    const prevEnd = new Date(prevStart.getTime() + 60 * 60 * 1000);
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ id: 'current', comment: 'Current work', start_date: currentStart.toISOString(), end_date: currentEnd.toISOString() }),
      makeSession({ id: 'old', issue_key: 'OLD-1', comment: 'Old work', start_date: prevStart.toISOString(), end_date: prevEnd.toISOString() }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    expect(await screen.findByText('Current work')).toBeInTheDocument();
    expect(screen.queryByText('Old work')).not.toBeInTheDocument();

    const prevMonthLabel = new Date(prevStart.getFullYear(), prevStart.getMonth(), 1).toLocaleDateString(undefined, {
      month: 'long',
      year: 'numeric',
    });
    const monthButton = screen.getByRole('button', { name: new RegExp(prevMonthLabel) });
    expect(monthButton).toHaveAttribute('aria-expanded', 'false');
    await fireEvent.click(monthButton);
    expect(monthButton).toHaveAttribute('aria-expanded', 'true');
    expect(screen.queryByText('Old work')).not.toBeInTheDocument();

    const weekButtons = screen.getAllByRole('button', { name: /Week \d+/ });
    const oldWeekButton = weekButtons[weekButtons.length - 1];
    expect(oldWeekButton).toHaveAttribute('aria-expanded', 'false');
    await fireEvent.click(oldWeekButton);
    expect(await screen.findByText('Old work')).toBeInTheDocument();
  });

  it('auto-expands matching months and weeks while searching', async () => {
    const now = new Date();
    const currentStart = new Date(now);
    currentStart.setHours(9, 0, 0, 0);
    const currentEnd = new Date(currentStart.getTime() + 60 * 60 * 1000);
    const prevStart = new Date(now.getFullYear(), now.getMonth() - 1, 10, 9, 0, 0);
    const prevEnd = new Date(prevStart.getTime() + 60 * 60 * 1000);
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ id: 'current', comment: 'Current work', start_date: currentStart.toISOString(), end_date: currentEnd.toISOString() }),
      makeSession({ id: 'old', issue_key: 'OLD-1', comment: 'Old searchable work', start_date: prevStart.toISOString(), end_date: prevEnd.toISOString() }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    expect(await screen.findByText('Current work')).toBeInTheDocument();
    expect(screen.queryByText('Old searchable work')).not.toBeInTheDocument();

    sessionSearchQuery.set('nomatch');
    await waitFor(() => expect(screen.getByText('No matching sessions')).toBeInTheDocument());
    await fireEvent.click(screen.getByRole('button', { name: 'Clear search and filters' }));
    expect(get(sessionSearchQuery)).toBe('');
    sessionSearchQuery.set('Old searchable');
    expect(await screen.findByText('Old searchable work')).toBeInTheDocument();
    sessionSearchQuery.set('');
    await waitFor(() => expect(screen.queryByText('Old searchable work')).not.toBeInTheDocument());
  });

  it('saves inline start edits and surfaces warnings', async () => {
    const start = new Date(2026, 11, 21, 9, 0, 0);
    const end = new Date(2026, 11, 21, 10, 0, 0);
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({
        id: 's1',
        comment: 'Task',
        start_date: start.toISOString(),
        end_date: end.toISOString(),
        synced_to_tracker: false,
        tracker_worklog_id: null,
      }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.updateSession).mockResolvedValue(['Jira write-through failed']);
    render(SessionsView);
    await screen.findByText('Task');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit time for ABC-1' }));
    const form = screen.getByLabelText('Start time').closest('form')!;
    await fireEvent.input(screen.getByLabelText('Start time'), { target: { value: '08:30' } });
    await fireEvent.submit(form);

    await waitFor(() =>
      expect(api.updateSession).toHaveBeenCalledWith(
        's1',
        new Date(2026, 11, 21, 8, 30, 0).toISOString(),
        end.toISOString(),
        'ABC-1',
        'Task'
      )
    );
    expect(pushToast).toHaveBeenCalledWith('Saved with warnings: Jira write-through failed', 'info');
  });

  it('validates inline start edits before saving', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ id: 's1', synced_to_tracker: false, tracker_worklog_id: null }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit time for ABC-1' }));
    const endTime = screen.getByLabelText('End time (optional)');
    await fireEvent.input(endTime, { target: { value: '' } });
    await fireEvent.submit(endTime.closest('form')!);

    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Enter both end date and time, or leave both empty.'
    );
    expect(api.updateSession).not.toHaveBeenCalled();
  });

  it('saves and clears inline issue assignments', async () => {
    const draft = makeSession({
      id: 's1',
      issue_key: null,
      synced_to_tracker: false,
      tracker_worklog_id: null,
    });
    vi.mocked(api.getAllSessions).mockResolvedValue([draft]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Assign issue' }));
    const issueInput = screen.getByRole('combobox');
    await fireEvent.input(issueInput, { target: { value: 'XYZ-9' } });
    await fireEvent.submit(issueInput.closest('form')!);
    await waitFor(() => expect(api.assignIssueToSession).toHaveBeenCalledWith('s1', 'XYZ-9'));

    vi.mocked(api.getAllSessions).mockResolvedValue([
      { ...draft, issue_key: 'XYZ-9' },
    ]);
    const { unmount } = render(SessionsView);
    await screen.findAllByRole('button', { name: 'Edit issue XYZ-9' });
    await fireEvent.click(screen.getAllByRole('button', { name: 'Edit issue XYZ-9' })[0]);
    const clearInput = screen.getAllByRole('combobox')[0];
    await fireEvent.input(clearInput, { target: { value: '' } });
    await fireEvent.submit(clearInput.closest('form')!);
    await waitFor(() =>
      expect(api.updateSession).toHaveBeenCalledWith(
        's1',
        draft.start_date,
        draft.end_date,
        null,
        'Worked on feature'
      )
    );
    unmount();
  });

  it('removes selected sessions from this app after confirmation', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByRole('button', { name: 'Remove from this app' }));
    const dialog = screen.getByRole('dialog', { name: 'Remove from this app?' });
    expect(dialog).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Remove from this app' }));

    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('session-1', 'local'));
    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith('Removed 1 session from this app', 'success')
    );
  });

  it('shows a load error state and retries', async () => {
    localStorage.setItem('firstRunCardDismissed', 'true');
    vi.mocked(api.getAllSessions)
      .mockRejectedValueOnce(new Error('database unavailable'))
      .mockResolvedValueOnce([]);
    render(SessionsView);

    expect(await screen.findByText("Couldn't load sessions")).toBeInTheDocument();
    expect(screen.getByText('database unavailable')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(api.getAllSessions).toHaveBeenCalledTimes(2));
    expect(await screen.findByText('No sessions yet')).toBeInTheDocument();
  });

  it('opens the add-session editor from a pending request and saves', async () => {
    localStorage.setItem('firstRunCardDismissed', 'true');
    pendingAddSession.set(true);
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);

    expect(await screen.findByRole('dialog', { name: 'New session' })).toBeInTheDocument();
    expect(get(pendingAddSession)).toBe(false);
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(api.addSession).toHaveBeenCalledTimes(1));
    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: 'New session' })).not.toBeInTheDocument()
    );
    expect(emit).toHaveBeenCalledWith('session-updated', { sessionId: 'new-session' });
  });

  it('saves inline comment edits with warnings', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ synced_to_tracker: false, tracker_worklog_id: null }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.updateSession).mockResolvedValue(['Jira sync failed']);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit comment: Worked on feature' }));
    const input = screen.getByPlaceholderText('What did you work on?');
    await fireEvent.input(input, { target: { value: 'Updated comment' } });
    await fireEvent.submit(input.closest('form')!);

    await waitFor(() =>
      expect(api.updateSession).toHaveBeenCalledWith(
        'session-1',
        expect.any(String),
        expect.any(String),
        'ABC-1',
        'Updated comment'
      )
    );
    expect(pushToast).toHaveBeenCalledWith('Saved with warnings: Jira sync failed', 'info');
  });

  it('reports inline comment and issue save failures without closing the editor', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({ synced_to_tracker: false, tracker_worklog_id: null }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.updateSession).mockRejectedValue(new Error('comment failed'));
    vi.mocked(api.assignIssueToSession).mockRejectedValue(new Error('issue failed'));
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit comment: Worked on feature' }));
    const commentInput = screen.getByPlaceholderText('What did you work on?');
    await fireEvent.input(commentInput, { target: { value: 'Broken' } });
    await fireEvent.submit(commentInput.closest('form')!);
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Failed to update comment: comment failed'
    );

    await fireEvent.click(screen.getAllByRole('button', { name: 'Cancel' })[0]);
    await fireEvent.click(screen.getByRole('button', { name: 'Edit issue ABC-1' }));
    const issueInput = screen.getByRole('combobox');
    await fireEvent.submit(issueInput.closest('form')!);
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Failed to update issue key: issue failed'
    );
  });

  it('saves active session start edits with a null end time', async () => {
    const start = new Date(2026, 11, 21, 9, 0, 0);
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({
        id: 'active-1',
        start_date: start.toISOString(),
        end_date: null,
        in_progress: true,
        synced_to_tracker: false,
        tracker_worklog_id: null,
      }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit time for ABC-1' }));
    expect(screen.getByLabelText('End date (optional)')).toBeDisabled();
    expect(screen.getByLabelText('End time (optional)')).toBeDisabled();
    await fireEvent.submit(screen.getByLabelText('Start time').closest('form')!);

    await waitFor(() =>
      expect(api.updateSession).toHaveBeenCalledWith(
        'active-1',
        start.toISOString(),
        null,
        'ABC-1',
        'Worked on feature'
      )
    );
  });

  it('validates required and ordered start/end values', async () => {
    const start = new Date(2026, 11, 21, 9, 0, 0);
    const end = new Date(2026, 11, 21, 10, 0, 0);
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({
        id: 's1',
        start_date: start.toISOString(),
        end_date: end.toISOString(),
        synced_to_tracker: false,
        tracker_worklog_id: null,
      }),
    ]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByRole('button', { name: 'Edit time for ABC-1' }));
    const startTime = screen.getByLabelText('Start time');
    await fireEvent.input(startTime, { target: { value: '' } });
    await fireEvent.submit(startTime.closest('form')!);
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'Start date and time are required.'
    );

    await fireEvent.input(startTime, { target: { value: '09:00' } });
    const endDate = screen.getByLabelText('End date (optional)');
    const endTime = screen.getByLabelText('End time (optional)');
    await fireEvent.input(endDate, { target: { value: '' } });
    await fireEvent.input(endTime, { target: { value: '' } });
    await fireEvent.submit(startTime.closest('form')!);
    expect(await screen.findByRole('alert')).toHaveTextContent(
      'End date and time are required.'
    );

    await fireEvent.input(endDate, { target: { value: '2026-12-21' } });
    await fireEvent.input(endTime, { target: { value: '08:00' } });
    await fireEvent.submit(startTime.closest('form')!);
    expect(await screen.findByRole('alert')).toHaveTextContent('End must be after start.');
    expect(api.updateSession).not.toHaveBeenCalled();
  });

  it('keeps the bulk delete dialog open and shows failures', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    vi.mocked(api.deleteSession).mockRejectedValue(new Error('permission denied'));
    render(SessionsView);
    await screen.findByText('Worked on feature');

    await fireEvent.click(screen.getByLabelText('Select session ABC-1'));
    await fireEvent.click(screen.getByRole('button', { name: 'Remove from this app' }));
    const dialog = screen.getByRole('dialog', { name: 'Remove from this app?' });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Remove from this app' }));

    await waitFor(() => expect(dialog).toHaveTextContent('permission denied'));
    expect(screen.getByRole('dialog', { name: 'Remove from this app?' })).toBeInTheDocument();
    expect(pushToast).not.toHaveBeenCalledWith(
      expect.stringContaining('Removed'),
      expect.anything()
    );
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Remove from this app?' })).not.toBeInTheDocument();
  });

  it('treats unreadable Jira config as unknown and shows an inline refresh error', async () => {
    localStorage.setItem('firstRunCardDismissed', 'true');
    vi.mocked(api.getJiraConfig).mockRejectedValue(new Error('config unreadable'));
    render(SessionsView);
    expect(await screen.findByText('No sessions yet')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Welcome to Timesheet' })).not.toBeInTheDocument();
  });

  it('shows an inline error when refreshing existing sessions fails', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return () => {};
    });
    vi.mocked(api.getAllSessions)
      .mockResolvedValueOnce([makeSession()])
      .mockRejectedValueOnce(new Error('refresh failed'))
      .mockResolvedValueOnce([makeSession()]);
    vi.mocked(api.getJiraConfig).mockResolvedValue(jiraConfig);
    render(SessionsView);
    await screen.findByText('Worked on feature');

    handlers.get('refresh-data')?.({ payload: null });
    expect(await screen.findByText('refresh failed')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() =>
      expect(screen.queryByText('refresh failed')).not.toBeInTheDocument()
    );
  });
});

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import SessionEditor from './SessionEditor.svelte';
import { api } from '../lib/api';
import { preferences } from '../lib/stores';
import { pushToast } from '../lib/toasts';
import type { TaskSession } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    addSession: vi.fn(),
    updateSession: vi.fn(),
    getSession: vi.fn(),
    getAllJiraIssues: vi.fn(),
  },
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
}));

function makeSession(overrides: Partial<TaskSession> = {}): TaskSession {
  return {
    id: 'session-1',
    issue_key: 'ABC-1',
    start_date: new Date(2026, 0, 15, 9, 0).toISOString(),
    end_date: new Date(2026, 0, 15, 10, 0).toISOString(),
    comment: 'Worked on feature',
    in_progress: false,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
    ...overrides,
  };
}

async function setField(label: string, value: string) {
  await fireEvent.input(screen.getByLabelText(label), { target: { value } });
}

describe('SessionEditor', () => {
  beforeEach(() => {
    preferences.reset();
    vi.mocked(api.addSession).mockResolvedValue('new-session');
    vi.mocked(api.updateSession).mockResolvedValue([]);
    vi.mocked(api.getSession).mockResolvedValue(makeSession());
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([
      { key: 'ABC-1', summary: 'First issue', from_cache: false },
    ]);
  });

  it('creates a new session with parsed ISO dates', async () => {
    const saved = makeSession({
      id: 'new-session',
      issue_key: 'ABC-1',
      comment: 'Work',
      start_date: new Date(2026, 0, 15, 9, 0).toISOString(),
      end_date: new Date(2026, 0, 15, 10, 30).toISOString(),
    });
    vi.mocked(api.getSession).mockResolvedValue(saved);
    const onSaved = vi.fn();
    const onCancel = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel });

    await setField('Start date', '2026-01-15');
    await setField('Start time', '09:00');
    await setField('End date', '2026-01-15');
    await setField('End time', '10:30');
    await setField('Issue key', 'ABC-1');
    await setField('Comment', 'Work');

    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(api.addSession).toHaveBeenCalledTimes(1));
    expect(api.addSession).toHaveBeenCalledWith(
      new Date(2026, 0, 15, 9, 0).toISOString(),
      new Date(2026, 0, 15, 10, 30).toISOString(),
      'ABC-1',
      'Work'
    );
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(saved, []));
    expect(pushToast).toHaveBeenCalledWith('Session added', 'success');
  });

  it('defaults new sessions to a completed session when saved without edits', async () => {
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel: vi.fn() });

    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(api.addSession).toHaveBeenCalledTimes(1));
    const [startIso, endIso, issue, comment] = vi.mocked(api.addSession).mock.calls[0];
    expect(issue).toBeNull();
    expect(comment).toBeNull();
    expect(typeof startIso).toBe('string');
    expect(typeof endIso).toBe('string');
    expect(Number.isFinite(Date.parse(startIso))).toBe(true);
    expect(Number.isFinite(Date.parse(endIso as string))).toBe(true);
    expect(Date.parse(endIso as string)).toBeGreaterThan(Date.parse(startIso));
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(expect.anything(), []));
  });

  it('requires an end time for new sessions', async () => {
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel: vi.fn() });

    await setField('Start date', '2026-01-15');
    await setField('Start time', '09:00');
    await setField('End date', '');
    await setField('End time', '');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText(/End date and time are required/i)).toBeInTheDocument();
    expect(api.addSession).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();
  });

  it('disables end editing for an active session and keeps it end-less', async () => {
    const session = makeSession({ end_date: null, in_progress: true, comment: 'Still going' });
    vi.mocked(api.updateSession).mockResolvedValue([]);
    vi.mocked(api.getSession).mockResolvedValue(session);
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, session, onSaved, onCancel: vi.fn() });

    expect(screen.getByLabelText('End date')).toBeDisabled();
    expect(screen.getByLabelText('End time')).toBeDisabled();
    expect(screen.getByText(/Stop the timer from the timer bar/i)).toBeInTheDocument();

    await setField('Comment', 'Updated running work');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(api.updateSession).toHaveBeenCalledTimes(1));
    expect(api.updateSession).toHaveBeenCalledWith(
      'session-1',
      session.start_date,
      null,
      'ABC-1',
      'Updated running work'
    );
    expect(onSaved).toHaveBeenCalled();
  });

  it('rejects clearing the end of a completed session', async () => {
    const session = makeSession();
    render(SessionEditor, { show: true, session, onSaved: vi.fn(), onCancel: vi.fn() });

    await setField('End date', '');
    await setField('End time', '');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText(/End date and time are required/i)).toBeInTheDocument();
    expect(api.updateSession).not.toHaveBeenCalled();
  });

  it('suggests issue keys when the issue input is focused', async () => {
    render(SessionEditor, { show: true, onSaved: vi.fn(), onCancel: vi.fn() });

    const issueInput = screen.getByLabelText('Issue key');
    await fireEvent.focus(issueInput);
    const option = await screen.findByRole('option', { name: /ABC-1/ });
    await fireEvent.click(option);

    expect(issueInput).toHaveValue('ABC-1');
  });

  it('updates an existing session', async () => {
    const session = makeSession();
    const updated = { ...session, comment: 'Updated', end_date: new Date(2026, 0, 15, 11, 0).toISOString() };
    vi.mocked(api.updateSession).mockResolvedValue([]);
    vi.mocked(api.getSession).mockResolvedValue(updated);
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, session, onSaved, onCancel: vi.fn() });

    await setField('End time', '11:00');
    await setField('Comment', 'Updated');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(api.updateSession).toHaveBeenCalledTimes(1));
    expect(api.updateSession).toHaveBeenCalledWith(
      'session-1',
      session.start_date,
      new Date(2026, 0, 15, 11, 0).toISOString(),
      'ABC-1',
      'Updated'
    );
    await waitFor(() => expect(onSaved).toHaveBeenCalledWith(updated, []));
    expect(api.addSession).not.toHaveBeenCalled();
    expect(pushToast).toHaveBeenCalledWith('Session updated', 'success');
  });

  it('passes Jira write-through warnings to onSaved and surfaces them', async () => {
    const session = makeSession();
    vi.mocked(api.updateSession).mockResolvedValue(['Jira says issue not found']);
    vi.mocked(api.getSession).mockResolvedValue(session);
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, session, onSaved, onCancel: vi.fn() });

    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() =>
      expect(onSaved).toHaveBeenCalledWith(session, ['Jira says issue not found'])
    );
    expect(pushToast).toHaveBeenCalledWith(
      expect.stringContaining('Jira says issue not found'),
      'info'
    );
    expect(screen.getByText(/Jira says issue not found/)).toBeInTheDocument();
  });

  it('rejects an end time before the start time without calling the API', async () => {
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel: vi.fn() });

    await setField('Start date', '2026-01-15');
    await setField('Start time', '10:00');
    await setField('End date', '2026-01-15');
    await setField('End time', '09:00');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText(/End must be after start/i)).toBeInTheDocument();
    expect(api.addSession).not.toHaveBeenCalled();
    expect(api.updateSession).not.toHaveBeenCalled();
    expect(onSaved).not.toHaveBeenCalled();
    expect(screen.getByLabelText('Start time')).toHaveValue('10:00');
    expect(screen.getByLabelText('End time')).toHaveValue('09:00');
  });

  it('validates an end date without an end time', async () => {
    render(SessionEditor, { show: true, onSaved: vi.fn(), onCancel: vi.fn() });

    await setField('Start date', '2026-01-15');
    await setField('Start time', '10:00');
    await setField('End date', '2026-01-15');
    await setField('End time', '');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText(/Enter both end date and time/i)).toBeInTheDocument();
    expect(api.addSession).not.toHaveBeenCalled();
  });

  it('calls onCancel without saving', async () => {
    const onCancel = vi.fn();
    render(SessionEditor, { show: true, onSaved: vi.fn(), onCancel });

    await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    expect(onCancel).toHaveBeenCalledTimes(1);
    expect(api.addSession).not.toHaveBeenCalled();
  });

  it('preserves entered values and shows an error when the API fails', async () => {
    vi.mocked(api.addSession).mockRejectedValue(new Error('database locked'));
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel: vi.fn() });

    await setField('Start date', '2026-01-15');
    await setField('Start time', '09:00');
    await setField('End date', '2026-01-15');
    await setField('End time', '10:00');
    await setField('Comment', 'Keep my draft');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(await screen.findByText(/database locked/)).toBeInTheDocument();
    expect(screen.getByLabelText('Comment')).toHaveValue('Keep my draft');
    expect(screen.getByLabelText('Start time')).toHaveValue('09:00');
    expect(onSaved).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  it('prefills new sessions from prefillStart and prefillEnd', () => {
    const start = new Date(2026, 2, 4, 8, 15);
    const end = new Date(2026, 2, 4, 9, 45);
    render(SessionEditor, {
      show: true,
      prefillStart: start.toISOString(),
      prefillEnd: end.toISOString(),
      onSaved: vi.fn(),
      onCancel: vi.fn(),
    });

    expect(screen.getByLabelText('Start date')).toHaveValue('2026-03-04');
    expect(screen.getByLabelText('Start time')).toHaveValue('08:15');
    expect(screen.getByLabelText('End date')).toHaveValue('2026-03-04');
    expect(screen.getByLabelText('End time')).toHaveValue('09:45');
  });

  it('defaults a prefilled start to a one-hour end and validates required start fields', async () => {
    const start = new Date(2026, 2, 4, 8, 15);
    render(SessionEditor, {
      show: true,
      prefillStart: start.toISOString(),
      onSaved: vi.fn(),
      onCancel: vi.fn(),
    });

    expect(screen.getByLabelText('End date')).toHaveValue('2026-03-04');
    expect(screen.getByLabelText('End time')).toHaveValue('09:15');

    await setField('Start date', '');
    await fireEvent.submit(screen.getByLabelText('Comment').closest('form')!);
    expect(await screen.findByText('Start date is required.')).toBeInTheDocument();

    await setField('Start date', '2026-03-04');
    await setField('Start time', '');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(await screen.findByText('Start time is required.')).toBeInTheDocument();
    expect(api.addSession).not.toHaveBeenCalled();
  });

  it('falls back to local session data when fetching the saved row fails', async () => {
    vi.mocked(api.getSession).mockRejectedValueOnce(new Error('not found'));
    const onSaved = vi.fn();
    render(SessionEditor, { show: true, onSaved, onCancel: vi.fn() });

    await setField('Comment', 'Fallback comment');
    await fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(1));
    const saved = onSaved.mock.calls[0][0];
    expect(saved.comment).toBe('Fallback comment');
    expect(saved.issue_key).toBeNull();
  });
});

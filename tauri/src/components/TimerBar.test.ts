import { beforeEach, describe, expect, it, vi } from 'vitest';
import { tick } from 'svelte';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { listen } from '@tauri-apps/api/event';
import TimerBar from './TimerBar.svelte';
import { api } from '../lib/api';
import { preferences, requestStartTimer, sleepPrompt } from '../lib/stores';
import { pushToast } from '../lib/toasts';
import type { TaskSession } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getActiveTimer: vi.fn(),
    getCurrentTime: vi.fn(),
    startTimer: vi.fn(),
    stopTimer: vi.fn(),
    updateActiveTimer: vi.fn(),
    discardActiveTimer: vi.fn(),
    getAllJiraIssues: vi.fn(),
    sleepAction: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
  emit: vi.fn(() => Promise.resolve()),
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
}));

function makeActive(overrides: Partial<TaskSession> = {}): TaskSession {
  return {
    id: 'active-1',
    issue_key: 'PROJ-1',
    start_date: new Date(Date.now() - 83_000).toISOString(),
    end_date: null,
    comment: 'Fixing bug',
    in_progress: true,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
    ...overrides,
  };
}

describe('TimerBar', () => {
  beforeEach(() => {
    preferences.reset();
    sleepPrompt.set(null);

    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:00:00');
    vi.mocked(api.startTimer).mockResolvedValue('started');
    vi.mocked(api.stopTimer).mockResolvedValue(makeActive({ in_progress: false }));
    vi.mocked(api.updateActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.discardActiveTimer).mockResolvedValue(undefined);
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([
      { key: 'ABC-1', summary: 'First issue', from_cache: false },
      { key: 'ABC-2', summary: 'Second issue', from_cache: true },
    ]);
    vi.mocked(api.sleepAction).mockResolvedValue(undefined);
    vi.mocked(listen).mockResolvedValue(vi.fn());
  });

  it('renders the Start timer button when idle', async () => {
    render(TimerBar);

    expect(await screen.findByRole('button', { name: 'Start timer' })).toBeInTheDocument();
  });

  it('opens the start editor and selects an issue from the input suggestions', async () => {
    render(TimerBar);

    const startButton = await screen.findByRole('button', { name: 'Start timer' });
    await fireEvent.click(startButton);

    const dialog = screen.getByRole('dialog', { name: 'Start timer' });
    const issueInput = within(dialog).getByLabelText('Issue key');
    await fireEvent.focus(issueInput);
    const option = await screen.findByRole('option', { name: /ABC-1/ });
    await fireEvent.click(option);

    expect(within(dialog).getByLabelText('Issue key')).toHaveValue('ABC-1');

    await fireEvent.input(within(dialog).getByLabelText('Comment (optional)'), {
      target: { value: '  Working on feature  ' },
    });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Start timer' }));

    await waitFor(() => {
      expect(api.startTimer).toHaveBeenCalledWith('ABC-1', 'Working on feature');
    });
    expect(screen.queryByRole('dialog', { name: 'Start timer' })).not.toBeInTheDocument();
  });

  it('starts a timer without an issue or comment', async () => {
    render(TimerBar);

    await fireEvent.click(await screen.findByRole('button', { name: 'Start timer' }));
    const dialog = screen.getByRole('dialog', { name: 'Start timer' });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Start timer' }));

    await waitFor(() => {
      expect(api.startTimer).toHaveBeenCalledWith(undefined, undefined);
    });
  });

  it('shows default-project suggestions and searches across all issues when typing', async () => {
    preferences.setDefaultProject('ABC');
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([
      { key: 'ABC-1', summary: 'First issue', from_cache: false },
      { key: 'XYZ-2', summary: 'Beta issue', from_cache: true },
    ]);

    render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Start timer' }));
    const dialog = screen.getByRole('dialog', { name: 'Start timer' });
    const issueInput = within(dialog).getByLabelText('Issue key');
    await fireEvent.focus(issueInput);

    expect(await screen.findByRole('option', { name: /ABC-1/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /XYZ-2/ })).not.toBeInTheDocument();

    await fireEvent.input(issueInput, { target: { value: 'beta' } });
    expect(screen.queryByRole('option', { name: /ABC-1/ })).not.toBeInTheDocument();
    expect(await screen.findByRole('option', { name: /XYZ-2/ })).toBeInTheDocument();
  });

  it('renders the running timer with elapsed time, issue, comment, Stop and Discard', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);

    expect(await screen.findByText('00:01:23')).toBeInTheDocument();
    expect(screen.getByText('PROJ-1')).toBeInTheDocument();
    expect(screen.getByText('Fixing bug')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Stop' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Discard' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Start timer' })).not.toBeInTheDocument();
  });

  it('edits the running timer issue and comment', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Edit timer details' }));

    const dialog = screen.getByRole('dialog', { name: 'Edit timer' });
    await fireEvent.input(within(dialog).getByLabelText('Issue key'), {
      target: { value: 'ABC-2' },
    });
    await fireEvent.input(within(dialog).getByLabelText('Comment'), {
      target: { value: ' Updated comment ' },
    });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));

    await waitFor(() => {
      expect(api.updateActiveTimer).toHaveBeenCalledWith('ABC-2', 'Updated comment');
    });
  });

  it('opens stop review and only calls stopTimer on confirm; cancel keeps the timer running', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));

    let dialog = screen.getByRole('dialog', { name: 'Stop timer' });
    expect(within(dialog).getByText(/\d{2}:\d{2}:\d{2}/)).toBeInTheDocument();
    expect(api.stopTimer).not.toHaveBeenCalled();

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Stop timer' })).not.toBeInTheDocument();
    expect(api.stopTimer).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Stop' })).toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    dialog = screen.getByRole('dialog', { name: 'Stop timer' });
    await fireEvent.input(within(dialog).getByLabelText('Comment'), {
      target: { value: '  Finished task  ' },
    });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Save session' }));

    await waitFor(() => {
      expect(api.stopTimer).toHaveBeenCalledWith('Finished task');
    });
    expect(pushToast).toHaveBeenCalledWith('Session saved', 'success');
  });

  it('sends an explicit empty comment when the stop review comment is cleared', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive({ comment: 'Old comment' }));
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Stop' }));
    const dialog = screen.getByRole('dialog', { name: 'Stop timer' });
    const commentField = within(dialog).getByLabelText('Comment');
    expect(commentField).toHaveValue('Old comment');

    await fireEvent.input(commentField, { target: { value: '' } });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Save session' }));

    await waitFor(() => expect(api.stopTimer).toHaveBeenCalledWith(''));
  });

  it('derives elapsed time from the active session start when backend timer state is stopped', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:00:00');

    render(TimerBar);

    expect(await screen.findByText(/^00:01:\d{2}$/)).toBeInTheDocument();
    expect(screen.queryByText('00:00:00')).not.toBeInTheDocument();
  });

  it('confirms Discard with issue and duration before calling discardActiveTimer', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Discard' }));

    const dialog = screen.getByRole('dialog', { name: 'Discard timer?' });
    expect(dialog).toHaveTextContent('PROJ-1');
    expect(dialog).toHaveTextContent(/\d{2}:\d{2}:\d{2}/);
    expect(api.discardActiveTimer).not.toHaveBeenCalled();

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Discard' }));

    await waitFor(() => {
      expect(api.discardActiveTimer).toHaveBeenCalledTimes(1);
    });
  });

  it('updates elapsed time from timer-update events and cleans up listeners on unmount', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:00:01');

    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return unlisten;
    });

    const { unmount } = render(TimerBar);
    await screen.findByText('00:00:01');
    await waitFor(() => expect(handlers.size).toBe(4));

    handlers.get('timer-update')?.({ payload: { time: '00:05:00', in_progress: true } });
    expect(await screen.findByText('00:05:00')).toBeInTheDocument();

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(4);
  });

  it('shows the sleep prompt and maps actions to sleepAction', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar);
    await screen.findByRole('button', { name: 'Stop' });

    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'PROJ-1' });
    const prompt = await screen.findByRole('region', { name: 'Sleep prompt' });
    expect(prompt).toHaveTextContent('15m');
    expect(within(prompt).getByRole('button', { name: 'Keep working' })).toBeInTheDocument();
    expect(within(prompt).getByRole('button', { name: 'Stop at sleep' })).toBeInTheDocument();
    expect(within(prompt).getByRole('button', { name: 'Worked on something else' })).toBeInTheDocument();
    expect(within(prompt).getByRole('button', { name: 'Stop & start new' })).toBeInTheDocument();

    await fireEvent.click(within(prompt).getByRole('button', { name: 'Stop at sleep' }));

    await waitFor(() => {
      expect(api.sleepAction).toHaveBeenCalledWith('stop_at_sleep');
    });
    await waitFor(() => {
      expect(screen.queryByRole('region', { name: 'Sleep prompt' })).not.toBeInTheDocument();
    });
  });

  it('renders the sleep prompt only from the compact variant', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');

    render(TimerBar, { variant: 'expanded' });
    await screen.findByRole('button', { name: 'Stop' });

    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'PROJ-1' });
    await tick();
    expect(screen.queryByRole('region', { name: 'Sleep prompt' })).not.toBeInTheDocument();
  });

  it('clears a previous sleep action error when a new prompt arrives', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');
    vi.mocked(api.sleepAction).mockRejectedValueOnce('backend failed');

    render(TimerBar);
    await screen.findByRole('button', { name: 'Stop' });

    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'PROJ-1' });
    const prompt = await screen.findByRole('region', { name: 'Sleep prompt' });
    await fireEvent.click(within(prompt).getByRole('button', { name: 'Keep working' }));
    expect(await within(prompt).findByRole('alert')).toHaveTextContent('backend failed');

    sleepPrompt.set({ sleepDuration: '30m', issueKey: 'PROJ-2' });
    await waitFor(() => {
      expect(screen.getByRole('region', { name: 'Sleep prompt' })).toHaveTextContent('30m');
      expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    });
  });

  it('clears the sleep prompt and refreshes the timer when backend reports sleep-handled', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return () => {};
    });

    render(TimerBar);
    await screen.findByRole('button', { name: 'Stop' });
    sleepPrompt.set({ sleepDuration: '15m', issueKey: 'PROJ-1' });
    expect(await screen.findByRole('region', { name: 'Sleep prompt' })).toBeInTheDocument();

    const callsBefore = vi.mocked(api.getActiveTimer).mock.calls.length;
    handlers.get('sleep-handled')?.({ payload: 'stop_at_sleep' });

    await waitFor(() => {
      expect(screen.queryByRole('region', { name: 'Sleep prompt' })).not.toBeInTheDocument();
    });
    await waitFor(() =>
      expect(vi.mocked(api.getActiveTimer).mock.calls.length).toBeGreaterThan(callsBefore)
    );
  });

  it('shows a load error with retry and recovers', async () => {
    vi.mocked(api.getActiveTimer)
      .mockRejectedValueOnce(new Error('timer endpoint failed'))
      .mockResolvedValueOnce(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');
    render(TimerBar);

    expect(await screen.findByText('timer endpoint failed')).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Retry' }));
    expect(await screen.findByText('PROJ-1')).toBeInTheDocument();
  });

  it('opens the start editor from a title-bar request and expanded variant', async () => {
    render(TimerBar, { variant: 'expanded' });
    expect(await screen.findByRole('button', { name: 'Start timer' })).toBeInTheDocument();
    requestStartTimer();
    expect(await screen.findByRole('dialog', { name: 'Start timer' })).toBeInTheDocument();
  });

  it('reports start, edit, stop, and discard failures inline', async () => {
    vi.mocked(api.startTimer).mockRejectedValueOnce(new Error('start failed'));
    const { unmount } = render(TimerBar);
    await fireEvent.click(await screen.findByRole('button', { name: 'Start timer' }));
    await fireEvent.click(
      within(screen.getByRole('dialog', { name: 'Start timer' })).getByRole('button', {
        name: 'Start timer',
      })
    );
    expect(await screen.findByRole('alert')).toHaveTextContent('start failed');
    await fireEvent.click(
      within(screen.getByRole('dialog', { name: 'Start timer' })).getByRole('button', {
        name: 'Cancel',
      })
    );
    unmount();

    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive({ issue_key: null }));
    vi.mocked(api.getCurrentTime).mockResolvedValue('00:01:23');
    vi.mocked(api.updateActiveTimer).mockRejectedValueOnce(new Error('edit failed'));
    vi.mocked(api.stopTimer).mockRejectedValueOnce(new Error('stop failed'));
    vi.mocked(api.discardActiveTimer).mockRejectedValueOnce(new Error('discard failed'));
    render(TimerBar);
    await screen.findByRole('button', { name: 'Edit timer details' });

    await fireEvent.click(screen.getByRole('button', { name: 'Edit timer details' }));
    const editDialog = screen.getByRole('dialog', { name: 'Edit timer' });
    await fireEvent.click(within(editDialog).getByRole('button', { name: 'Save' }));
    expect(await within(editDialog).findByRole('alert')).toHaveTextContent('edit failed');
    await fireEvent.click(within(editDialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Edit timer' })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    const stopDialog = screen.getByRole('dialog', { name: 'Stop timer' });
    await fireEvent.click(within(stopDialog).getByRole('button', { name: 'Save session' }));
    expect(await within(stopDialog).findByRole('alert')).toHaveTextContent('stop failed');
    await fireEvent.click(within(stopDialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Stop timer' })).not.toBeInTheDocument();

    await fireEvent.click(screen.getByRole('button', { name: 'Discard' }));
    const discardDialog = screen.getByRole('dialog', { name: 'Discard timer?' });
    expect(discardDialog).toHaveTextContent('with no issue');
    await fireEvent.click(within(discardDialog).getByRole('button', { name: 'Discard' }));
    expect(await within(discardDialog).findByRole('alert')).toHaveTextContent('discard failed');
    await fireEvent.click(within(discardDialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Discard timer?' })).not.toBeInTheDocument();
  });

  it('refreshes on timer-started/session-updated events and handles unformatted backend time', async () => {
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeActive());
    vi.mocked(api.getCurrentTime).mockResolvedValue('not-a-time');
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return () => {};
    });
    render(TimerBar);
    expect(await screen.findByText(/^00:0[12]:\d{2}$/)).toBeInTheDocument();

    const callsBefore = vi.mocked(api.getActiveTimer).mock.calls.length;
    handlers.get('timer-started')?.({ payload: null });
    handlers.get('session-updated')?.({ payload: null });
    handlers.get('timer-update')?.({ payload: { time: 'bogus', in_progress: false } });
    await waitFor(() =>
      expect(vi.mocked(api.getActiveTimer).mock.calls.length).toBeGreaterThanOrEqual(
        callsBefore + 3
      )
    );
  });

  it('calls a late listener cleanup if it resolves after unmount', async () => {
    const resolvers: Array<(unlisten: () => void) => void> = [];
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(
      () =>
        new Promise<() => void>((resolve) => {
          resolvers.push(resolve);
        })
    );
    const { unmount } = render(TimerBar);
    await screen.findByRole('button', { name: 'Start timer' });
    unmount();
    resolvers.forEach((resolve) => resolve(unlisten));
    await waitFor(() => expect(unlisten).toHaveBeenCalledTimes(4));
  });
});

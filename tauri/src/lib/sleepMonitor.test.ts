import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { emit, listen } from '@tauri-apps/api/event';
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from '@tauri-apps/plugin-notification';
import { api } from './api';
import { clearSleepPrompt, setSleepPrompt, sleepPrompt } from './stores';
import { handleSleepResponse, initSleepMonitor } from './sleepMonitor';
import type { TaskSession } from './types';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
  emit: vi.fn(),
}));

vi.mock('@tauri-apps/plugin-notification', () => ({
  isPermissionGranted: vi.fn(),
  requestPermission: vi.fn(),
  sendNotification: vi.fn(),
}));

vi.mock('./api', () => ({
  api: {
    getActiveTimer: vi.fn(),
    sleepAction: vi.fn(),
  },
}));

function makeTimer(issueKey: string | null): TaskSession {
  const start = new Date();
  const end = new Date(start.getTime() + 60_000);
  return {
    id: 'timer-1',
    issue_key: issueKey,
    start_date: start.toISOString(),
    end_date: end.toISOString(),
    comment: null,
    in_progress: true,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
  };
}

describe('sleepMonitor', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    clearSleepPrompt();
    vi.mocked(listen).mockResolvedValue(vi.fn());
    vi.mocked(emit).mockResolvedValue(undefined);
    vi.mocked(sendNotification).mockResolvedValue(undefined);
    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
    vi.mocked(api.sleepAction).mockResolvedValue(undefined);
  });

  it('stops when notification permission is denied', async () => {
    vi.mocked(isPermissionGranted).mockResolvedValue(false);
    vi.mocked(requestPermission).mockResolvedValue('denied');

    await initSleepMonitor();

    expect(requestPermission).toHaveBeenCalledTimes(1);
    expect(listen).not.toHaveBeenCalled();
  });

  it('notifies and prompts when an active timer exists after a wake event', async () => {
    vi.mocked(isPermissionGranted).mockResolvedValue(true);
    vi.mocked(api.getActiveTimer).mockResolvedValue(makeTimer('ABC-1'));

    await initSleepMonitor();

    expect(listen).toHaveBeenCalledWith('system-wake', expect.any(Function));
    const handler = vi.mocked(listen).mock.calls[0][1] as (event: {
      payload: unknown;
    }) => Promise<void>;

    await handler({ payload: { sleep_duration_seconds: 5400 } });

    expect(sendNotification).toHaveBeenCalledWith({
      title: 'System Wake Detected',
      body: expect.stringContaining('1h 30m'),
    });
    expect(sendNotification).toHaveBeenCalledWith({
      title: 'System Wake Detected',
      body: expect.stringContaining('ABC-1'),
    });
    expect(get(sleepPrompt)).toEqual({ sleepDuration: '1h 30m', issueKey: 'ABC-1' });
    expect(emit).toHaveBeenCalledWith('show-sleep-dialog', {
      sleepDuration: '1h 30m',
      issueKey: 'ABC-1',
    });
  });

  it('skips the prompt when no timer is active and formats minute-only durations', async () => {
    vi.mocked(isPermissionGranted).mockResolvedValue(true);

    await initSleepMonitor();
    const handler = vi.mocked(listen).mock.calls[0][1] as (event: {
      payload: unknown;
    }) => Promise<void>;

    await handler({ payload: { sleep_duration_seconds: 900 } });
    expect(sendNotification).not.toHaveBeenCalled();
    expect(get(sleepPrompt)).toBeNull();

    vi.mocked(api.getActiveTimer).mockResolvedValue(makeTimer(null));
    await handler({ payload: { sleep_duration_seconds: 900 } });

    expect(sendNotification).toHaveBeenCalledWith({
      title: 'System Wake Detected',
      body: expect.stringContaining('15m'),
    });
    expect(get(sleepPrompt)).toEqual({ sleepDuration: '15m', issueKey: null });
  });

  it('sends the chosen action and clears the pending prompt', async () => {
    setSleepPrompt({ sleepDuration: '5m', issueKey: 'ABC-1' });

    await handleSleepResponse('stop_at_sleep');

    expect(api.sleepAction).toHaveBeenCalledWith('stop_at_sleep');
    expect(get(sleepPrompt)).toBeNull();
  });
});

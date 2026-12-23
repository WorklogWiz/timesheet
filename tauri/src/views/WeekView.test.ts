import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { listen } from '@tauri-apps/api/event';
import WeekView from './WeekView.svelte';
import { api } from '../lib/api';
import { preferences } from '../lib/stores';
import {
  shiftWeek,
  weekNavigationToken,
  weekScrollMode,
  weekStart,
} from '../lib/weekNavigation';
import { WORK_START_HOUR, HOUR_HEIGHT } from '../lib/week';
import type { TaskSession } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getAllSessions: vi.fn(),
    getActiveTimer: vi.fn(),
    addSession: vi.fn(),
    updateSession: vi.fn(),
    getSession: vi.fn(),
    getAllJiraIssues: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => vi.fn()),
  emit: vi.fn(() => Promise.resolve()),
}));

function makeSession(
  id: string,
  start: Date,
  end: Date,
  overrides: Partial<TaskSession> = {}
): TaskSession {
  return {
    id,
    issue_key: 'ABC-1',
    start_date: start.toISOString(),
    end_date: end.toISOString(),
    comment: 'Worked on feature',
    in_progress: false,
    synced_to_tracker: true,
    tracker_worklog_id: `worklog-${id}`,
    time_codes: [],
    ...overrides,
  };
}

describe('WeekView', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    localStorage.clear();
    preferences.reset();
    weekStart.set(new Date(2026, 11, 14));
    weekNavigationToken.set(0);
    weekScrollMode.set('restore');
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
    vi.mocked(api.addSession).mockResolvedValue('new-session');
    vi.mocked(api.updateSession).mockResolvedValue([]);
    vi.mocked(api.getSession).mockResolvedValue(null);
    vi.mocked(api.getAllJiraIssues).mockResolvedValue([]);
    vi.mocked(listen).mockResolvedValue(vi.fn());
  });

  it('applies the working-hours scroll when first shown after mounting hidden', async () => {
    const { rerender } = render(WeekView, { visible: false });
    const calendar = await screen.findByRole('region', { name: 'Weekly calendar' });
    expect(calendar.scrollTop).toBe(0);

    await rerender({ visible: true });

    await waitFor(() => {
      expect(calendar.scrollTop).toBe(WORK_START_HOUR * HOUR_HEIGHT);
    });
  });

  it('restores the last calendar scroll position after being hidden', async () => {
    const { rerender } = render(WeekView, { visible: false });
    const calendar = await screen.findByRole('region', { name: 'Weekly calendar' });
    await rerender({ visible: true });
    await waitFor(() => expect(calendar.scrollTop).toBe(WORK_START_HOUR * HOUR_HEIGHT));

    calendar.scrollTop = 321;
    await fireEvent.scroll(calendar);
    await rerender({ visible: false });
    await rerender({ visible: true });

    await waitFor(() => expect(calendar.scrollTop).toBe(321));
  });

  it('hides weekends by default and shows them from the Week view toggle', async () => {
    render(WeekView);
    await waitFor(() => {
      expect(document.querySelectorAll('.day-column')).toHaveLength(5);
    });

    await fireEvent.click(screen.getByLabelText('Show weekends'));
    await waitFor(() => {
      expect(document.querySelectorAll('.day-column')).toHaveLength(7);
    });
  });

  it('defaults working hours to 08–16 and lets the user configure them', async () => {
    render(WeekView);
    const getBand = () => document.querySelector<HTMLElement>('.working-hours-band');
    await waitFor(() => {
      expect(getBand()).not.toBeNull();
    });
    expect(getBand()).toHaveStyle({ top: `${8 * HOUR_HEIGHT}px`, height: `${8 * HOUR_HEIGHT}px` });

    await fireEvent.click(screen.getByRole('button', { name: /Working hours/ }));
    const dialog = screen.getByRole('dialog', { name: 'Working hours' });
    await fireEvent.change(within(dialog).getByLabelText('Start hour'), {
      target: { value: '9' },
    });
    await fireEvent.change(within(dialog).getByLabelText('End hour'), {
      target: { value: '17' },
    });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Save working hours' }));

    await waitFor(() => {
      expect(getBand()).toHaveStyle({ top: `${9 * HOUR_HEIGHT}px`, height: `${8 * HOUR_HEIGHT}px` });
    });
    expect(JSON.parse(localStorage.getItem('weekWorkingHours') ?? '{}')).toEqual({
      start: 9,
      end: 17,
    });
  });

  it('validates working hours, ignores invalid stored values, and cancels editing', async () => {
    localStorage.setItem('weekWorkingHours', JSON.stringify({ start: 16, end: 8 }));
    render(WeekView);
    const getBand = () => document.querySelector<HTMLElement>('.working-hours-band');
    await waitFor(() => expect(getBand()).not.toBeNull());
    expect(getBand()).toHaveStyle({ top: `${8 * HOUR_HEIGHT}px`, height: `${8 * HOUR_HEIGHT}px` });

    await fireEvent.click(screen.getByRole('button', { name: /Working hours/ }));
    const dialog = screen.getByRole('dialog', { name: 'Working hours' });
    await fireEvent.change(within(dialog).getByLabelText('Start hour'), {
      target: { value: '10' },
    });
    await fireEvent.change(within(dialog).getByLabelText('End hour'), {
      target: { value: '9' },
    });
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Save working hours' }));

    expect(within(dialog).getByRole('alert')).toHaveTextContent('End hour must be after start hour.');
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Working hours' })).not.toBeInTheDocument();
  });

  it('falls back to default working hours when stored JSON is malformed', async () => {
    localStorage.setItem('weekWorkingHours', '{not-json');
    render(WeekView);
    const band = await waitFor(() => {
      const element = document.querySelector<HTMLElement>('.working-hours-band');
      expect(element).not.toBeNull();
      return element!;
    });
    expect(band).toHaveStyle({ top: `${8 * HOUR_HEIGHT}px`, height: `${8 * HOUR_HEIGHT}px` });
  });

  it('renders sessions, opens the editor, and navigates between sessions with arrow keys', async () => {
    const mondaySession = makeSession(
      's1',
      new Date(2026, 11, 14, 9, 0),
      new Date(2026, 11, 14, 10, 0)
    );
    const tuesdaySession = makeSession(
      's2',
      new Date(2026, 11, 15, 9, 30),
      new Date(2026, 11, 15, 10, 0),
      {
        issue_key: null,
        comment: null,
        synced_to_tracker: false,
        tracker_worklog_id: null,
        time_codes: [
          {
            id: 'tc-1',
            name: 'DEV',
            start_date: '2026-12-15T09:30:00Z',
            end_date: '2026-12-15T10:00:00Z',
          },
        ],
      }
    );
    vi.mocked(api.getAllSessions).mockResolvedValue([mondaySession, tuesdaySession]);
    render(WeekView);

    const firstBlock = await waitFor(() => {
      const element = document.querySelector<HTMLButtonElement>('[data-session-id="s1"]');
      expect(element).not.toBeNull();
      return element!;
    });
    expect(firstBlock).toHaveTextContent('ABC-1');
    expect(firstBlock).toHaveTextContent('Worked on feature');
    expect(document.querySelector('[data-session-id="s2"]')).toHaveTextContent('No issue');
    expect(document.querySelector('[data-session-id="s2"]')).toHaveTextContent('DEV');

    firstBlock.focus();
    await fireEvent.keyDown(firstBlock, { key: 'ArrowRight' });
    expect(document.activeElement).toBe(document.querySelector('[data-session-id="s2"]'));

    await fireEvent.keyDown(document.activeElement!, { key: 'ArrowLeft' });
    expect(document.activeElement).toBe(firstBlock);

    await fireEvent.click(firstBlock);
    expect(screen.getByRole('dialog', { name: 'Edit session' })).toBeInTheDocument();
    await fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Edit session' })).not.toBeInTheDocument();
  });

  it('handles week navigation shortcuts and empty-slot clicks', async () => {
    render(WeekView);
    const calendar = await screen.findByRole('region', { name: 'Weekly calendar' });
    calendar.focus();
    const before = get(weekStart).getTime();

    await fireEvent.keyDown(window, { key: ']' });
    expect(get(weekStart).getTime()).toBe(before + 7 * 24 * 60 * 60 * 1000);
    await fireEvent.keyDown(window, { key: '[' });
    expect(get(weekStart).getTime()).toBe(before);
    shiftWeek(7);
    await fireEvent.keyDown(window, { key: 't' });
    expect(get(weekStart).getDay()).toBe(1);

    const slot = document.querySelector<HTMLButtonElement>('.day-slot-layer');
    expect(slot).not.toBeNull();
    await fireEvent.click(slot!, { button: 2 });
    expect(screen.queryByRole('dialog', { name: 'New session' })).not.toBeInTheDocument();
    await fireEvent.click(slot!);
    expect(screen.getByRole('dialog', { name: 'New session' })).toBeInTheDocument();
    expect(get(weekScrollMode)).toBe('restore');
  });

  it('reloads when the first day of week changes and when navigation token updates', async () => {
    render(WeekView);
    await screen.findByRole('region', { name: 'Weekly calendar' });
    await waitFor(() => expect(api.getAllSessions).toHaveBeenCalledTimes(1));

    preferences.setFirstDayOfWeek(0);
    await waitFor(() => expect(api.getAllSessions).toHaveBeenCalledTimes(2));
    expect(get(weekStart).getDay()).toBe(0);

    const calendar = screen.getByRole('region', { name: 'Weekly calendar' });
    calendar.focus();
    weekNavigationToken.update((token) => token + 1);
    await waitFor(() => expect(api.getAllSessions).toHaveBeenCalledTimes(3));
  });

  it('refreshes from Tauri events and cleans up listeners', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return unlisten;
    });
    const { unmount } = render(WeekView);
    await screen.findByRole('region', { name: 'Weekly calendar' });
    await waitFor(() => expect(listen).toHaveBeenCalledTimes(3));

    handlers.get('refresh-data')?.({ payload: null });
    handlers.get('session-updated')?.({ payload: null });
    handlers.get('timer-started')?.({ payload: null });
    await waitFor(() => expect(api.getAllSessions).toHaveBeenCalledTimes(4));

    unmount();
    expect(unlisten).toHaveBeenCalledTimes(3);
  });
});

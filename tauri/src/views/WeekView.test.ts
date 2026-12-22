import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import WeekView from './WeekView.svelte';
import { api } from '../lib/api';
import { preferences } from '../lib/stores';
import { weekStart } from '../lib/weekNavigation';
import { WORK_START_HOUR, HOUR_HEIGHT } from '../lib/week';

vi.mock('../lib/api', () => ({
  api: {
    getAllSessions: vi.fn(),
    getActiveTimer: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(async () => vi.fn()),
  emit: vi.fn(() => Promise.resolve()),
}));

describe('WeekView', () => {
  beforeEach(() => {
    localStorage.clear();
    preferences.reset();
    weekStart.set(new Date(2026, 11, 14));
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.getActiveTimer).mockResolvedValue(null);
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
});

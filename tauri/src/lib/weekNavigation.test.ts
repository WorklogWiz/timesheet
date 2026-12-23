import { beforeEach, describe, expect, it } from 'vitest';
import { get } from 'svelte/store';
import { preferences } from './stores';
import { formatWeekTitle, getWeekStart } from './week';
import {
  goToToday,
  realignWeekStart,
  shiftWeek,
  weekNavigationToken,
  weekScrollMode,
  weekStart,
  weekTitle,
} from './weekNavigation';

describe('weekNavigation', () => {
  beforeEach(() => {
    preferences.reset();
    weekStart.set(new Date(2026, 11, 16));
    weekNavigationToken.set(0);
    weekScrollMode.set('restore');
  });

  it('shifts the visible week and marks navigation for scroll restoration', () => {
    const before = get(weekStart);
    const tokenBefore = get(weekNavigationToken);

    shiftWeek(7);

    const after = get(weekStart);
    expect(after.getTime() - before.getTime()).toBe(7 * 24 * 60 * 60 * 1000);
    expect(get(weekNavigationToken)).toBe(tokenBefore + 1);
    expect(get(weekScrollMode)).toBe('restore');
    expect(get(weekTitle)).toBe(formatWeekTitle(after));
  });

  it('returns to the current week and requests working-hours scroll', () => {
    goToToday();

    expect(get(weekStart).getTime()).toBe(
      getWeekStart(new Date(), get(preferences).firstDayOfWeek).getTime()
    );
    expect(get(weekScrollMode)).toBe('working-hours');
    expect(get(weekNavigationToken)).toBe(1);
  });

  it('realigns the stored week start when the first day of week changes', () => {
    preferences.setFirstDayOfWeek(0);
    weekStart.set(new Date(2026, 11, 16));

    realignWeekStart();

    expect(get(weekStart).getDay()).toBe(0);
  });
});

import { derived, get, writable } from 'svelte/store';
import { preferences } from './stores';
import { formatWeekTitle, getWeekStart } from './week';

export type WeekScrollMode = 'restore' | 'working-hours';

/** The start date of the week currently shown in the Week view and toolbar. */
export const weekStart = writable<Date>(
  getWeekStart(new Date(), get(preferences).firstDayOfWeek)
);

/** Formatted week range title for the unified toolbar. */
export const weekTitle = derived(weekStart, ($weekStart) => formatWeekTitle($weekStart));

/**
 * Incremented whenever a navigation action changes the visible week so the
 * mounted WeekView can preserve focus/scroll and reload sessions.
 */
export const weekNavigationToken = writable(0);

/** How the WeekView should restore scroll after the next navigation action. */
export const weekScrollMode = writable<WeekScrollMode>('restore');

export function shiftWeek(days: number): void {
  weekScrollMode.set('restore');
  weekStart.update((current) => {
    const next = new Date(current);
    next.setDate(next.getDate() + days);
    return next;
  });
  weekNavigationToken.update((token) => token + 1);
}

export function goToToday(): void {
  weekScrollMode.set('working-hours');
  weekStart.set(getWeekStart(new Date(), get(preferences).firstDayOfWeek));
  weekNavigationToken.update((token) => token + 1);
}

export function realignWeekStart(): void {
  const firstDay = get(preferences).firstDayOfWeek;
  weekStart.update((current) => getWeekStart(current, firstDay));
}

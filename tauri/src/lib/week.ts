export const HOUR_HEIGHT = 60;
/** Default visible working-hours range; users can override it in the Week view. */
export const WORK_START_HOUR = 8;
export const WORK_END_HOUR = 16;

const SNAP_MINUTES = 15;
const DAY_MINUTES = 24 * 60;
const MIN_SESSION_BLOCK_HEIGHT = 30;

/** Local midnight of the first day of the week containing `date`. */
export function getWeekStart(date: Date, firstDayOfWeek: 0 | 1 = 1): Date {
  const d = new Date(date);
  const day = d.getDay(); // 0 = Sunday, 1 = Monday, ...
  const diff = firstDayOfWeek === 0 ? day : (day + 6) % 7;
  d.setDate(d.getDate() - diff);
  d.setHours(0, 0, 0, 0);
  return d;
}

/**
 * Convert a pixel offset from the top of a day column into minutes since
 * midnight, snapped to the nearest 15 minutes and clamped to the day.
 */
export function snapTimeFromOffset(offsetY: number, hourHeight: number): number {
  if (!Number.isFinite(offsetY) || !Number.isFinite(hourHeight) || hourHeight <= 0) {
    return 0;
  }
  const rawMinutes = (offsetY / hourHeight) * 60;
  const snapped = Math.round(rawMinutes / SNAP_MINUTES) * SNAP_MINUTES;
  return Math.min(Math.max(snapped, 0), DAY_MINUTES - SNAP_MINUTES);
}

export interface SessionRange {
  start: Date;
  end: Date;
}

/**
 * Build a default session range for a click at `offsetY` within a day column.
 * Defaults to one hour, shrinking to 30 minutes near midnight; the end rolls
 * into the next day if the 30-minute range crosses midnight.
 */
export function getSessionRangeFromOffset(
  offsetY: number,
  hourHeight: number,
  dayDate: Date
): SessionRange {
  const startMinutes = snapTimeFromOffset(offsetY, hourHeight);
  const durationMinutes = startMinutes >= 23 * 60 ? 30 : 60;

  const start = new Date(
    dayDate.getFullYear(),
    dayDate.getMonth(),
    dayDate.getDate(),
    0,
    startMinutes
  );
  const end = new Date(
    dayDate.getFullYear(),
    dayDate.getMonth(),
    dayDate.getDate(),
    0,
    startMinutes + durationMinutes
  );
  return { start, end };
}

function isSameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

function localMinutesOfDay(date: Date): number {
  return date.getHours() * 60 + date.getMinutes();
}

export interface SessionBlockPosition {
  top: string;
  height: string;
}

/**
 * Position a session block within a day column using local wall-clock times
 * (so DST transition days do not shift blocks). Cross-midnight sessions clip
 * at the end of the day; invalid/negative durations fall back to min height.
 */
export function getSessionBlockPosition(
  start: Date,
  end: Date | null,
  now: Date,
  hourHeight: number = HOUR_HEIGHT
): SessionBlockPosition {
  if (!Number.isFinite(start.getTime())) {
    return { top: '0px', height: `${MIN_SESSION_BLOCK_HEIGHT}px` };
  }

  let effectiveEnd: Date;
  if (end === null) {
    effectiveEnd = Number.isFinite(now.getTime()) ? now : start;
  } else {
    effectiveEnd = Number.isFinite(end.getTime()) ? end : start;
  }

  const startMinutes = localMinutesOfDay(start);
  let endMinutes: number;
  if (isSameLocalDay(start, effectiveEnd)) {
    endMinutes = localMinutesOfDay(effectiveEnd);
  } else if (effectiveEnd.getTime() > start.getTime()) {
    // Later local day: clamp to the end of the start day.
    endMinutes = DAY_MINUTES;
  } else {
    endMinutes = 0;
  }

  const clampedStart = Math.max(0, Math.min(DAY_MINUTES, startMinutes));
  const durationMinutes = Math.max(
    0,
    Math.min(DAY_MINUTES, endMinutes) - clampedStart
  );
  const top = (clampedStart / 60) * hourHeight;
  const height = Math.max(
    (durationMinutes / 60) * hourHeight,
    MIN_SESSION_BLOCK_HEIGHT
  );
  return { top: `${top}px`, height: `${height}px` };
}

/** Format a week start date as "Month YYYY - Week N". */
export function formatWeekTitle(weekStart: Date, locale?: string): string {
  const month = weekStart.toLocaleDateString(locale, { month: 'long', year: 'numeric' });
  const year = weekStart.getFullYear();
  const dayOfYear = Math.round(
    (Date.UTC(year, weekStart.getMonth(), weekStart.getDate()) - Date.UTC(year, 0, 1)) /
      (24 * 60 * 60 * 1000)
  );
  const jan1Day = new Date(year, 0, 1).getDay();
  const weekNumber = Math.ceil((dayOfYear + jan1Day + 1) / 7);
  return `${month} - Week ${weekNumber}`;
}

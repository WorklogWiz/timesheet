/**
 * Format elapsed seconds as HH:MM:SS (hours are not wrapped at 24).
 * Negative or non-finite inputs are clamped to zero.
 */
export function formatElapsed(totalSeconds: number): string {
  const safeSeconds =
    Number.isFinite(totalSeconds) && totalSeconds > 0 ? Math.floor(totalSeconds) : 0;
  const hours = Math.floor(safeSeconds / 3600);
  const minutes = Math.floor((safeSeconds % 3600) / 60);
  const seconds = safeSeconds % 60;
  return `${String(hours).padStart(2, '0')}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
}

function toTimestamp(value: string | number | Date): number {
  if (value instanceof Date) {
    return value.getTime();
  }
  if (typeof value === 'number') {
    return value;
  }
  return Date.parse(value);
}

/**
 * Compute the elapsed duration in whole seconds between a timer's start date
 * and the moment it is stopped. Invalid dates and future start times yield 0.
 */
export function computeStopDuration(
  start: string | Date,
  now: string | number | Date = new Date()
): number {
  const startMs = toTimestamp(start);
  const nowMs = toTimestamp(now);
  if (!Number.isFinite(startMs) || !Number.isFinite(nowMs)) {
    return 0;
  }
  return Math.max(0, Math.floor((nowMs - startMs) / 1000));
}

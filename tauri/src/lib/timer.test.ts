import { describe, expect, it } from 'vitest';
import { computeStopDuration, formatElapsed } from './timer';

describe('formatElapsed', () => {
  it('formats seconds as HH:MM:SS', () => {
    expect(formatElapsed(0)).toBe('00:00:00');
    expect(formatElapsed(5)).toBe('00:00:05');
    expect(formatElapsed(65)).toBe('00:01:05');
    expect(formatElapsed(83)).toBe('00:01:23');
    expect(formatElapsed(3661)).toBe('01:01:01');
    expect(formatElapsed(360000)).toBe('100:00:00');
  });

  it('clamps negative and non-finite values to zero', () => {
    expect(formatElapsed(-10)).toBe('00:00:00');
    expect(formatElapsed(Number.NaN)).toBe('00:00:00');
    expect(formatElapsed(Number.POSITIVE_INFINITY)).toBe('00:00:00');
    expect(formatElapsed(Number.NEGATIVE_INFINITY)).toBe('00:00:00');
  });

  it('floors fractional seconds', () => {
    expect(formatElapsed(59.9)).toBe('00:00:59');
  });
});

describe('computeStopDuration', () => {
  const startIso = '2026-12-22T10:00:00.000Z';

  it('computes whole elapsed seconds between start and now', () => {
    const now = new Date('2026-12-22T10:01:23.900Z');
    expect(computeStopDuration(startIso, now)).toBe(83);
  });

  it('accepts Date and numeric timestamps', () => {
    const start = new Date(startIso);
    const now = Date.parse('2026-12-22T11:01:01.000Z');
    expect(computeStopDuration(start, now)).toBe(3661);
  });

  it('clamps future start times to zero', () => {
    expect(computeStopDuration('2026-12-22T10:05:00.000Z', '2026-12-22T10:00:00.000Z')).toBe(0);
  });

  it('returns zero for invalid dates', () => {
    expect(computeStopDuration('not-a-date', new Date())).toBe(0);
    expect(computeStopDuration(startIso, 'not-a-date')).toBe(0);
  });
});

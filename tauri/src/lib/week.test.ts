import { describe, expect, it } from 'vitest';
import {
  formatWeekTitle,
  getSessionBlockPosition,
  getSessionRangeFromOffset,
  getWeekStart,
  snapTimeFromOffset,
} from './week';

function at(year: number, month: number, day: number, hours = 0, minutes = 0): Date {
  return new Date(year, month, day, hours, minutes, 0, 0);
}

describe('getWeekStart', () => {
  it('starts the week on Monday when firstDayOfWeek is 1', () => {
    const wednesday = at(2026, 0, 14, 15, 30);
    const start = getWeekStart(wednesday, 1);
    expect(start).toEqual(at(2026, 0, 12));
    expect(start.getDay()).toBe(1);
  });

  it('starts the week on Sunday when firstDayOfWeek is 0', () => {
    const wednesday = at(2026, 0, 14, 15, 30);
    const start = getWeekStart(wednesday, 0);
    expect(start).toEqual(at(2026, 0, 11));
    expect(start.getDay()).toBe(0);
  });

  it('handles Sunday input for both first-day preferences', () => {
    const sunday = at(2026, 0, 4, 9, 15);
    expect(getWeekStart(sunday, 1)).toEqual(at(2025, 11, 29));
    expect(getWeekStart(sunday, 0)).toEqual(at(2026, 0, 4));
  });

  it('defaults to Monday', () => {
    expect(getWeekStart(at(2026, 0, 14, 8))).toEqual(at(2026, 0, 12));
  });
});

describe('snapTimeFromOffset', () => {
  it('snaps offsets to 15-minute increments', () => {
    expect(snapTimeFromOffset(0, 60)).toBe(0);
    expect(snapTimeFromOffset(7, 60)).toBe(0);
    expect(snapTimeFromOffset(8, 60)).toBe(15);
    expect(snapTimeFromOffset(17, 60)).toBe(15);
    expect(snapTimeFromOffset(30, 60)).toBe(30);
    expect(snapTimeFromOffset(62, 60)).toBe(60);
    expect(snapTimeFromOffset(68, 60)).toBe(75);
    expect(snapTimeFromOffset(9 * 60, 60)).toBe(540);
  });

  it('scales with the hour height', () => {
    expect(snapTimeFromOffset(48, 48)).toBe(60);
    expect(snapTimeFromOffset(24, 48)).toBe(30);
  });

  it('clamps offsets to the current day', () => {
    expect(snapTimeFromOffset(-30, 60)).toBe(0);
    expect(snapTimeFromOffset(9999, 60)).toBe(23 * 60 + 45);
  });

  it('returns 0 for invalid hour height', () => {
    expect(snapTimeFromOffset(100, 0)).toBe(0);
    expect(snapTimeFromOffset(100, -10)).toBe(0);
  });
});

describe('getSessionRangeFromOffset', () => {
  it('prefills a one-hour session from a snapped start', () => {
    const day = at(2026, 0, 15);
    const range = getSessionRangeFromOffset(9 * 60 + 7, 60, day);
    expect(range.start).toEqual(at(2026, 0, 15, 9, 0));
    expect(range.end).toEqual(at(2026, 0, 15, 10, 0));
  });

  it('uses 30 minutes near midnight', () => {
    const day = at(2026, 0, 15);
    const range = getSessionRangeFromOffset(23 * 60 + 15, 60, day);
    expect(range.start).toEqual(at(2026, 0, 15, 23, 15));
    expect(range.end).toEqual(at(2026, 0, 15, 23, 45));
    expect(range.end.getTime() - range.start.getTime()).toBe(30 * 60 * 1000);
  });

  it('rolls a 23:45 start into a 30-minute range past midnight', () => {
    const day = at(2026, 0, 15);
    const range = getSessionRangeFromOffset(9999, 60, day);
    expect(range.start).toEqual(at(2026, 0, 15, 23, 45));
    expect(range.end).toEqual(at(2026, 0, 16, 0, 15));
    expect(range.end.getTime() - range.start.getTime()).toBe(30 * 60 * 1000);
  });

  it('clamps early clicks to the start of the day', () => {
    const day = at(2026, 0, 15);
    const early = getSessionRangeFromOffset(-100, 60, day);
    expect(early.start).toEqual(at(2026, 0, 15, 0, 0));
    expect(early.end).toEqual(at(2026, 0, 15, 1, 0));
  });
});

describe('getSessionBlockPosition', () => {
  it('positions a same-day session from local clock time', () => {
    const start = at(2026, 0, 15, 9, 30);
    const end = at(2026, 0, 15, 11, 0);
    expect(getSessionBlockPosition(start, end, at(2026, 0, 15, 12))).toEqual({
      top: '570px',
      height: '90px',
    });
  });

  it('does not shift on a DST transition day', () => {
    // 2026-03-08 is a spring-forward day in US timezones; local clock time
    // must still drive the position.
    const start = new Date(2026, 2, 8, 9, 0);
    const end = new Date(2026, 2, 8, 10, 0);
    expect(getSessionBlockPosition(start, end, new Date(2026, 2, 8, 12, 0))).toEqual({
      top: '540px',
      height: '60px',
    });
  });

  it('clamps cross-midnight end to the end of the start day', () => {
    const start = at(2026, 0, 15, 23, 0);
    const end = at(2026, 0, 16, 0, 30);
    expect(getSessionBlockPosition(start, end, at(2026, 0, 16, 1))).toEqual({
      top: '1380px',
      height: '60px',
    });
  });

  it('clamps end before start to minimum height', () => {
    const start = at(2026, 0, 15, 9, 0);
    const end = at(2026, 0, 15, 8, 0);
    expect(getSessionBlockPosition(start, end, at(2026, 0, 15, 12))).toEqual({
      top: '540px',
      height: '30px',
    });
  });

  it('uses now for a running session', () => {
    const start = at(2026, 0, 15, 9, 0);
    expect(getSessionBlockPosition(start, null, at(2026, 0, 15, 9, 45))).toEqual({
      top: '540px',
      height: '45px',
    });
  });
});

describe('formatWeekTitle', () => {
  it('formats month, year, and week number', () => {
    expect(formatWeekTitle(at(2026, 0, 1), 'en-US')).toBe('January 2026 - Week 1');
    expect(formatWeekTitle(at(2026, 0, 5), 'en-US')).toBe('January 2026 - Week 2');
    expect(formatWeekTitle(at(2025, 11, 1), 'en-US')).toBe('December 2025 - Week 49');
  });
});

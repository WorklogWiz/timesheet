import { describe, expect, it } from 'vitest';
import { formatRelativeTime, formatSyncStatus } from './syncStatus';
import type { SyncStatus } from './types';

const NOW = new Date('2026-12-22T12:00:00.000Z');

function makeStatus(overrides: Partial<SyncStatus> = {}): SyncStatus {
  return {
    last_success_at: null,
    last_error: null,
    draft_count: 0,
    hidden_count: 0,
    syncing: false,
    ...overrides,
  };
}

describe('formatSyncStatus', () => {
  it('shows a busy label while syncing', () => {
    const result = formatSyncStatus(
      makeStatus({ syncing: true, draft_count: 3, last_error: 'boom' }),
      NOW
    );
    expect(result.label).toBe('Syncing…');
    expect(result.tone).toBe('busy');
    expect(result.detail).toBeTruthy();
  });

  it('shows an error label and detail when the last sync failed', () => {
    const result = formatSyncStatus(
      makeStatus({
        last_error: 'Token expired',
        draft_count: 2,
        last_success_at: '2026-12-22T11:58:00.000Z',
      }),
      NOW
    );
    expect(result.label).toBe('Sync error');
    expect(result.tone).toBe('error');
    expect(result.detail).toContain('Token expired');
  });

  it('shows the draft count when drafts are not in Jira', () => {
    const result = formatSyncStatus(
      makeStatus({ draft_count: 3, last_success_at: '2026-12-22T11:58:00.000Z' }),
      NOW
    );
    expect(result.label).toBe('3 drafts not in Jira');
    expect(result.tone).toBe('warn');
    expect(result.detail).toBeTruthy();
  });

  it('uses singular wording for one draft', () => {
    const result = formatSyncStatus(makeStatus({ draft_count: 1 }), NOW);
    expect(result.label).toBe('1 draft not in Jira');
  });

  it('shows the relative last success time', () => {
    const result = formatSyncStatus(
      makeStatus({ last_success_at: '2026-12-22T11:58:00.000Z' }),
      NOW
    );
    expect(result.label).toBe('Synced 2 min ago');
    expect(result.tone).toBe('ok');
    expect(result.detail).toBeTruthy();
  });

  it('shows not synced yet when there is no history', () => {
    const result = formatSyncStatus(makeStatus(), NOW);
    expect(result.label).toBe('Not synced yet');
    expect(result.tone).toBe('warn');
    expect(result.detail).toBeTruthy();
  });
});

describe('formatRelativeTime', () => {
  it('formats seconds, minutes, hours, and days', () => {
    expect(formatRelativeTime('2026-12-22T11:59:30.000Z', NOW)).toBe('just now');
    expect(formatRelativeTime('2026-12-22T11:58:00.000Z', NOW)).toBe('2 min ago');
    expect(formatRelativeTime('2026-12-22T10:00:00.000Z', NOW)).toBe('2 hours ago');
    expect(formatRelativeTime('2026-12-21T12:00:00.000Z', NOW)).toBe('1 day ago');
    expect(formatRelativeTime('2026-12-19T12:00:00.000Z', NOW)).toBe('3 days ago');
  });

  it('formats month and year boundaries without zero years', () => {
    // 45 days before 2026-12-22T12:00:00Z
    expect(formatRelativeTime('2026-11-07T12:00:00.000Z', NOW)).toBe('1 month ago');
    expect(formatRelativeTime('2026-10-23T12:00:00.000Z', NOW)).toBe('2 months ago');
    // 360 days before is 12 months, not 0 years
    expect(formatRelativeTime('2025-12-27T12:00:00.000Z', NOW)).toBe('12 months ago');
    expect(formatRelativeTime('2025-12-22T12:00:00.000Z', NOW)).toBe('1 year ago');
    expect(formatRelativeTime('2024-12-22T12:00:00.000Z', NOW)).toBe('2 years ago');
  });

  it('clamps future timestamps to just now', () => {
    expect(formatRelativeTime('2026-12-22T12:05:00.000Z', NOW)).toBe('just now');
  });
});

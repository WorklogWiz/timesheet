import { describe, expect, it } from 'vitest';
import type { TaskSession } from './types';
import {
  filterSessions,
  formatDurationSeconds,
  formatSessionTimeRange,
  getSessionSyncState,
  getSyncDescription,
  getSyncLabel,
  isJiraMirror,
  splitSelectedSessions,
  type SessionSyncState,
} from './sessionStatus';

function makeSession(overrides: Partial<TaskSession> = {}): TaskSession {
  return {
    id: 'session-1',
    issue_key: 'ABC-1',
    start_date: new Date(2026, 0, 15, 9, 30).toISOString(),
    end_date: new Date(2026, 0, 15, 10, 45).toISOString(),
    comment: 'Worked on feature',
    in_progress: false,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
    ...overrides,
  };
}

describe('getSessionSyncState', () => {
  it('classifies synced sessions as in_jira', () => {
    const session = makeSession({ synced_to_tracker: true, tracker_worklog_id: '12345' });
    expect(getSessionSyncState(session)).toBe('in_jira');
  });

  it('classifies running timers as active', () => {
    expect(getSessionSyncState(makeSession({ in_progress: true, end_date: null }))).toBe('active');
  });

  it('classifies drafts with an issue key as draft', () => {
    expect(getSessionSyncState(makeSession({ issue_key: 'ABC-1' }))).toBe('draft');
  });

  it('classifies drafts without an issue key as needs_attention', () => {
    expect(getSessionSyncState(makeSession({ issue_key: null }))).toBe('needs_attention');
    expect(getSessionSyncState(makeSession({ issue_key: '   ' }))).toBe('needs_attention');
  });

  it('prefers in_jira over in_progress for synced sessions', () => {
    const session = makeSession({ synced_to_tracker: true, in_progress: true });
    expect(getSessionSyncState(session)).toBe('in_jira');
  });
});

describe('sync labels and descriptions', () => {
  it('returns visible labels for every state', () => {
    const expected: Record<SessionSyncState, string> = {
      in_jira: 'In Jira',
      draft: 'Draft',
      needs_attention: 'Needs attention',
      active: 'Timer running',
    };
    for (const [state, label] of Object.entries(expected) as [SessionSyncState, string][]) {
      expect(getSyncLabel(state)).toBe(label);
    }
  });

  it('explains synced sessions with issue and worklog id', () => {
    const session = makeSession({
      synced_to_tracker: true,
      issue_key: 'ABC-1',
      tracker_worklog_id: 'worklog-42',
    });
    const description = getSyncDescription('in_jira', session);
    expect(description).toContain('ABC-1');
    expect(description).toContain('worklog-42');
  });

  it('explains drafts with an issue key', () => {
    const description = getSyncDescription('draft', makeSession({ issue_key: 'ABC-2' }));
    expect(description).toContain('ABC-2');
    expect(description.toLowerCase()).toContain('jira');
  });

  it('explains sessions without an issue key staying local', () => {
    const description = getSyncDescription('needs_attention', makeSession({ issue_key: null }));
    expect(description.toLowerCase()).toContain('no issue key');
    expect(description.toLowerCase()).toContain('local');
  });

  it('explains the active timer state', () => {
    const description = getSyncDescription(
      'active',
      makeSession({ in_progress: true, end_date: null })
    );
    expect(description.toLowerCase()).toContain('timer running');
  });
});

describe('filterSessions', () => {
  const synced = makeSession({
    id: 'synced',
    issue_key: 'ABC-1',
    comment: 'Synced worklog',
    synced_to_tracker: true,
    tracker_worklog_id: 'w1',
  });
  const draft = makeSession({
    id: 'draft',
    issue_key: 'XYZ-2',
    comment: 'Draft comment',
  });
  const needsAttention = makeSession({
    id: 'needs',
    issue_key: null,
    comment: 'Loose ends',
  });
  const active = makeSession({
    id: 'active',
    issue_key: 'ABC-3',
    comment: 'Active timer',
    in_progress: true,
    end_date: null,
  });
  const all = [synced, draft, needsAttention, active];

  it('returns all sessions for the all filter with no query', () => {
    expect(filterSessions(all, { query: '', filter: 'all' }).map((s) => s.id)).toEqual([
      'synced',
      'draft',
      'needs',
      'active',
    ]);
  });

  it('filters drafts, in_jira, and needs_attention', () => {
    expect(filterSessions(all, { filter: 'drafts' }).map((s) => s.id)).toEqual(['draft']);
    expect(filterSessions(all, { filter: 'in_jira' }).map((s) => s.id)).toEqual(['synced']);
    expect(filterSessions(all, { filter: 'needs_attention' }).map((s) => s.id)).toEqual(['needs']);
  });

  it('searches issue keys and comments case-insensitively', () => {
    expect(filterSessions(all, { query: 'abc-1' }).map((s) => s.id)).toEqual(['synced']);
    expect(filterSessions(all, { query: 'DRAFT COMMENT' }).map((s) => s.id)).toEqual(['draft']);
  });

  it('searches ISO and local date strings', () => {
    const localDate = `${synced.start_date ? new Date(synced.start_date).getFullYear() : 0}-${String(
      new Date(synced.start_date).getMonth() + 1
    ).padStart(2, '0')}-${String(new Date(synced.start_date).getDate()).padStart(2, '0')}`;
    const isoDate = synced.start_date.slice(0, 10);
    expect(filterSessions(all, { query: isoDate }).map((s) => s.id)).toEqual([
      'synced',
      'draft',
      'needs',
      'active',
    ]);
    expect(filterSessions(all, { query: localDate }).map((s) => s.id)).toEqual([
      'synced',
      'draft',
      'needs',
      'active',
    ]);
  });

  it('combines query and filter and ignores whitespace-only queries', () => {
    expect(filterSessions(all, { query: 'abc', filter: 'in_jira' }).map((s) => s.id)).toEqual([
      'synced',
    ]);
    expect(filterSessions(all, { query: 'xyz', filter: 'in_jira' })).toEqual([]);
    expect(filterSessions(all, { query: '   ', filter: 'all' })).toHaveLength(all.length);
  });
});

describe('delete scope helpers', () => {
  const mirror = makeSession({
    id: 'mirror',
    issue_key: 'ABC-1',
    synced_to_tracker: true,
    tracker_worklog_id: 'worklog-1',
  });
  const draft = makeSession({ id: 'draft', issue_key: 'ABC-2' });
  const loose = makeSession({ id: 'loose', issue_key: null });
  const sessions = [mirror, draft, loose];

  it('detects Jira mirrors by tracker worklog id', () => {
    expect(isJiraMirror(mirror)).toBe(true);
    expect(isJiraMirror(draft)).toBe(false);
    expect(isJiraMirror(loose)).toBe(false);
  });

  it('splits selected sessions into mirrors and drafts, ignoring unselected ids', () => {
    const groups = splitSelectedSessions(sessions, new Set(['mirror', 'draft', 'missing']));
    expect(groups.mirrors.map((s) => s.id)).toEqual(['mirror']);
    expect(groups.drafts.map((s) => s.id)).toEqual(['draft']);
  });

  it('treats sessions without an issue key or worklog as drafts', () => {
    const groups = splitSelectedSessions(sessions, ['loose']);
    expect(groups.mirrors).toEqual([]);
    expect(groups.drafts.map((s) => s.id)).toEqual(['loose']);
  });

  it('returns empty groups when nothing is selected', () => {
    expect(splitSelectedSessions(sessions, [])).toEqual({ mirrors: [], drafts: [] });
  });
});

describe('time helpers', () => {
  it('formats durations in hours and minutes', () => {
    expect(formatDurationSeconds(null)).toBe('—');
    expect(formatDurationSeconds(Number.NaN)).toBe('—');
    expect(formatDurationSeconds(0)).toBe('0m');
    expect(formatDurationSeconds(90)).toBe('1m');
    expect(formatDurationSeconds(3600)).toBe('1h 0m');
    expect(formatDurationSeconds(5400)).toBe('1h 30m');
  });

  it('formats same-day time ranges', () => {
    const session = makeSession();
    expect(formatSessionTimeRange(session, true)).toBe('09:30 – 10:45');
  });

  it('shows running and missing end times', () => {
    expect(
      formatSessionTimeRange(makeSession({ in_progress: true, end_date: null }), true)
    ).toBe('09:30 – running');
    expect(formatSessionTimeRange(makeSession({ end_date: null }), true)).toBe(
      '09:30 – no end time'
    );
  });

  it('includes the end date when a session crosses midnight', () => {
    const session = makeSession({
      start_date: new Date(2026, 0, 15, 23, 0).toISOString(),
      end_date: new Date(2026, 0, 16, 1, 30).toISOString(),
    });
    const formatted = formatSessionTimeRange(session, true);
    expect(formatted).toContain('23:00');
    expect(formatted).toContain('01:30');
    const endDateText = new Date(2026, 0, 16).toLocaleDateString(undefined, {
      month: 'short',
      day: 'numeric',
    });
    expect(formatted).toContain(endDateText);
  });
});

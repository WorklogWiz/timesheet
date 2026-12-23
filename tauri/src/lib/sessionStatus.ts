import type { TaskSession } from './types';

export type SessionSyncState = 'in_jira' | 'draft' | 'needs_attention' | 'active';

export type SessionFilter = 'all' | 'drafts' | 'in_jira' | 'needs_attention';

export interface SessionFilterOptions {
  query?: string;
  filter?: SessionFilter;
}

export function getSessionSyncState(session: TaskSession): SessionSyncState {
  if (session.synced_to_tracker) {
    return 'in_jira';
  }
  if (session.in_progress) {
    return 'active';
  }
  return (session.issue_key ?? '').trim() ? 'draft' : 'needs_attention';
}

const SYNC_LABELS: Record<SessionSyncState, string> = {
  in_jira: 'In Jira',
  draft: 'Draft',
  needs_attention: 'Needs attention',
  active: 'Timer running',
};

export function getSyncLabel(state: SessionSyncState): string {
  return SYNC_LABELS[state];
}

export function getSyncDescription(state: SessionSyncState, session: TaskSession): string {
  const issueKey = (session.issue_key ?? '').trim();
  switch (state) {
    case 'in_jira': {
      const worklog = (session.tracker_worklog_id ?? '').trim();
      if (issueKey && worklog) {
        return `Synced to Jira as ${issueKey} (worklog ${worklog})`;
      }
      if (issueKey) {
        return `Synced to Jira as ${issueKey}`;
      }
      if (worklog) {
        return `Synced to Jira (worklog ${worklog})`;
      }
      return 'Synced to Jira';
    }
    case 'draft':
      return `Local draft for ${issueKey || 'this session'} — not in Jira yet`;
    case 'needs_attention':
      return 'No issue key — stays local until you assign an issue';
    case 'active':
      return 'Timer running — this session is saved when you stop the timer';
  }
}

function pad2(value: number): string {
  return String(value).padStart(2, '0');
}

function toLocalDateString(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

function formatTimeOfDay(date: Date, use24Hour: boolean): string {
  if (use24Hour) {
    return `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  }
  return date.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
}

function sameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/**
 * Format elapsed seconds as a compact human duration ("1h 30m", "45m").
 * Invalid or missing values render as an em dash.
 */
export function formatDurationSeconds(seconds: number | null | undefined): string {
  if (seconds === null || seconds === undefined || !Number.isFinite(seconds)) {
    return '—';
  }
  const safe = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  if (hours > 0) {
    return `${hours}h ${minutes}m`;
  }
  return `${minutes}m`;
}

/** Duration between a session's start and end (or now while running), in whole seconds. */
export function sessionDurationSeconds(
  session: TaskSession,
  now: Date = new Date()
): number | null {
  const startMs = new Date(session.start_date).getTime();
  if (!Number.isFinite(startMs)) {
    return null;
  }
  const endMs = session.end_date ? new Date(session.end_date).getTime() : now.getTime();
  if (!Number.isFinite(endMs)) {
    return null;
  }
  return Math.max(0, Math.round((endMs - startMs) / 1000));
}

export function formatSessionTimeRange(session: TaskSession, use24Hour = false): string {
  const start = new Date(session.start_date);
  if (Number.isNaN(start.getTime())) {
    return '';
  }
  const startText = formatTimeOfDay(start, use24Hour);
  if (!session.end_date) {
    return session.in_progress ? `${startText} – running` : `${startText} – no end time`;
  }
  const end = new Date(session.end_date);
  if (Number.isNaN(end.getTime())) {
    return startText;
  }
  const endText = formatTimeOfDay(end, use24Hour);
  if (sameLocalDay(start, end)) {
    return `${startText} – ${endText}`;
  }
  const endDateText = end.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  return `${startText} – ${endDateText} ${endText}`;
}

/** A session is a Jira mirror only when it has an explicit tracker worklog id. */
export function isJiraMirror(session: TaskSession): boolean {
  return Boolean(session.tracker_worklog_id);
}

export interface SelectedSessionGroups {
  mirrors: TaskSession[];
  drafts: TaskSession[];
}

/**
 * Split the selected sessions into Jira mirrors and local-only drafts.
 * Preserves the session list order and ignores ids that are not loaded.
 */
export function splitSelectedSessions(
  sessions: TaskSession[],
  selectedIds: Iterable<string>
): SelectedSessionGroups {
  const selected = new Set(selectedIds);
  const mirrors: TaskSession[] = [];
  const drafts: TaskSession[] = [];
  for (const session of sessions) {
    if (!selected.has(session.id)) {
      continue;
    }
    if (isJiraMirror(session)) {
      mirrors.push(session);
    } else {
      drafts.push(session);
    }
  }
  return { mirrors, drafts };
}

function matchesQuery(session: TaskSession, query: string): boolean {
  const terms: string[] = [
    session.issue_key ?? '',
    session.comment ?? '',
    session.start_date,
    session.end_date ?? '',
  ];
  for (const raw of [session.start_date, session.end_date]) {
    if (!raw) {
      continue;
    }
    const date = new Date(raw);
    if (Number.isNaN(date.getTime())) {
      continue;
    }
    terms.push(toLocalDateString(date));
    terms.push(date.toLocaleDateString(undefined));
    terms.push(
      date.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
    );
  }
  const haystack = terms.join('\n').toLowerCase();
  return haystack.includes(query);
}

export function filterSessions(
  sessions: TaskSession[],
  options: SessionFilterOptions = {}
): TaskSession[] {
  const query = (options.query ?? '').trim().toLowerCase();
  const filter = options.filter ?? 'all';

  return sessions.filter((session) => {
    if (filter !== 'all') {
      const state = getSessionSyncState(session);
      if (filter === 'drafts' && state !== 'draft') {
        return false;
      }
      if (filter === 'in_jira' && state !== 'in_jira') {
        return false;
      }
      if (filter === 'needs_attention' && state !== 'needs_attention') {
        return false;
      }
    }
    if (!query) {
      return true;
    }
    return matchesQuery(session, query);
  });
}

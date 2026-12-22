import type { SyncStatus } from './types';

export type SyncStatusTone = 'ok' | 'warn' | 'error' | 'busy';

export interface FormattedSyncStatus {
  label: string;
  tone: SyncStatusTone;
  detail: string;
}

function plural(count: number, singular: string, pluralForm = `${singular}s`): string {
  return count === 1 ? singular : pluralForm;
}

/** Human-friendly relative time ("just now", "2 min ago", "3 hours ago"). */
export function formatRelativeTime(value: string | Date, now: Date = new Date()): string {
  const date = value instanceof Date ? value : new Date(value);
  const ms = date.getTime();
  if (!Number.isFinite(ms)) {
    return 'recently';
  }
  const diffMs = Math.max(0, now.getTime() - ms);
  const seconds = Math.floor(diffMs / 1000);
  if (seconds < 60) {
    return 'just now';
  }
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) {
    return `${minutes} min ago`;
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return `${hours} ${plural(hours, 'hour')} ago`;
  }
  const days = Math.floor(hours / 24);
  if (days < 30) {
    return `${days} ${plural(days, 'day')} ago`;
  }
  if (days < 365) {
    const months = Math.floor(days / 30);
    return `${months} ${plural(months, 'month')} ago`;
  }
  const years = Math.floor(days / 365);
  return `${years} ${plural(years, 'year')} ago`;
}

/** Plain-language summary of the global sync status for the top-bar chip. */
export function formatSyncStatus(
  status: SyncStatus,
  now: Date = new Date()
): FormattedSyncStatus {
  if (status.syncing) {
    return {
      label: 'Syncing…',
      tone: 'busy',
      detail: 'Syncing with Jira.',
    };
  }
  if (status.last_error) {
    return {
      label: 'Sync error',
      tone: 'error',
      detail: status.last_error,
    };
  }
  if (status.draft_count > 0) {
    return {
      label: `${status.draft_count} ${plural(status.draft_count, 'draft')} not in Jira`,
      tone: 'warn',
      detail: 'Completed drafts stay on this computer until you upload them to Jira.',
    };
  }
  if (status.last_success_at) {
    const relative = formatRelativeTime(status.last_success_at, now);
    return {
      label: `Synced ${relative}`,
      tone: 'ok',
      detail: `Last successful sync: ${relative}.`,
    };
  }
  return {
    label: 'Not synced yet',
    tone: 'warn',
    detail: 'No successful sync yet. Sync with Jira to download your worklogs.',
  };
}

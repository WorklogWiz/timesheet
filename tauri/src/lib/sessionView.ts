import { writable } from 'svelte/store';
import type { SessionFilter } from './sessionStatus';

export const SESSION_FILTER_OPTIONS: ReadonlyArray<{ value: SessionFilter; label: string }> = [
  { value: 'all', label: 'All' },
  { value: 'drafts', label: 'Drafts' },
  { value: 'in_jira', label: 'In Jira' },
  { value: 'needs_attention', label: 'Needs attention' },
];

export const sessionSearchQuery = writable('');
export const sessionFilter = writable<SessionFilter>('all');
export const hiddenSessionsDrawerOpen = writable(false);

export function clearSessionFilters(): void {
  sessionSearchQuery.set('');
  sessionFilter.set('all');
}

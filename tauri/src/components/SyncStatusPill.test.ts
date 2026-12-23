import { describe, expect, it } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/svelte';
import SyncStatusPill from './SyncStatusPill.svelte';
import type { TaskSession } from '../lib/types';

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

describe('SyncStatusPill', () => {
  it('renders the In Jira label and opens a detail popover with worklog info', async () => {
    const session = makeSession({
      synced_to_tracker: true,
      tracker_worklog_id: 'worklog-42',
    });
    render(SyncStatusPill, { session });

    const button = screen.getByRole('button', { name: /Sync status: In Jira/ });
    expect(button).toHaveTextContent('In Jira');
    expect(button).toHaveAttribute('aria-expanded', 'false');

    await fireEvent.click(button);

    expect(button).toHaveAttribute('aria-expanded', 'true');
    const detail = screen.getByRole('dialog', { name: 'Sync details' });
    expect(detail).toHaveTextContent('ABC-1');
    expect(detail).toHaveTextContent('worklog-42');
    expect(detail).toHaveTextContent(/worklog/i);
    const expectedDate = new Date(session.start_date).toLocaleDateString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    });
    expect(detail).toHaveTextContent(expectedDate);

    await fireEvent.click(button);
    expect(screen.queryByRole('dialog', { name: 'Sync details' })).not.toBeInTheDocument();
  });

  it('renders Draft with the issue key in its description', async () => {
    render(SyncStatusPill, { session: makeSession({ issue_key: 'XYZ-2' }) });

    const button = screen.getByRole('button', { name: /Sync status: Draft/ });
    expect(button).toHaveTextContent('Draft');
    expect(button).toHaveAccessibleName(/XYZ-2/);

    await fireEvent.click(button);
    expect(screen.getByRole('dialog', { name: 'Sync details' })).toHaveTextContent(/local draft/i);
  });

  it('renders Needs attention without an issue key', async () => {
    render(SyncStatusPill, { session: makeSession({ issue_key: null }) });

    const button = screen.getByRole('button', { name: /Sync status: Needs attention/ });
    expect(button).toHaveTextContent('Needs attention');
    expect(button).toHaveAccessibleName(/no issue key/i);

    await fireEvent.click(button);
    expect(screen.getByRole('dialog', { name: 'Sync details' })).toHaveTextContent(/No issue key/i);
  });

  it('renders Timer running for active sessions', () => {
    render(
      SyncStatusPill,
      { session: makeSession({ in_progress: true, end_date: null }) }
    );
    const button = screen.getByRole('button', { name: /Sync status: Timer running/ });
    expect(button).toHaveTextContent('Timer running');
  });

  it('accepts an explicit state override', () => {
    render(SyncStatusPill, { session: makeSession({ synced_to_tracker: true }), state: 'draft' });
    expect(screen.getByRole('button', { name: /Sync status: Draft/ })).toHaveTextContent('Draft');
  });

  it('closes the popover on Escape', async () => {
    render(SyncStatusPill, { session: makeSession() });
    await fireEvent.click(screen.getByRole('button', { name: /Sync status: Draft/ }));
    expect(screen.getByRole('dialog', { name: 'Sync details' })).toBeInTheDocument();

    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(screen.queryByRole('dialog', { name: 'Sync details' })).not.toBeInTheDocument();
  });
});

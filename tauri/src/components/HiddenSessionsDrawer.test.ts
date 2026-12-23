import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import HiddenSessionsDrawer from './HiddenSessionsDrawer.svelte';
import { api } from '../lib/api';
import { preferences } from '../lib/stores';
import { pushToast } from '../lib/toasts';
import type { TaskSession } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getHiddenSessions: vi.fn(),
    restoreSession: vi.fn(),
    deleteSession: vi.fn(),
  },
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
}));

function makeHidden(overrides: Partial<TaskSession> = {}): TaskSession {
  return {
    id: 'hidden-1',
    issue_key: 'ABC-9',
    start_date: new Date(2026, 0, 15, 9, 0).toISOString(),
    end_date: new Date(2026, 0, 15, 10, 0).toISOString(),
    comment: 'Archive me',
    in_progress: false,
    synced_to_tracker: true,
    tracker_worklog_id: 'worklog-9',
    time_codes: [],
    hidden_reason: 'local',
    ...overrides,
  };
}

describe('HiddenSessionsDrawer', () => {
  beforeEach(() => {
    preferences.reset();
    vi.mocked(api.getHiddenSessions).mockResolvedValue([makeHidden()]);
    vi.mocked(api.restoreSession).mockResolvedValue(undefined);
    vi.mocked(api.deleteSession).mockResolvedValue(undefined);
  });

  it('lists hidden sessions with local-only reason and details', async () => {
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    const dialog = screen.getByRole('dialog', { name: 'Hidden sessions' });
    expect(await within(dialog).findByText('ABC-9')).toBeInTheDocument();
    expect(within(dialog).getAllByText('Hidden locally; not deleted from Jira')).not.toHaveLength(0);
    expect(within(dialog).getByText('Archive me')).toBeInTheDocument();
    expect(within(dialog).getByText('worklog-9')).toBeInTheDocument();
    expect(within(dialog).getByText('1h 0m')).toBeInTheDocument();
  });

  it('restores a hidden session locally', async () => {
    const onChanged = vi.fn();
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged });

    await fireEvent.click(await screen.findByRole('button', { name: 'Restore locally' }));

    await waitFor(() => expect(api.restoreSession).toHaveBeenCalledWith('hidden-1'));
    expect(api.deleteSession).not.toHaveBeenCalled();
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(pushToast).toHaveBeenCalledWith('Session restored', 'success');
  });

  it('confirms before deleting a linked worklog from Jira', async () => {
    const onChanged = vi.fn();
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged });

    await fireEvent.click(await screen.findByRole('button', { name: 'Delete from Jira' }));
    expect(api.deleteSession).not.toHaveBeenCalled();

    const confirm = await screen.findByRole('dialog', { name: 'Delete from Jira?' });
    expect(confirm).toHaveTextContent(/ABC-9/);
    expect(confirm).toHaveTextContent(/cannot be undone/i);
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Delete from Jira' }));

    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('hidden-1', 'jira'));
    expect(onChanged).toHaveBeenCalledTimes(1);
  });

  it('skips confirmation when the confirmJiraDelete preference is off', async () => {
    preferences.setConfirmJiraDelete(false);
    const onChanged = vi.fn();
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged });

    await fireEvent.click(await screen.findByRole('button', { name: 'Delete from Jira' }));

    await waitFor(() => expect(api.deleteSession).toHaveBeenCalledWith('hidden-1', 'jira'));
    expect(screen.queryByRole('dialog', { name: 'Delete from Jira?' })).not.toBeInTheDocument();
    expect(onChanged).toHaveBeenCalledTimes(1);
    expect(pushToast).toHaveBeenCalledWith('Worklog deleted from Jira', 'success');
  });

  it('shows an error toast when direct Jira delete fails', async () => {
    preferences.setConfirmJiraDelete(false);
    vi.mocked(api.deleteSession).mockRejectedValue(new Error('Jira unavailable'));
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    await fireEvent.click(await screen.findByRole('button', { name: 'Delete from Jira' }));

    await waitFor(() =>
      expect(pushToast).toHaveBeenCalledWith(
        'Failed to delete from Jira: Jira unavailable',
        'error'
      )
    );
    expect(screen.queryByRole('dialog', { name: 'Delete from Jira?' })).not.toBeInTheDocument();
  });

  it('marks remote-deleted rows distinctly and hides restore/delete actions', async () => {
    vi.mocked(api.getHiddenSessions).mockResolvedValue([
      makeHidden({ hidden_reason: 'remote_deleted' }),
    ]);
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    const dialog = screen.getByRole('dialog', { name: 'Hidden sessions' });
    expect(await within(dialog).findByText('ABC-9')).toBeInTheDocument();
    expect(within(dialog).getByText('Deleted from Jira')).toBeInTheDocument();
    expect(
      within(dialog).queryByText('Hidden locally; not deleted from Jira')
    ).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole('button', { name: 'Restore locally' })
    ).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole('button', { name: 'Delete from Jira' })
    ).not.toBeInTheDocument();
  });

  it('hides the Jira delete action for sessions without a worklog', async () => {
    vi.mocked(api.getHiddenSessions).mockResolvedValue([
      makeHidden({ tracker_worklog_id: null, synced_to_tracker: false }),
    ]);
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    expect(await screen.findByText('ABC-9')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete from Jira' })).not.toBeInTheDocument();
  });

  it('shows empty and error states', async () => {
    vi.mocked(api.getHiddenSessions).mockResolvedValueOnce([]);
    const { unmount } = render(HiddenSessionsDrawer, {
      show: true,
      onClose: vi.fn(),
      onChanged: vi.fn(),
    });
    expect(await screen.findByText('No hidden sessions')).toBeInTheDocument();
    unmount();

    vi.mocked(api.getHiddenSessions).mockRejectedValueOnce(new Error('network down'));
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });
    expect(await screen.findByText('network down')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Retry' })).toBeInTheDocument();
  });

  it('closes on Escape', async () => {
    const onClose = vi.fn();
    render(HiddenSessionsDrawer, { show: true, onClose, onChanged: vi.fn() });
    await screen.findByText('ABC-9');

    await fireEvent.keyDown(window, { key: 'Escape' });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('shows inline errors when restoring fails', async () => {
    vi.mocked(api.restoreSession).mockRejectedValueOnce(new Error('restore denied'));
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    await fireEvent.click(await screen.findByRole('button', { name: 'Restore locally' }));

    const dialog = screen.getByRole('dialog', { name: 'Hidden sessions' });
    expect(await within(dialog).findByRole('alert')).toHaveTextContent(
      'Failed to restore session: restore denied'
    );
    expect(within(dialog).getByText('ABC-9')).toBeInTheDocument();
  });

  it('keeps the delete confirmation open with the error and allows cancel', async () => {
    vi.mocked(api.deleteSession).mockRejectedValueOnce(new Error('delete denied'));
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    await fireEvent.click(await screen.findByRole('button', { name: 'Delete from Jira' }));
    const confirm = await screen.findByRole('dialog', { name: 'Delete from Jira?' });
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Delete from Jira' }));

    expect(await within(confirm).findByRole('alert')).toHaveTextContent('delete denied');
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Delete from Jira?' })).not.toBeInTheDocument();
  });

  it('traps Tab focus inside the drawer', async () => {
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });
    await screen.findByText('ABC-9');

    const first = screen.getByRole('button', { name: 'Close hidden sessions' });
    const last = screen.getByRole('button', { name: 'Delete from Jira' });
    first.focus();
    await fireEvent.keyDown(window, { key: 'Tab', shiftKey: true });
    expect(document.activeElement).toBe(last);

    await fireEvent.keyDown(window, { key: 'Tab' });
    expect(document.activeElement).toBe(first);
  });

  it('closes on overlay click and restores focus to the opener', async () => {
    const opener = document.createElement('button');
    opener.textContent = 'Open hidden';
    document.body.appendChild(opener);
    opener.focus();
    const onClose = vi.fn();
    const { rerender } = render(HiddenSessionsDrawer, {
      show: true,
      onClose,
      onChanged: vi.fn(),
    });
    await screen.findByText('ABC-9');

    const overlay = document.querySelector<HTMLElement>('.drawer-overlay')!;
    await fireEvent.click(overlay);
    expect(onClose).toHaveBeenCalledTimes(1);

    await rerender({ show: false, onClose, onChanged: vi.fn() });
    expect(document.activeElement).toBe(opener);
    opener.remove();
  });

  it('renders fallbacks for missing issue keys and invalid dates', async () => {
    vi.mocked(api.getHiddenSessions).mockResolvedValue([
      makeHidden({
        issue_key: null,
        start_date: 'not-a-date',
        end_date: null,
        comment: null,
        tracker_worklog_id: null,
        synced_to_tracker: false,
      }),
    ]);
    render(HiddenSessionsDrawer, { show: true, onClose: vi.fn(), onChanged: vi.fn() });

    const dialog = await screen.findByRole('dialog', { name: 'Hidden sessions' });
    expect(await within(dialog).findByText('No issue key')).toBeInTheDocument();
    expect(within(dialog).getByText('not-a-date')).toBeInTheDocument();
  });
});

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/svelte';
import { get } from 'svelte/store';
import { listen } from '@tauri-apps/api/event';
import SyncStatusChip from './SyncStatusChip.svelte';
import { syncDialogOpen } from '../lib/dialogs';
import { api } from '../lib/api';
import type { SyncStatus } from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getSyncStatus: vi.fn(),
    getJiraConfig: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
}));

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

describe('SyncStatusChip', () => {
  beforeEach(() => {
    syncDialogOpen.set(false);
    vi.mocked(api.getSyncStatus).mockResolvedValue(
      makeStatus({ last_success_at: new Date(Date.now() - 5 * 60_000).toISOString() })
    );
    vi.mocked(api.getJiraConfig).mockResolvedValue({
      url: 'https://jira.example.com',
      user: 'me@example.com',
      auth_type: 'token',
      token: '***',
      projects: [],
    });
    vi.mocked(listen).mockResolvedValue(vi.fn());
  });

  it('shows the formatted label and opens the sync dialog when clicked', async () => {
    render(SyncStatusChip);

    const button = await screen.findByRole('button', { name: /Sync status: Synced 5 min ago/ });
    expect(button).toHaveAccessibleName(/Synced 5 min ago/);
    expect(button).toHaveAttribute('title', expect.stringContaining('5 min ago'));

    await fireEvent.click(button);
    expect(get(syncDialogOpen)).toBe(true);
  });

  it('shows draft counts and hidden session details', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(
      makeStatus({ draft_count: 3, hidden_count: 2 })
    );
    render(SyncStatusChip);

    const button = await screen.findByRole('button', { name: /3 drafts not in Jira/ });
    expect(button).toHaveAccessibleName(/2 hidden locally/);
    expect(button).toHaveAttribute('title', expect.stringContaining('2 hidden locally'));
  });

  it('shows error details and local-only explanations', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ last_error: 'Token expired' }));
    vi.mocked(api.getJiraConfig).mockResolvedValue(null);
    render(SyncStatusChip);

    const button = await screen.findByRole('button', { name: /Sync status: Sync error/ });
    expect(button).toHaveAccessibleName(/Token expired/);
    expect(button).toHaveAccessibleName(/Jira isn't configured/);
  });

  it('refetches on sync-status-changed and refresh-data events', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return unlisten;
    });
    render(SyncStatusChip);

    await screen.findByRole('button', { name: /Sync status:/ });
    await waitFor(() => expect(handlers.has('sync-status-changed')).toBe(true));
    const initialCalls = vi.mocked(api.getSyncStatus).mock.calls.length;

    handlers.get('sync-status-changed')?.({ payload: null });
    await waitFor(() =>
      expect(vi.mocked(api.getSyncStatus).mock.calls.length).toBeGreaterThan(initialCalls)
    );

    const afterChange = vi.mocked(api.getSyncStatus).mock.calls.length;
    handlers.get('refresh-data')?.({ payload: null });
    await waitFor(() =>
      expect(vi.mocked(api.getSyncStatus).mock.calls.length).toBeGreaterThan(afterChange)
    );
  });

  it('applies sync-status payload updates directly', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return unlisten;
    });
    render(SyncStatusChip);
    await screen.findByRole('button', { name: /Sync status: Synced/ });
    await waitFor(() => expect(handlers.has('sync-status')).toBe(true));

    handlers.get('sync-status')?.({
      payload: makeStatus({ syncing: true }),
    });

    expect(
      await screen.findByRole('button', { name: /Sync status: Syncing…/ })
    ).toBeInTheDocument();
  });
});

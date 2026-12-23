import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/svelte';
import { listen, emit } from '@tauri-apps/api/event';
import SyncDialog from './SyncDialog.svelte';
import { syncDialogOpen } from '../lib/dialogs';
import { pushToast } from '../lib/toasts';
import { api } from '../lib/api';
import type {
  JiraConfig,
  PotentialMatch,
  PushResult,
  RefreshResult,
  SyncStatus,
  TaskSession,
  WorklogEntry,
} from '../lib/types';

vi.mock('../lib/api', () => ({
  api: {
    getSyncStatus: vi.fn(),
    getJiraConfig: vi.fn(),
    getAllSessions: vi.fn(),
    refreshFromJira: vi.fn(),
    refreshAllFromJira: vi.fn(),
    pushDrafts: vi.fn(),
    linkDraft: vi.fn(),
  },
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn(),
  emit: vi.fn(() => Promise.resolve()),
}));

vi.mock('../lib/toasts', () => ({
  pushToast: vi.fn(),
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

function makeJiraConfig(): JiraConfig {
  return {
    url: 'https://jira.example.com',
    user: 'me@example.com',
    auth_type: 'token',
    token: '***',
    projects: [],
  };
}

function makeRefreshResult(overrides: Partial<RefreshResult> = {}): RefreshResult {
  return {
    added: 4,
    updated: 2,
    hidden_remote_removed: 0,
    fetch_errors: [],
    potential_matches: [],
    missing_issues: [],
    ...overrides,
  };
}

function makePushResult(overrides: Partial<PushResult> = {}): PushResult {
  return {
    uploaded: 0,
    skipped: [],
    potential_matches: [],
    upload_errors: [],
    fetch_errors: [],
    ...overrides,
  };
}

const MATCH_START = new Date(2026, 11, 10, 9, 0).toISOString();
const MATCH_END = new Date(2026, 11, 10, 10, 0).toISOString();

function makeSession(overrides: Partial<TaskSession> = {}): TaskSession {
  return {
    id: 'draft-1',
    issue_key: 'ABC-2',
    start_date: MATCH_START,
    end_date: MATCH_END,
    comment: 'Local comment',
    in_progress: false,
    synced_to_tracker: false,
    tracker_worklog_id: null,
    time_codes: [],
    ...overrides,
  };
}

function makeMatch(overrides: Partial<PotentialMatch> = {}): PotentialMatch {
  return {
    local_id: 'draft-1',
    provider_worklog_id: 'wl-77',
    issue_key: 'ABC-2',
    started_at: MATCH_START,
    duration_secs: 3600,
    comment: 'Jira comment',
    start_diff_minutes: 0,
    ...overrides,
  };
}

async function openDialog(): Promise<HTMLElement> {
  syncDialogOpen.set(true);
  render(SyncDialog);
  return await screen.findByRole('dialog', { name: 'Sync with Jira' });
}

async function waitForLoaded(dialog: HTMLElement): Promise<void> {
  await within(dialog).findByLabelText(/Upload \d+ completed draft/);
}

describe('SyncDialog', () => {
  beforeEach(() => {
    syncDialogOpen.set(false);
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus());
    vi.mocked(api.getJiraConfig).mockResolvedValue(makeJiraConfig());
    vi.mocked(api.getAllSessions).mockResolvedValue([]);
    vi.mocked(api.refreshFromJira).mockResolvedValue(makeRefreshResult());
    vi.mocked(api.refreshAllFromJira).mockResolvedValue(makeRefreshResult());
    vi.mocked(api.pushDrafts).mockResolvedValue(makePushResult());
    vi.mocked(api.linkDraft).mockResolvedValue({} as WorklogEntry);
    vi.mocked(listen).mockResolvedValue(vi.fn());
  });

  it('downloads the default 30 day range and shows a plain-language summary', async () => {
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({ hidden_remote_removed: 1 })
    );
    const dialog = await openDialog();
    await waitForLoaded(dialog);

    const helper = within(dialog).getByText(
      'Downloads worklogs started in this period. Read-only — never changes Jira.'
    );
    expect(helper).toBeInTheDocument();

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));

    await waitFor(() => expect(api.refreshFromJira).toHaveBeenCalledWith(30));
    expect(api.refreshAllFromJira).not.toHaveBeenCalled();
    expect(api.pushDrafts).not.toHaveBeenCalled();
    expect(await within(dialog).findByText(/Added 4, updated 2, nothing deleted/)).toBeInTheDocument();
    expect(await within(dialog).findByText(/locally hidden because no longer in Jira/i)).toBeInTheDocument();
    expect(emit).toHaveBeenCalledWith('refresh-data', {});
    expect(pushToast).toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('uses refreshAllFromJira for the All time range', async () => {
    const dialog = await openDialog();
    await waitForLoaded(dialog);

    await fireEvent.click(within(dialog).getByRole('button', { name: 'All time' }));
    expect(within(dialog).getByRole('button', { name: 'All time' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));

    await waitFor(() => expect(api.refreshAllFromJira).toHaveBeenCalledTimes(1));
    expect(api.refreshFromJira).not.toHaveBeenCalled();
  });

  it('uploads drafts only when the checkbox is checked', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 2 }));
    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 2 completed drafts to Jira');
    expect(checkbox).toBeEnabled();
    expect(checkbox).not.toBeChecked();

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));
    await within(dialog).findByText(/Added 4, updated 2, nothing deleted/);
    expect(api.pushDrafts).not.toHaveBeenCalled();
  });

  it('renames the primary action to Sync and calls pushDrafts when upload is checked', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 2 }));
    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 2 completed drafts to Jira');

    await fireEvent.click(checkbox);
    expect(checkbox).toBeChecked();
    expect(within(dialog).getByRole('button', { name: 'Sync' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'Download' })).not.toBeInTheDocument();

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));

    await waitFor(() => expect(api.refreshFromJira).toHaveBeenCalledWith(30));
    await waitFor(() => expect(api.pushDrafts).toHaveBeenCalledTimes(1));
    expect(api.pushDrafts).toHaveBeenCalledWith();
  });

  it('disables the upload checkbox with an explanation when there are no drafts', async () => {
    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 0 completed drafts to Jira');

    expect(checkbox).toBeDisabled();
    expect(within(dialog).getByText(/No completed drafts to upload/i)).toBeInTheDocument();
  });

  it('renders missing issues, fetch errors, and possible duplicates', async () => {
    const match = makeMatch({
      started_at: new Date(2026, 11, 10, 9, 5).toISOString(),
      start_diff_minutes: 5,
    });
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({
        missing_issues: ['OLD-1', 'OLD-2'],
        fetch_errors: ['ABC-9: 500 Internal Server Error'],
        potential_matches: [match],
      })
    );

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));

    expect(await within(dialog).findByText(/Added 4, updated 2, nothing deleted/)).toBeInTheDocument();
    expect(within(dialog).getByText(/Issues not found in this Jira/)).toBeInTheDocument();
    expect(within(dialog).getByText('OLD-1')).toBeInTheDocument();
    expect(within(dialog).getByText('OLD-2')).toBeInTheDocument();
    const errorSummary = within(dialog).getByText(/Fetch\/upload errors/);
    expect(errorSummary).toBeInTheDocument();
    expect(errorSummary).toHaveAttribute('role', 'alert');
    expect(errorSummary.closest('details')).toHaveAttribute('open');
    expect(within(dialog).getByText(/ABC-9: 500 Internal Server Error/)).toBeInTheDocument();
    expect(within(dialog).getByText(/Possible duplicates/)).toBeInTheDocument();
    expect(within(dialog).getByText('Local comment')).toBeInTheDocument();
    expect(within(dialog).getByText('Jira comment')).toBeInTheDocument();
    expect(
      within(dialog).getByText(/same issue, start time, and duration within 5 minutes/i)
    ).toBeInTheDocument();
    expect(pushToast).not.toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('skips uploading drafts when the download fails', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 2 }));
    vi.mocked(api.refreshFromJira).mockRejectedValue(new Error('network down'));

    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 2 completed drafts to Jira');
    await fireEvent.click(checkbox);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));

    expect(await within(dialog).findByText(/network down/)).toBeInTheDocument();
    expect(api.refreshFromJira).toHaveBeenCalledWith(30);
    expect(api.pushDrafts).not.toHaveBeenCalled();
    expect(emit).not.toHaveBeenCalledWith('refresh-data', {});
    expect(pushToast).not.toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('shows API errors inline with copyable error text', async () => {
    vi.mocked(api.refreshFromJira).mockRejectedValue(new Error('network down'));

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));

    expect(await within(dialog).findByText(/network down/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: /Copy error: network down/ })).toBeInTheDocument();
    expect(within(dialog).getByText(/Fetch\/upload errors/)).toBeInTheDocument();
    expect(pushToast).not.toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('links a duplicate directly when local values match Jira', async () => {
    const match = makeMatch({ comment: 'Same comment' });
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession({ comment: 'Same comment' })]);
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({ potential_matches: [match] })
    );

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));
    const linkButton = await within(dialog).findByRole('button', { name: 'Link' });

    await fireEvent.click(linkButton);

    await waitFor(() => expect(api.linkDraft).toHaveBeenCalledWith('draft-1', 'wl-77'));
  });

  it('asks for confirmation before linking a duplicate that differs from Jira', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({ potential_matches: [makeMatch()] })
    );

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));
    await fireEvent.click(await within(dialog).findByRole('button', { name: 'Link' }));

    expect(api.linkDraft).not.toHaveBeenCalled();
    const confirm = await screen.findByRole('dialog', { name: 'Confirm Link' });
    expect(confirm).toHaveTextContent('Jira comment');
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Link anyway' }));

    await waitFor(() => expect(api.linkDraft).toHaveBeenCalledWith('draft-1', 'wl-77'));
  });

  it('shows progress events while running and blocks closing', async () => {
    const handlers = new Map<string, (event: { payload: unknown }) => void>();
    const unlisten = vi.fn();
    vi.mocked(listen).mockImplementation(async (event, handler) => {
      handlers.set(event as string, handler as (event: { payload: unknown }) => void);
      return unlisten;
    });

    let resolveRefresh!: (result: RefreshResult) => void;
    vi.mocked(api.refreshFromJira).mockImplementation(
      () =>
        new Promise<RefreshResult>((resolve) => {
          resolveRefresh = resolve;
        })
    );

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));

    await waitFor(() => expect(handlers.has('sync-progress')).toBe(true));
    handlers.get('sync-progress')?.({
      payload: { phase: 'fetch', message: 'Fetching issues…' },
    });

    expect(await within(dialog).findByText('Fetching issues…')).toBeInTheDocument();
    expect(within(dialog).getByText(/Closing is disabled until it finishes/i)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Close' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Close dialog' })).toBeDisabled();

    resolveRefresh(makeRefreshResult());
    await waitFor(() => expect(pushToast).toHaveBeenCalledWith('Sync complete', 'success'));
  });

  it('unsubscribes event listeners on unmount', async () => {
    const unlisten = vi.fn();
    vi.mocked(listen).mockResolvedValue(unlisten);

    const { unmount } = render(SyncDialog);
    await waitFor(() => expect(listen).toHaveBeenCalled());
    unmount();

    await waitFor(() => expect(unlisten).toHaveBeenCalled());
  });

  it('explains local-only mode and disables sync when Jira is not configured', async () => {
    vi.mocked(api.getJiraConfig).mockResolvedValue(null);

    const dialog = await openDialog();
    await waitForLoaded(dialog);

    expect(within(dialog).getByText(/Jira isn't configured/i)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Download' })).toBeDisabled();
    expect(within(dialog).getByLabelText(/Upload 0 completed drafts/)).toBeDisabled();
  });

  it('shows a status load error and retries', async () => {
    vi.mocked(api.getSyncStatus)
      .mockRejectedValueOnce(new Error('status unavailable'))
      .mockResolvedValueOnce(makeStatus());

    const dialog = await openDialog();
    expect(await within(dialog).findByText("Couldn't load sync status: status unavailable")).toBeInTheDocument();
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Retry' }));
    await waitForLoaded(dialog);
  });

  it('closes and resets the dialog', async () => {
    const dialog = await openDialog();
    await waitForLoaded(dialog);

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Close' }));
    expect(get(syncDialogOpen)).toBe(false);
    expect(screen.queryByRole('dialog', { name: 'Sync with Jira' })).not.toBeInTheDocument();
  });

  it('shows background sync and last sync error notices', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(
      makeStatus({ syncing: true, last_error: 'Previous run failed' })
    );

    const dialog = await openDialog();
    await waitForLoaded(dialog);

    expect(within(dialog).getByText('A sync is already running in the background.')).toBeInTheDocument();
    expect(within(dialog).getByText(/Previous run failed/)).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: 'Download' })).toBeDisabled();
  });

  it('reports upload failures and describes skipped drafts', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 1 }));
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.pushDrafts).mockResolvedValue(
      makePushResult({
        uploaded: 1,
        skipped: [
          { local_id: 'draft-1', reason: 'MissingIssueKey' },
          { local_id: 'missing-draft', reason: 'IssueNotFound' },
        ],
        upload_errors: ['upload rejected'],
      })
    );

    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 1 completed draft to Jira');
    await fireEvent.click(checkbox);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));

    expect(await within(dialog).findByText(/no issue key assigned/)).toBeInTheDocument();
    expect(within(dialog).getByText(/Draft missing-draft: issue does not exist in Jira/)).toBeInTheDocument();
    expect(within(dialog).getByText(/upload rejected/)).toBeInTheDocument();
    expect(pushToast).not.toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('reports a rejected draft upload', async () => {
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 1 }));
    vi.mocked(api.pushDrafts).mockRejectedValue(new Error('upload crashed'));

    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 1 completed draft to Jira');
    await fireEvent.click(checkbox);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));

    expect(await within(dialog).findByText(/upload crashed/)).toBeInTheDocument();
    expect(pushToast).not.toHaveBeenCalledWith('Sync complete', 'success');
  });

  it('shows link differences and keeps the confirm dialog open on link failure', async () => {
    vi.mocked(api.getAllSessions).mockResolvedValue([
      makeSession({
        issue_key: 'OTHER-1',
        start_date: new Date(2026, 11, 10, 9, 5).toISOString(),
        end_date: null,
        comment: 'Different comment',
      }),
    ]);
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({ potential_matches: [makeMatch()] })
    );
    vi.mocked(api.linkDraft).mockRejectedValueOnce(new Error('link failed'));

    const dialog = await openDialog();
    await waitForLoaded(dialog);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Download' }));
    await fireEvent.click(await within(dialog).findByRole('button', { name: 'Link' }));

    const confirm = await screen.findByRole('dialog', { name: 'Confirm Link' });
    expect(confirm).toHaveTextContent('OTHER-1');
    expect(confirm).toHaveTextContent('Different comment');
    expect(confirm).toHaveTextContent('Duration');
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Link anyway' }));
    expect(await within(confirm).findByRole('alert')).toHaveTextContent(
      'Failed to link draft: link failed'
    );
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog', { name: 'Confirm Link' })).not.toBeInTheDocument();
  });

  it('shows a missing local draft diff and copies sync errors', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      value: { writeText },
      configurable: true,
    });
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 1 }));
    vi.mocked(api.refreshFromJira).mockResolvedValue(
      makeRefreshResult({ potential_matches: [makeMatch({ local_id: 'missing-draft' })] })
    );
    vi.mocked(api.pushDrafts).mockResolvedValue(
      makePushResult({
        potential_matches: [makeMatch({ local_id: 'missing-draft' })],
        upload_errors: ['network down'],
      })
    );
    vi.mocked(api.linkDraft).mockResolvedValue({} as WorklogEntry);

    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 1 completed draft to Jira');
    await fireEvent.click(checkbox);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));
    await within(dialog).findByText(/network down/);

    await fireEvent.click(within(dialog).getByRole('button', { name: 'Copy error: network down' }));
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('network down'));
    expect(pushToast).toHaveBeenCalledWith('Copied to clipboard', 'success');

    await fireEvent.click(await within(dialog).findByRole('button', { name: 'Link' }));
    const confirm = await screen.findByRole('dialog', { name: 'Confirm Link' });
    expect(confirm).toHaveTextContent('(local draft not loaded)');
    await fireEvent.click(within(confirm).getByRole('button', { name: 'Cancel' }));
  });

  it('links a duplicate found during upload and removes it from results', async () => {
    const same = makeMatch({ comment: 'Local comment' });
    vi.mocked(api.getSyncStatus).mockResolvedValue(makeStatus({ draft_count: 1 }));
    vi.mocked(api.getAllSessions).mockResolvedValue([makeSession()]);
    vi.mocked(api.pushDrafts).mockResolvedValue(
      makePushResult({
        potential_matches: [same],
        skipped: [{ local_id: 'draft-1', reason: 'PotentialMatch' }],
      })
    );

    const dialog = await openDialog();
    const checkbox = await within(dialog).findByLabelText('Upload 1 completed draft to Jira');
    await fireEvent.click(checkbox);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Sync' }));
    await within(dialog).findByText(/Possible duplicates/);
    await fireEvent.click(within(dialog).getByRole('button', { name: 'Link' }));

    await waitFor(() => expect(api.linkDraft).toHaveBeenCalledWith('draft-1', 'wl-77'));
    await waitFor(() =>
      expect(within(dialog).queryByText(/Possible duplicates/)).not.toBeInTheDocument()
    );
    expect(pushToast).toHaveBeenCalledWith('Linked to Jira worklog', 'success');
  });
});

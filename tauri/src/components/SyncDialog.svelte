<script lang="ts">
  import { onMount } from 'svelte';
  import { emit, listen } from '@tauri-apps/api/event';
  import Modal from './Modal.svelte';
  import PotentialMatchLinkDialog from './PotentialMatchLinkDialog.svelte';
  import { api } from '../lib/api';
  import { syncDialogOpen } from '../lib/dialogs';
  import { pushToast } from '../lib/toasts';
  import type {
    DraftSkip,
    DraftSkipReason,
    LinkDiff,
    PotentialMatch,
    PushResult,
    RefreshResult,
    SyncProgressEvent,
    SyncStatus,
    TaskSession,
  } from '../lib/types';

  const SYNC_RANGES: ReadonlyArray<{ days: number | null; label: string }> = [
    { days: 30, label: '30 days (default)' },
    { days: 90, label: '90 days' },
    { days: 180, label: '6 months' },
    { days: 365, label: '1 year' },
    { days: null, label: 'All time' },
  ];

  const open = $derived($syncDialogOpen);

  let rangeIndex = $state(0);
  let uploadDrafts = $state(false);
  let syncing = $state(false);
  let progressMessage = $state<string | null>(null);

  let loadingStatus = $state(false);
  let statusError = $state<string | null>(null);
  let status = $state<SyncStatus | null>(null);
  let configured = $state(true);
  let sessions = $state<TaskSession[]>([]);

  let refreshResult = $state<RefreshResult | null>(null);
  let pushResult = $state<PushResult | null>(null);
  let refreshError = $state<string | null>(null);
  let pushError = $state<string | null>(null);

  let linkingId = $state<string | null>(null);
  let linkError = $state<string | null>(null);
  let confirmLink = $state<{ match: PotentialMatch; diffs: LinkDiff[] } | null>(null);

  let wasOpen = false;
  let loadToken = 0;

  const draftCount = $derived(status?.draft_count ?? 0);
  const localOnly = $derived(!configured);

  const errorList = $derived.by(() => {
    const errors: string[] = [];
    if (refreshError) errors.push(refreshError);
    if (pushError) errors.push(pushError);
    if (refreshResult) errors.push(...refreshResult.fetch_errors);
    if (pushResult) {
      errors.push(...pushResult.upload_errors, ...pushResult.fetch_errors);
    }
    return Array.from(new Set(errors));
  });

  const matches = $derived.by(() => {
    const seen = new Set<string>();
    const result: PotentialMatch[] = [];
    for (const match of [
      ...(refreshResult?.potential_matches ?? []),
      ...(pushResult?.potential_matches ?? []),
    ]) {
      if (!seen.has(match.local_id)) {
        seen.add(match.local_id);
        result.push(match);
      }
    }
    return result;
  });

  function errorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  function resetForOpen() {
    rangeIndex = 0;
    uploadDrafts = false;
    progressMessage = null;
    loadingStatus = true;
    statusError = null;
    status = null;
    refreshResult = null;
    pushResult = null;
    refreshError = null;
    pushError = null;
    linkError = null;
    confirmLink = null;
    linkingId = null;
  }

  function resetForClose() {
    confirmLink = null;
    linkError = null;
    refreshResult = null;
    pushResult = null;
    refreshError = null;
    pushError = null;
    progressMessage = null;
    loadingStatus = false;
  }

  async function loadDialogData(initial = false) {
    const token = ++loadToken;
    if (initial) {
      loadingStatus = true;
      statusError = null;
    }
    const [statusResult, configResult, sessionsResult] = await Promise.allSettled([
      api.getSyncStatus(),
      api.getJiraConfig(),
      api.getAllSessions(),
    ]);
    if (token !== loadToken) {
      return;
    }
    if (statusResult.status === 'fulfilled') {
      status = statusResult.value;
      statusError = null;
      if (status.draft_count === 0) {
        uploadDrafts = false;
      }
      if (!status.syncing && !syncing) {
        progressMessage = null;
      }
    } else if (!status) {
      statusError = errorMessage(statusResult.reason);
    }
    if (configResult.status === 'fulfilled') {
      configured = configResult.value !== null;
    }
    if (sessionsResult.status === 'fulfilled') {
      sessions = sessionsResult.value;
    }
    loadingStatus = false;
  }

  $effect(() => {
    if (open) {
      if (!wasOpen) {
        wasOpen = true;
        resetForOpen();
        void loadDialogData(true);
      }
    } else if (wasOpen) {
      wasOpen = false;
      resetForClose();
    }
  });

  onMount(() => {
    let destroyed = false;
    const cleanups: Array<() => void> = [];
    const register = (promise: Promise<() => void>) => {
      promise
        .then((unlisten) => {
          if (destroyed) {
            unlisten();
          } else {
            cleanups.push(unlisten);
          }
        })
        .catch((error) => console.error('Failed to listen for event:', error));
    };

    register(
      listen<SyncProgressEvent>('sync-progress', (event) => {
        if (!open) {
          return;
        }
        const payload = event.payload;
        if (payload && typeof payload === 'object') {
          progressMessage =
            payload.message || (payload.phase === 'upload' ? 'Uploading drafts…' : 'Fetching issues…');
        }
      })
    );

    register(
      listen('sync-status-changed', () => {
        if (open && !syncing) {
          void loadDialogData();
        }
      })
    );

    return () => {
      destroyed = true;
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
    };
  });

  function handleClose() {
    if (syncing) {
      return;
    }
    syncDialogOpen.set(false);
  }

  function refreshForRange(days: number | null): Promise<RefreshResult> {
    return days === null ? api.refreshAllFromJira() : api.refreshFromJira(days);
  }

  async function runSync() {
    if (syncing || localOnly || !status) {
      return;
    }
    syncing = true;
    refreshError = null;
    pushError = null;
    refreshResult = null;
    pushResult = null;
    linkError = null;
    confirmLink = null;
    progressMessage = 'Starting sync…';

    const shouldUpload = uploadDrafts && draftCount > 0;
    const days = SYNC_RANGES[rangeIndex].days;
    let ranSomething = false;
    let failed = false;

    try {
      try {
        refreshResult = await refreshForRange(days);
        ranSomething = true;
      } catch (error) {
        refreshError = errorMessage(error);
        failed = true;
      }

      if (refreshResult && shouldUpload) {
        try {
          pushResult = await api.pushDrafts();
          ranSomething = true;
        } catch (error) {
          pushError = errorMessage(error);
          failed = true;
        }
      }
    } finally {
      syncing = false;
      progressMessage = null;
    }

    if (ranSomething) {
      await emit('refresh-data', {});
    }
    void loadDialogData();

    const inlineErrors = [
      ...(refreshError ? [refreshError] : []),
      ...(pushError ? [pushError] : []),
      ...(refreshResult?.fetch_errors ?? []),
      ...(pushResult?.upload_errors ?? []),
      ...(pushResult?.fetch_errors ?? []),
    ];
    if (!failed && inlineErrors.length === 0) {
      pushToast('Sync complete', 'success');
    }
  }

  function sessionById(id: string): TaskSession | undefined {
    return sessions.find((session) => session.id === id);
  }

  const matchItems = $derived(
    matches.map((match) => ({ match, local: sessionById(match.local_id) }))
  );

  function formatSyncDuration(seconds: number): string {
    if (!seconds) return '—';
    const h = Math.floor(seconds / 3600);
    const m = Math.floor((seconds % 3600) / 60);
    return h > 0 ? `${h}h ${m}m` : `${m}m`;
  }

  function formatSyncDateTime(dateStr: string): string {
    const date = new Date(dateStr);
    if (Number.isNaN(date.getTime())) {
      return dateStr;
    }
    return date.toLocaleString(undefined, {
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
    });
  }

  function localDurationSecs(session: TaskSession): number | null {
    if (!session.end_date) return null;
    const ms = new Date(session.end_date).getTime() - new Date(session.start_date).getTime();
    if (!Number.isFinite(ms)) return null;
    return Math.round(ms / 1000);
  }

  function whyText(match: PotentialMatch): string {
    if (match.start_diff_minutes > 0) {
      return `same issue, start time, and duration within ${match.start_diff_minutes} minutes`;
    }
    return 'same issue, start time, and duration';
  }

  function computeLinkDiffs(match: PotentialMatch, local: TaskSession | undefined): LinkDiff[] {
    const diffs: LinkDiff[] = [];
    if (!local) {
      diffs.push({
        field: 'Draft',
        local: '(local draft not loaded)',
        remote: `${match.issue_key} · ${formatSyncDateTime(match.started_at)} · ${formatSyncDuration(match.duration_secs)}`,
      });
      return diffs;
    }
    if ((local.issue_key || '') !== match.issue_key) {
      diffs.push({ field: 'Issue', local: local.issue_key || '(none)', remote: match.issue_key });
    }
    const localStartMs = new Date(local.start_date).getTime();
    const remoteStartMs = new Date(match.started_at).getTime();
    if (Number.isNaN(localStartMs) || localStartMs !== remoteStartMs) {
      diffs.push({
        field: 'Start',
        local: formatSyncDateTime(local.start_date),
        remote: formatSyncDateTime(match.started_at),
      });
    }
    const localDurationMs = local.end_date
      ? new Date(local.end_date).getTime() - new Date(local.start_date).getTime()
      : null;
    if (
      localDurationMs === null ||
      !Number.isFinite(localDurationMs) ||
      localDurationMs !== match.duration_secs * 1000
    ) {
      const localDuration = localDurationSecs(local);
      diffs.push({
        field: 'Duration',
        local: localDuration === null ? '—' : formatSyncDuration(localDuration),
        remote: formatSyncDuration(match.duration_secs),
      });
    }
    const localComment = (local.comment ?? '').trim();
    const remoteComment = (match.comment ?? '').trim();
    if (localComment !== remoteComment) {
      diffs.push({
        field: 'Comment',
        local: localComment || '(no comment)',
        remote: remoteComment || '(no comment)',
      });
    }
    return diffs;
  }

  function removePotentialMatch(localId: string) {
    if (refreshResult) {
      refreshResult = {
        ...refreshResult,
        potential_matches: refreshResult.potential_matches.filter(
          (match) => match.local_id !== localId
        ),
      };
    }
    if (pushResult) {
      pushResult = {
        ...pushResult,
        potential_matches: pushResult.potential_matches.filter(
          (match) => match.local_id !== localId
        ),
        skipped: pushResult.skipped.filter((skip) => skip.local_id !== localId),
      };
    }
  }

  function requestLink(match: PotentialMatch) {
    if (linkingId !== null) return;
    const local = sessionById(match.local_id);
    const diffs = computeLinkDiffs(match, local);
    linkError = null;
    if (diffs.length > 0) {
      confirmLink = { match, diffs };
      return;
    }
    void linkMatch(match);
  }

  async function linkMatch(match: PotentialMatch) {
    linkingId = match.local_id;
    linkError = null;
    try {
      await api.linkDraft(match.local_id, match.provider_worklog_id);
      confirmLink = null;
      removePotentialMatch(match.local_id);
      await emit('refresh-data', {});
      void loadDialogData();
      pushToast('Linked to Jira worklog', 'success');
    } catch (error) {
      linkError = `Failed to link draft: ${errorMessage(error)}`;
    } finally {
      linkingId = null;
    }
  }

  function confirmLinkMatch() {
    if (confirmLink && linkingId === null) {
      void linkMatch(confirmLink.match);
    }
  }

  function cancelLinkMatch() {
    if (linkingId !== null) return;
    confirmLink = null;
    linkError = null;
  }

  function describeSkip(skip: DraftSkip): string {
    const session = sessionById(skip.local_id);
    const label = session
      ? [session.issue_key || '(no issue)', formatSyncDateTime(session.start_date), session.comment || '']
          .filter(Boolean)
          .join(' · ')
      : `Draft ${skip.local_id}`;
    const reasons: Record<DraftSkipReason, string> = {
      Active: 'timer is still running',
      MissingIssueKey: 'no issue key assigned',
      InvalidDuration: 'invalid duration',
      PotentialMatch: 'possible duplicate in Jira — review below',
      FetchFailed: 'could not check Jira for duplicates',
      IssueNotFound: 'issue does not exist in Jira',
    };
    return `${label}: ${reasons[skip.reason] ?? skip.reason}`;
  }

  async function copyText(text: string) {
    try {
      if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(text);
        pushToast('Copied to clipboard', 'success');
        return;
      }
      pushToast('Copy unavailable on this system', 'error');
    } catch {
      pushToast("Couldn't copy to clipboard", 'error');
    }
  }
</script>

{#snippet footer()}
  <button type="button" class="btn btn-secondary" onclick={handleClose} disabled={syncing}>
    Close
  </button>
  <button
    type="button"
    class="btn btn-primary"
    onclick={() => void runSync()}
    disabled={!status || syncing || localOnly || Boolean(status?.syncing)}
    aria-busy={syncing}
  >
    {syncing ? 'Syncing…' : uploadDrafts && draftCount > 0 ? 'Sync' : 'Download'}
  </button>
{/snippet}

<Modal
  show={open && !confirmLink}
  title="Sync with Jira"
  size="lg"
  closeDisabled={syncing}
  onClose={handleClose}
  {footer}
>
  {#if loadingStatus && !status}
    <p class="loading-status" role="status">Checking Jira connection and sync status…</p>
  {:else if statusError && !status}
    <div class="dialog-error" role="alert">
      <span>Couldn't load sync status: {statusError}</span>
      <button type="button" class="btn btn-secondary btn-xs" onclick={() => void loadDialogData(true)}>
        Retry
      </button>
    </div>
  {:else}
    {#if localOnly}
      <p class="notice" role="note">
        Jira isn't configured on this computer. Sessions stay local; connect Jira in Settings to
        sync.
      </p>
    {/if}

    {#if status?.last_error && !refreshError && !pushError}
      <div class="inline-error" role="alert">
        <strong>Last sync error:</strong> {status.last_error}
      </div>
    {/if}

    {#if status?.syncing && !syncing}
      <p class="notice">A sync is already running in the background.</p>
    {/if}

    <section class="dialog-section" aria-labelledby="sync-range-heading">
      <h3 id="sync-range-heading" class="section-title">What to download</h3>
      <div class="range-options" role="group" aria-label="Download range">
        {#each SYNC_RANGES as range, index}
          <button
            type="button"
            class={{ 'range-option': true, active: rangeIndex === index }}
            aria-pressed={rangeIndex === index}
            disabled={syncing || localOnly || Boolean(status?.syncing)}
            onclick={() => (rangeIndex = index)}
          >
            {range.label}
          </button>
        {/each}
      </div>
      <p class="helper">
        Downloads worklogs started in this period. Read-only — never changes Jira.
      </p>
    </section>

    <section class="dialog-section" aria-labelledby="sync-upload-heading">
      <h3 id="sync-upload-heading" class="section-title">Local drafts</h3>
      <label class="upload-option" for="sync-upload-drafts">
        <input
          id="sync-upload-drafts"
          type="checkbox"
          bind:checked={uploadDrafts}
          disabled={syncing || localOnly || draftCount === 0 || Boolean(status?.syncing)}
          aria-describedby="sync-upload-hint"
        />
        <span>
          Upload {draftCount} completed {draftCount === 1 ? 'draft' : 'drafts'} to Jira
        </span>
      </label>
      <p id="sync-upload-hint" class="helper">
        {#if localOnly}
          Connect Jira in Settings to upload drafts.
        {:else if draftCount === 0}
          No completed drafts to upload. A draft needs an issue key and a stopped timer.
        {:else}
          Potential duplicates are checked first; nothing is deleted from Jira.
        {/if}
      </p>
    </section>

    {#if syncing}
      <div class="progress-status" role="status" aria-live="polite">
        <span class="spinner" aria-hidden="true"></span>
        <span>{progressMessage ?? 'Syncing…'}</span>
      </div>
      <p class="helper">Sync is running. Closing is disabled until it finishes.</p>
    {/if}

    {#if refreshResult || pushResult || errorList.length > 0}
      <section class="result-card" aria-label="Sync results">
        {#if refreshResult}
          <p class="result-summary">
            Added {refreshResult.added}, updated {refreshResult.updated}, nothing deleted.
          </p>
          {#if refreshResult.hidden_remote_removed > 0}
            <p class="result-detail">
              {refreshResult.hidden_remote_removed} locally hidden because no longer in Jira.
            </p>
          {/if}
        {/if}
        {#if pushResult}
          <p class="result-summary">
            Uploaded {pushResult.uploaded} {pushResult.uploaded === 1 ? 'draft' : 'drafts'} to Jira.
          </p>
          {#if pushResult.skipped.length > 0}
            <ul class="skip-list">
              {#each pushResult.skipped as skip (skip.local_id + skip.reason)}
                <li>{describeSkip(skip)}</li>
              {/each}
            </ul>
          {/if}
        {/if}

        {#if refreshResult && refreshResult.missing_issues.length > 0}
          <details class="result-section">
            <summary>
              Issues not found in this Jira ({refreshResult.missing_issues.length})
            </summary>
            <p class="section-desc">
              These issue keys weren't found in the connected Jira. Their local history is kept
              unchanged.
            </p>
            <ul class="key-list">
              {#each refreshResult.missing_issues as key (key)}
                <li><code>{key}</code></li>
              {/each}
            </ul>
          </details>
        {/if}

        {#if errorList.length > 0}
          <details class="result-section error-section" open={errorList.length > 0}>
            <summary>
              <span role="alert">Fetch/upload errors ({errorList.length})</span>
            </summary>
            <ul class="error-list">
              {#each errorList as error (error)}
                <li class="error-item">
                  <code class="error-text">{error}</code>
                  <button
                    type="button"
                    class="btn btn-secondary btn-xs"
                    aria-label={`Copy error: ${error}`}
                    onclick={() => void copyText(error)}
                  >
                    Copy
                  </button>
                </li>
              {/each}
            </ul>
          </details>
        {/if}

        {#if matches.length > 0}
          <details class="result-section">
            <summary>Possible duplicates ({matches.length})</summary>
            <p class="section-desc">
              These local entries look like they already exist in Jira. Link them to avoid uploading
              duplicates.
            </p>
            {#each matchItems as { match, local } (match.local_id)}
              <div class="duplicate-card">
                <div class="compare-grid">
                  <span class="compare-label"></span>
                  <span class="compare-head">Local</span>
                  <span class="compare-head">Jira</span>

                  <span class="compare-label">Issue</span>
                  <span>{local?.issue_key || '(no issue)'}</span>
                  <span>{match.issue_key}</span>

                  <span class="compare-label">Start</span>
                  <span>{local ? formatSyncDateTime(local.start_date) : '—'}</span>
                  <span>{formatSyncDateTime(match.started_at)}</span>

                  <span class="compare-label">Duration</span>
                  <span>
                    {#if local}
                      {formatSyncDuration(localDurationSecs(local) ?? 0)}
                    {:else}
                      —
                    {/if}
                  </span>
                  <span>{formatSyncDuration(match.duration_secs)}</span>

                  <span class="compare-label">Comment</span>
                  <span>{local?.comment || '(no comment)'}</span>
                  <span>{match.comment || '(no comment)'}</span>
                </div>
                <div class="duplicate-footer">
                  <p class="why-text">Why: {whyText(match)}</p>
                  <button
                    type="button"
                    class="btn btn-primary btn-xs"
                    disabled={linkingId !== null}
                    onclick={() => requestLink(match)}
                  >
                    {linkingId === match.local_id ? 'Linking…' : 'Link'}
                  </button>
                </div>
              </div>
            {/each}
          </details>
        {/if}

        {#if linkError && !confirmLink}
          <div class="inline-error" role="alert">{linkError}</div>
        {/if}
      </section>
    {/if}
  {/if}
</Modal>

<PotentialMatchLinkDialog
  match={confirmLink?.match ?? null}
  diffs={confirmLink?.diffs ?? []}
  linking={linkingId !== null}
  error={linkError}
  onConfirm={confirmLinkMatch}
  onCancel={cancelLinkMatch}
/>

<style>
  .loading-status {
    margin: var(--space-3) 0;
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .dialog-error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }

  .notice {
    margin: 0 0 var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-muted);
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .inline-error {
    margin: var(--space-3) 0 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .dialog-section {
    margin-bottom: var(--space-4);
  }

  .section-title {
    margin: 0 0 var(--space-2);
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .range-options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
  }

  .range-option {
    min-height: 32px;
    padding: var(--space-1) var(--space-3);
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface);
    color: var(--text-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 500;
    cursor: pointer;
    transition:
      background-color 150ms ease,
      border-color 150ms ease,
      color 150ms ease;
  }

  .range-option:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }

  .range-option:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .range-option.active {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent);
  }

  .helper {
    margin: var(--space-2) 0 0;
    font-size: var(--text-xs);
    color: var(--text-muted);
    line-height: 1.4;
  }

  .upload-option {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 32px;
    font-size: var(--text-sm);
    color: var(--text);
    cursor: pointer;
  }

  .upload-option input[type='checkbox'] {
    width: 16px;
    height: 16px;
    accent-color: var(--accent);
    cursor: pointer;
  }

  .upload-option input[type='checkbox']:disabled {
    cursor: not-allowed;
  }

  .progress-status {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
    font-size: var(--text-sm);
    color: var(--text);
  }

  .spinner {
    display: inline-block;
    width: 12px;
    height: 12px;
    border: 2px solid var(--border);
    border-top-color: var(--accent);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
    }
  }

  .result-card {
    margin-top: var(--space-4);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
  }

  .result-summary {
    margin: 0;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .result-detail {
    margin: var(--space-1) 0 0;
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .skip-list {
    margin: var(--space-2) 0 0;
    padding-left: var(--space-4);
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .result-section {
    margin-top: var(--space-3);
    border-top: 1px solid var(--border);
    padding-top: var(--space-2);
  }

  .result-section summary {
    cursor: pointer;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .result-section summary:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .section-desc {
    margin: var(--space-2) 0;
    font-size: var(--text-xs);
    color: var(--text-muted);
    line-height: 1.4;
  }

  .key-list {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .key-list code {
    display: inline-block;
    padding: 2px var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--warning-soft);
    color: var(--warning);
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-xs);
  }

  .error-list {
    margin: var(--space-2) 0 0;
    padding: 0;
    list-style: none;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .error-item {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-2);
  }

  .error-text {
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-xs);
    color: var(--danger);
    overflow-wrap: anywhere;
  }

  .btn-xs {
    min-height: 32px;
    padding: 2px var(--space-2);
    font-size: var(--text-xs);
  }

  .duplicate-card {
    margin-top: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-muted);
  }

  .compare-grid {
    display: grid;
    grid-template-columns: 72px 1fr 1fr;
    gap: var(--space-1) var(--space-2);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .compare-label {
    color: var(--text-muted);
  }

  .compare-head {
    font-weight: 600;
    color: var(--text);
  }

  .duplicate-footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .why-text {
    margin: 0;
    font-size: var(--text-xs);
    color: var(--text-muted);
  }
</style>

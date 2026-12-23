<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import Modal from './Modal.svelte';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import IssueInput from './IssueInput.svelte';
  import { api } from '../lib/api';
  import {
    clearSleepPrompt,
    preferences,
    SLEEP_PROMPT_ACTIONS,
    sleepPrompt,
    startTimerRequest,
  } from '../lib/stores';
  import { pushToast } from '../lib/toasts';
  import { computeStopDuration, formatElapsed } from '../lib/timer';
  import type { SleepAction, TaskSession } from '../lib/types';

  interface Props {
    variant?: 'compact' | 'expanded';
  }

  let { variant = 'compact' }: Props = $props();

  let activeTimer = $state<TaskSession | null>(null);
  let elapsed = $state('00:00:00');
  let loading = $state(true);
  let loadError = $state<string | null>(null);

  // Start editor
  let showStartEditor = $state(false);
  let startIssueKey = $state('');
  let startComment = $state('');
  let startError = $state<string | null>(null);
  let starting = $state(false);

  // Edit editor
  let showEditEditor = $state(false);
  let editIssueKey = $state('');
  let editComment = $state('');
  let editError = $state<string | null>(null);
  let savingEdit = $state(false);

  // Stop review
  let showStopReview = $state(false);
  let stopComment = $state('');
  let stopDurationSeconds = $state(0);
  let stopError = $state<string | null>(null);
  let stopping = $state(false);

  // Discard confirmation
  let showDiscardConfirm = $state(false);
  let discardDurationSeconds = $state(0);
  let discardError = $state<string | null>(null);
  let discarding = $state(false);

  // Sleep prompt
  let sleepBusyAction = $state<SleepAction | null>(null);
  let sleepError = $state<string | null>(null);

  const pendingSleep = $derived($sleepPrompt);
  const projectFilter = $derived($preferences.defaultProject.trim() || null);

  let lastStartTimerRequest = $startTimerRequest;
  $effect(() => {
    const token = $startTimerRequest;
    if (token === lastStartTimerRequest) return;
    lastStartTimerRequest = token;
    if (!activeTimer) {
      openStartEditor();
    }
  });

  // Clear stale errors when a new sleep prompt arrives.
  $effect(() => {
    if (pendingSleep) {
      sleepError = null;
    }
  });

  const discardMessage = $derived.by(() => {
    const issue = activeTimer?.issue_key ? ` for ${activeTimer.issue_key}` : ' with no issue';
    return `Discard the active timer${issue} (${formatElapsed(discardDurationSeconds)})?\nThis removes the timer without saving a session.`;
  });

  let loadToken = 0;
  let lastTimerUpdateAt = Date.now();

  function toErrorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  function normalizeElapsed(time: string, active: TaskSession): string {
    const computed = formatElapsed(computeStopDuration(active.start_date, new Date()));
    if (typeof time === 'string' && /^\d{2,}:\d{2}:\d{2}$/.test(time)) {
      // If the backend TimerState stopped while a DB active row still exists,
      // get_current_time reports 00:00:00; derive elapsed from the row instead.
      if (time === '00:00:00' && computed !== '00:00:00') {
        return computed;
      }
      return time;
    }
    return computed;
  }

  async function loadActiveTimer() {
    const token = ++loadToken;
    try {
      const active = await api.getActiveTimer();
      if (token !== loadToken) {
        return;
      }
      activeTimer = active;
      if (active) {
        const time = await api.getCurrentTime();
        if (token !== loadToken) {
          return;
        }
        lastTimerUpdateAt = Date.now();
        elapsed = normalizeElapsed(time, active);
      } else {
        elapsed = '00:00:00';
      }
      loadError = null;
    } catch (e) {
      if (token === loadToken) {
        loadError = toErrorMessage(e);
      }
    } finally {
      if (token === loadToken) {
        loading = false;
      }
    }
  }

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
        .catch((error) => console.error('Failed to listen for timer event:', error));
    };

    void loadActiveTimer();

    register(
      listen<{ time: string; in_progress: boolean }>('timer-update', (event) => {
        if (event.payload?.in_progress) {
          lastTimerUpdateAt = Date.now();
          elapsed = event.payload.time;
          if (!activeTimer) {
            void loadActiveTimer();
          }
        } else {
          void loadActiveTimer();
        }
      })
    );
    register(listen('timer-started', () => void loadActiveTimer()));
    register(listen('session-updated', () => void loadActiveTimer()));
    register(
      listen('sleep-handled', () => {
        clearSleepPrompt();
        void loadActiveTimer();
      })
    );

    // Keep elapsed time moving even if the backend TimerState is stopped while
    // a database active row exists (no timer-update events are emitted then).
    const ticker = setInterval(() => {
      if (activeTimer && Date.now() - lastTimerUpdateAt >= 1500) {
        elapsed = formatElapsed(computeStopDuration(activeTimer.start_date, new Date()));
      }
    }, 1000);

    return () => {
      destroyed = true;
      clearInterval(ticker);
      for (const cleanup of cleanups) {
        cleanup();
      }
      cleanups.length = 0;
    };
  });

  function openStartEditor() {
    startIssueKey = '';
    startComment = '';
    startError = null;
    showStartEditor = true;
  }

  function closeStartEditor() {
    if (starting) {
      return;
    }
    showStartEditor = false;
    startError = null;
  }

  async function handleStart() {
    if (starting) {
      return;
    }
    starting = true;
    startError = null;
    try {
      const issueKey = startIssueKey.trim() || undefined;
      const comment = startComment.trim() || undefined;
      await api.startTimer(issueKey, comment);
      pushToast('Timer started', 'success');
      showStartEditor = false;
      startIssueKey = '';
      startComment = '';
      await loadActiveTimer();
    } catch (e) {
      startError = toErrorMessage(e);
    } finally {
      starting = false;
    }
  }

  function openEditEditor() {
    if (!activeTimer) {
      return;
    }
    editIssueKey = activeTimer.issue_key ?? '';
    editComment = activeTimer.comment ?? '';
    editError = null;
    showEditEditor = true;
  }

  function closeEditEditor() {
    if (savingEdit) {
      return;
    }
    showEditEditor = false;
    editError = null;
  }

  async function handleSaveEdit() {
    if (savingEdit) {
      return;
    }
    savingEdit = true;
    editError = null;
    try {
      const issueKey = editIssueKey.trim() || null;
      const comment = editComment.trim() || null;
      await api.updateActiveTimer(issueKey, comment);
      pushToast('Timer updated', 'success');
      showEditEditor = false;
      await loadActiveTimer();
    } catch (e) {
      editError = toErrorMessage(e);
    } finally {
      savingEdit = false;
    }
  }

  function openStopReview() {
    if (!activeTimer) {
      return;
    }
    stopComment = activeTimer.comment ?? '';
    stopDurationSeconds = computeStopDuration(activeTimer.start_date, new Date());
    stopError = null;
    showStopReview = true;
  }

  function closeStopReview() {
    if (stopping) {
      return;
    }
    showStopReview = false;
    stopError = null;
  }

  async function handleConfirmStop() {
    if (stopping) {
      return;
    }
    stopping = true;
    stopError = null;
    try {
      const comment = stopComment.trim();
      await api.stopTimer(comment);
      pushToast('Session saved', 'success');
      showStopReview = false;
      await loadActiveTimer();
    } catch (e) {
      stopError = toErrorMessage(e);
    } finally {
      stopping = false;
    }
  }

  function openDiscardConfirm() {
    if (!activeTimer) {
      return;
    }
    discardDurationSeconds = computeStopDuration(activeTimer.start_date, new Date());
    discardError = null;
    showDiscardConfirm = true;
  }

  function closeDiscardConfirm() {
    if (discarding) {
      return;
    }
    showDiscardConfirm = false;
    discardError = null;
  }

  async function handleConfirmDiscard() {
    if (discarding) {
      return;
    }
    discarding = true;
    discardError = null;
    try {
      await api.discardActiveTimer();
      pushToast('Timer discarded', 'success');
      showDiscardConfirm = false;
      await loadActiveTimer();
    } catch (e) {
      discardError = toErrorMessage(e);
    } finally {
      discarding = false;
    }
  }

  async function handleSleepAction(action: SleepAction) {
    if (sleepBusyAction) {
      return;
    }
    sleepBusyAction = action;
    sleepError = null;
    try {
      await api.sleepAction(action);
      clearSleepPrompt();
      await loadActiveTimer();
    } catch (e) {
      sleepError = toErrorMessage(e);
    } finally {
      sleepBusyAction = null;
    }
  }
</script>

{#snippet startFooter()}
  <button type="button" class="btn btn-secondary" disabled={starting} onclick={closeStartEditor}>
    Cancel
  </button>
  <button
    type="button"
    class="btn btn-primary"
    disabled={starting}
    aria-busy={starting}
    onclick={() => void handleStart()}
  >
    {starting ? 'Starting…' : 'Start timer'}
  </button>
{/snippet}

{#snippet editFooter()}
  <button type="button" class="btn btn-secondary" disabled={savingEdit} onclick={closeEditEditor}>
    Cancel
  </button>
  <button
    type="button"
    class="btn btn-primary"
    disabled={savingEdit}
    aria-busy={savingEdit}
    onclick={() => void handleSaveEdit()}
  >
    {savingEdit ? 'Saving…' : 'Save'}
  </button>
{/snippet}

{#snippet stopFooter()}
  <button type="button" class="btn btn-secondary" disabled={stopping} onclick={closeStopReview}>
    Cancel
  </button>
  <button
    type="button"
    class="btn btn-primary"
    disabled={stopping}
    aria-busy={stopping}
    onclick={() => void handleConfirmStop()}
  >
    {stopping ? 'Saving…' : 'Save session'}
  </button>
{/snippet}

{#if pendingSleep && variant === 'compact'}
  <!-- Only the always-present compact topbar widget renders the sleep prompt,
       so multiple timer widgets never duplicate the fixed region. -->
  <div class="sleep-prompt" role="region" aria-label="Sleep prompt">
    <div class="sleep-prompt-text">
      <strong>Computer slept for {pendingSleep.sleepDuration}.</strong>
      {#if pendingSleep.issueKey}
        Timer running for {pendingSleep.issueKey}.
      {:else}
        Timer running.
      {/if}
    </div>
    <div class="sleep-prompt-actions">
      {#each SLEEP_PROMPT_ACTIONS as entry (entry.action)}
        <button
          type="button"
          class="btn btn-secondary sleep-action"
          disabled={sleepBusyAction !== null}
          onclick={() => void handleSleepAction(entry.action)}
        >
          {entry.label}
        </button>
      {/each}
    </div>
    {#if sleepError}
      <p class="form-error" role="alert">{sleepError}</p>
    {/if}
  </div>
{/if}

<div class={{ timerbar: true, compact: variant === 'compact', expanded: variant === 'expanded' }}>
  {#if loading && !activeTimer}
    <span class="timer-loading" role="status">Loading timer…</span>
  {:else if loadError && !activeTimer}
    <span class="timer-load-error" role="alert">{loadError}</span>
    <button type="button" class="btn btn-secondary" onclick={() => void loadActiveTimer()}>
      Retry
    </button>
  {:else if activeTimer}
    <div class="running">
      <span class="pulse" aria-hidden="true"></span>
      <span class="running-info">
        <span class="issue-key">{activeTimer.issue_key || 'No issue'}</span>
        {#if activeTimer.comment}
          <span class="comment">{activeTimer.comment}</span>
        {/if}
      </span>
      <span class="elapsed">{elapsed}</span>
      {#if variant === 'compact'}
        <button
          type="button"
          class="toolbar-icon-button"
          aria-label="Edit timer details"
          title="Edit timer details"
          onclick={openEditEditor}
        >
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <path d="M12 20h9" />
            <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
          </svg>
        </button>
        <button
          type="button"
          class="toolbar-icon-button"
          aria-label="Stop"
          title="Stop timer"
          onclick={openStopReview}
        >
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <circle cx="12" cy="12" r="9" />
            <rect x="8.5" y="8.5" width="7" height="7" rx="1.5" fill="currentColor" stroke="none" />
          </svg>
        </button>
        <button
          type="button"
          class="toolbar-icon-button"
          aria-label="Discard"
          title="Discard timer"
          onclick={openDiscardConfirm}
        >
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <path d="M3 6h18" />
            <path d="M8 6V4h8v2" />
            <path d="M19 6l-1 14H6L5 6" />
            <path d="M10 11v5M14 11v5" />
          </svg>
        </button>
      {:else}
        <button
          type="button"
          class="toolbar-icon-button"
          aria-label="Edit timer details"
          title="Edit timer details"
          onclick={openEditEditor}
        >
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <path d="M12 20h9" />
            <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
          </svg>
        </button>
        <button type="button" class="btn btn-primary" onclick={openStopReview}>Stop</button>
        <button type="button" class="btn btn-secondary" onclick={openDiscardConfirm}>Discard</button>
      {/if}
    </div>
  {:else}
    {#if variant === 'compact'}
      <button
        type="button"
        class="toolbar-icon-button"
        aria-label="Start timer"
        title="Start timer"
        onclick={openStartEditor}
      >
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <circle cx="12" cy="12" r="9" />
          <polygon points="10 8 16 12 10 16" fill="currentColor" stroke="none" />
        </svg>
      </button>
    {:else}
      <button type="button" class="btn btn-primary" onclick={openStartEditor}>Start timer</button>
    {/if}
  {/if}
</div>

<Modal show={showStartEditor} title="Start timer" onClose={closeStartEditor} footer={startFooter}>
  <form
    class="timer-form"
    onsubmit={(event) => {
      event.preventDefault();
      void handleStart();
    }}
  >
    <div class="field">
      <label for="timer-start-issue">Issue key</label>
      <IssueInput
        id="timer-start-issue"
        bind:value={startIssueKey}
        placeholder="e.g. PROJ-123 (optional)"
        projectFilter={projectFilter}
      />
    </div>
    <div class="field">
      <label for="timer-start-comment">Comment (optional)</label>
      <textarea
        id="timer-start-comment"
        class="textarea"
        rows="3"
        bind:value={startComment}
        placeholder="What are you working on?"
      ></textarea>
    </div>
    {#if startError}
      <p class="form-error" role="alert">{startError}</p>
    {/if}
  </form>
</Modal>

<Modal show={showEditEditor} title="Edit timer" onClose={closeEditEditor} footer={editFooter}>
  <form
    class="timer-form"
    onsubmit={(event) => {
      event.preventDefault();
      void handleSaveEdit();
    }}
  >
    <div class="field">
      <label for="timer-edit-issue">Issue key</label>
      <IssueInput
        id="timer-edit-issue"
        bind:value={editIssueKey}
        placeholder="e.g. PROJ-123 (optional)"
        projectFilter={projectFilter}
      />
    </div>
    <div class="field">
      <label for="timer-edit-comment">Comment</label>
      <textarea id="timer-edit-comment" class="textarea" rows="3" bind:value={editComment}></textarea>
    </div>
    {#if editError}
      <p class="form-error" role="alert">{editError}</p>
    {/if}
  </form>
</Modal>

<Modal show={showStopReview} title="Stop timer" onClose={closeStopReview} footer={stopFooter}>
  <form
    class="timer-form"
    onsubmit={(event) => {
      event.preventDefault();
      void handleConfirmStop();
    }}
  >
    <div class="stop-summary">
      <span class="stop-label">Duration</span>
      <strong class="stop-duration">{formatElapsed(stopDurationSeconds)}</strong>
    </div>
    {#if activeTimer}
      <p class="stop-issue">Issue: {activeTimer.issue_key || 'No issue'}</p>
    {/if}
    <div class="field">
      <label for="timer-stop-comment">Comment</label>
      <textarea id="timer-stop-comment" class="textarea" rows="3" bind:value={stopComment}></textarea>
    </div>
    {#if stopError}
      <p class="form-error" role="alert">{stopError}</p>
    {/if}
  </form>
</Modal>

<ConfirmDialog
  show={showDiscardConfirm}
  title="Discard timer?"
  message={discardMessage}
  confirmLabel="Discard"
  cancelLabel="Cancel"
  destructive={true}
  busy={discarding}
  error={discardError ?? undefined}
  onConfirm={() => void handleConfirmDiscard()}
  onCancel={closeDiscardConfirm}
/>

<style>
  .timerbar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    font-size: var(--text-sm);
    color: var(--text);
  }

  .timerbar.expanded {
    padding: var(--space-4);
    gap: var(--space-3);
  }

  .timer-loading,
  .timer-load-error {
    font-size: var(--text-sm);
    color: var(--text-muted);
    white-space: nowrap;
  }

  .timer-load-error {
    color: var(--danger);
    white-space: normal;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .running {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .timerbar.expanded .running {
    gap: var(--space-3);
    flex-wrap: wrap;
  }

  .pulse {
    width: 8px;
    height: 8px;
    flex-shrink: 0;
    border-radius: 50%;
    background: var(--success);
    box-shadow: 0 0 0 0 var(--success);
    animation: pulse 1.5s ease-out infinite;
  }

  @keyframes pulse {
    0% {
      box-shadow: 0 0 0 0 color-mix(in srgb, var(--success) 55%, transparent);
    }
    70% {
      box-shadow: 0 0 0 6px color-mix(in srgb, var(--success) 0%, transparent);
    }
    100% {
      box-shadow: 0 0 0 0 color-mix(in srgb, var(--success) 0%, transparent);
    }
  }

  .running-info {
    display: inline-flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
    max-width: 240px;
    color: var(--text);
  }

  .timerbar.expanded .running-info {
    max-width: none;
    flex-wrap: wrap;
  }

  .issue-key {
    font-family: 'SF Mono', Monaco, monospace;
    font-weight: 600;
    white-space: nowrap;
  }

  .comment {
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .elapsed {
    font-variant-numeric: tabular-nums;
    font-family: 'SF Mono', Monaco, monospace;
    font-weight: 600;
    white-space: nowrap;
  }

  .timerbar.expanded .elapsed {
    font-size: var(--text-xl);
  }

  .timerbar :global(.btn) {
    min-height: 32px;
  }

  .timer-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .field label {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text-muted);
  }


  .form-error {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }

  .stop-summary {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-muted);
  }

  .stop-label {
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .stop-duration {
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-lg);
    font-variant-numeric: tabular-nums;
  }

  .stop-issue {
    margin: 0;
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .sleep-prompt {
    position: fixed;
    top: 56px;
    right: var(--space-4);
    z-index: 900;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: min(440px, calc(100vw - var(--space-6)));
    padding: var(--space-3);
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-left: 3px solid var(--warning);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow);
    font-size: var(--text-sm);
  }

  .sleep-prompt-text {
    line-height: 1.4;
  }

  .sleep-prompt-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .sleep-action {
    min-height: 32px;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-xs);
  }

  @media (prefers-reduced-motion: reduce) {
    .pulse {
      animation: none;
    }
  }
</style>

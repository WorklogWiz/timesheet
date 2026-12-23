<script lang="ts">
  import { get } from 'svelte/store';
  import ConfirmDialog from './ConfirmDialog.svelte';
  import { api } from '../lib/api';
  import { preferences } from '../lib/stores';
  import { pushToast } from '../lib/toasts';
  import {
    formatDurationSeconds,
    formatSessionTimeRange,
    sessionDurationSeconds,
  } from '../lib/sessionStatus';
  import type { TaskSession } from '../lib/types';

  interface Props {
    show: boolean;
    onClose: () => void;
    onChanged: () => void;
  }

  let { show, onClose, onChanged }: Props = $props();

  const uid = $props.id();
  const titleId = `${uid}-title`;

  const FOCUSABLE_SELECTOR =
    'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

  let panelEl = $state<HTMLDivElement | null>(null);
  let hiddenSessions = $state<TaskSession[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let restoringId = $state<string | null>(null);
  let confirmDelete = $state<TaskSession | null>(null);
  let deleteError = $state<string | null>(null);
  let deleting = $state(false);

  let wasOpen = false;
  let restoreTarget: HTMLElement | null = null;
  let loadToken = 0;

  function errorMessage(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  async function loadHidden() {
    const token = ++loadToken;
    loading = true;
    error = null;
    try {
      const result = await api.getHiddenSessions();
      if (token !== loadToken) {
        return;
      }
      hiddenSessions = result;
    } catch (e) {
      if (token !== loadToken) {
        return;
      }
      hiddenSessions = [];
      error = errorMessage(e);
    } finally {
      if (token === loadToken) {
        loading = false;
      }
    }
  }

  // Capture the opener and restore focus when the drawer closes.
  $effect(() => {
    if (show) {
      if (!wasOpen) {
        wasOpen = true;
        const active = typeof document !== 'undefined' ? document.activeElement : null;
        restoreTarget =
          active instanceof HTMLElement && active !== document.body ? active : null;
        void loadHidden();
      }
    } else if (wasOpen) {
      wasOpen = false;
      confirmDelete = null;
      deleteError = null;
      restoreTarget?.focus();
      restoreTarget = null;
    }
  });

  // Move focus into the drawer when it opens (unless a confirm dialog is on top).
  $effect(() => {
    if (show && !confirmDelete && panelEl && !panelEl.contains(document.activeElement)) {
      panelEl.focus();
    }
  });

  // Restore focus if the drawer unmounts while open.
  $effect(() => {
    return () => {
      if (restoreTarget) {
        restoreTarget.focus();
        restoreTarget = null;
      }
    };
  });

  function getFocusableElements(): HTMLElement[] {
    if (!panelEl) {
      return [];
    }
    return Array.from(panelEl.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
      (el) => !el.hasAttribute('disabled') && el.getAttribute('aria-hidden') !== 'true'
    );
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!show || confirmDelete) {
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      onClose();
      return;
    }
    if (event.key !== 'Tab') {
      return;
    }

    const focusable = getFocusableElements();
    if (focusable.length === 0) {
      event.preventDefault();
      panelEl?.focus();
      return;
    }

    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    const active = document.activeElement;
    const isInside = panelEl ? panelEl.contains(active) : false;

    if (event.shiftKey) {
      if (!isInside || active === first || active === panelEl) {
        event.preventDefault();
        last.focus();
      }
    } else if (!isInside || active === last || active === panelEl) {
      event.preventDefault();
      first.focus();
    }
  }

  function handleOverlayClick(event: MouseEvent) {
    if (event.target === event.currentTarget && !deleting) {
      onClose();
    }
  }

  function isRemoteDeleted(session: TaskSession): boolean {
    return session.hidden_reason === 'remote_deleted';
  }

  async function restoreHidden(session: TaskSession) {
    if (restoringId || deleting || isRemoteDeleted(session)) {
      return;
    }
    restoringId = session.id;
    error = null;
    try {
      await api.restoreSession(session.id);
      pushToast('Session restored', 'success');
      onChanged();
      await loadHidden();
    } catch (e) {
      error = `Failed to restore session: ${errorMessage(e)}`;
    } finally {
      restoringId = null;
    }
  }

  function requestDelete(session: TaskSession) {
    if (!session.tracker_worklog_id || isRemoteDeleted(session) || deleting) {
      return;
    }
    deleteError = null;
    if (!get(preferences).confirmJiraDelete) {
      confirmDelete = null;
      void deleteFromJira(session);
      return;
    }
    confirmDelete = session;
  }

  function cancelDelete() {
    if (deleting) {
      return;
    }
    confirmDelete = null;
    deleteError = null;
  }

  function confirmDeleteFromJira() {
    if (!confirmDelete || deleting) {
      return;
    }
    void deleteFromJira(confirmDelete);
  }

  async function deleteFromJira(target: TaskSession) {
    if (deleting) {
      return;
    }
    const fromConfirm = confirmDelete?.id === target.id;
    deleting = true;
    deleteError = null;
    try {
      await api.deleteSession(target.id, 'jira');
      confirmDelete = null;
      pushToast('Worklog deleted from Jira', 'success');
      onChanged();
      await loadHidden();
    } catch (e) {
      const message = errorMessage(e);
      if (fromConfirm) {
        deleteError = message;
      } else {
        const summary = `Failed to delete from Jira: ${message}`;
        error = summary;
        pushToast(summary, 'error');
      }
    } finally {
      deleting = false;
    }
  }

  function formatDate(dateStr: string): string {
    const date = new Date(dateStr);
    if (Number.isNaN(date.getTime())) {
      return dateStr;
    }
    return date.toLocaleDateString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    });
  }

  const deleteMessage = $derived.by(() => {
    if (!confirmDelete) {
      return '';
    }
    const issue = confirmDelete.issue_key || '(no issue key)';
    const date = formatDate(confirmDelete.start_date);
    const duration = formatDurationSeconds(sessionDurationSeconds(confirmDelete));
    return `Delete the Jira worklog for ${issue} on ${date} (${duration})?\nPermanently deletes the linked worklog in Jira. Cannot be undone.`;
  });
</script>

<svelte:window onkeydown={handleKeydown} />

{#if show}
  <div class="drawer-overlay" role="presentation" onclick={handleOverlayClick}>
    <div
      class="drawer"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      tabindex="-1"
      bind:this={panelEl}
    >
      <header class="drawer-header">
        <div class="drawer-heading">
          <h2 id={titleId} class="drawer-title">Hidden sessions</h2>
          <p class="drawer-subtitle">
            Hidden sessions stay in Jira unless they were deleted there.
          </p>
        </div>
        <button
          type="button"
          class="icon-button"
          aria-label="Close hidden sessions"
          title="Close hidden sessions"
          disabled={deleting}
          onclick={onClose}
        >
          <svg
            width="16"
            height="16"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            aria-hidden="true"
          >
            <line x1="18" y1="6" x2="6" y2="18" />
            <line x1="6" y1="6" x2="18" y2="18" />
          </svg>
        </button>
      </header>

      <div class="drawer-body">
        {#if error && hiddenSessions.length > 0}
          <div class="drawer-error inline" role="alert">{error}</div>
        {/if}

        {#if loading && hiddenSessions.length === 0}
          <p class="drawer-status" role="status">
            <span class="spinner" aria-hidden="true"></span> Loading hidden sessions…
          </p>
        {:else if error && hiddenSessions.length === 0}
          <div class="drawer-state" role="alert">
            <p class="drawer-state-title">Couldn't load hidden sessions</p>
            <p class="drawer-error">{error}</p>
            <button type="button" class="btn btn-secondary" onclick={() => void loadHidden()}>
              Retry
            </button>
          </div>
        {:else if hiddenSessions.length === 0}
          <div class="drawer-state">
            <p class="drawer-state-title">No hidden sessions</p>
            <p class="drawer-state-detail">
              Sessions you remove from this app appear here and can be restored locally.
            </p>
          </div>
        {:else}
          <ul class="hidden-list">
            {#each hiddenSessions as hidden (hidden.id)}
              <li class="hidden-item">
                <div class="hidden-item-main">
                  <div class="hidden-item-top">
                    <span class="hidden-issue">{hidden.issue_key || 'No issue key'}</span>
                    {#if isRemoteDeleted(hidden)}
                      <span class="hidden-reason deleted">Deleted from Jira</span>
                    {:else}
                      <span class="hidden-reason">Hidden locally; not deleted from Jira</span>
                    {/if}
                  </div>
                  <p class="hidden-meta">
                    <span>{formatDate(hidden.start_date)}</span>
                    {#if formatSessionTimeRange(hidden)}
                      <span>{formatSessionTimeRange(hidden)}</span>
                    {/if}
                    <span>{formatDurationSeconds(sessionDurationSeconds(hidden))}</span>
                    {#if hidden.tracker_worklog_id}
                      <span>Worklog <code>{hidden.tracker_worklog_id}</code></span>
                    {/if}
                  </p>
                  {#if hidden.comment}
                    <p class="hidden-comment">{hidden.comment}</p>
                  {/if}
                </div>
                {#if !isRemoteDeleted(hidden)}
                  <div class="hidden-actions">
                    <button
                      type="button"
                      class="btn btn-secondary"
                      disabled={restoringId === hidden.id || deleting}
                      onclick={() => void restoreHidden(hidden)}
                    >
                      {restoringId === hidden.id ? 'Restoring…' : 'Restore locally'}
                    </button>
                    {#if hidden.tracker_worklog_id}
                      <button
                        type="button"
                        class="btn btn-danger"
                        disabled={deleting || restoringId === hidden.id}
                        onclick={() => requestDelete(hidden)}
                      >
                        Delete from Jira
                      </button>
                    {/if}
                  </div>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}
      </div>
    </div>
  </div>
{/if}

<ConfirmDialog
  show={confirmDelete !== null}
  title="Delete from Jira?"
  message={deleteMessage}
  confirmLabel="Delete from Jira"
  destructive={true}
  busy={deleting}
  error={deleteError ?? undefined}
  onConfirm={() => void confirmDeleteFromJira()}
  onCancel={cancelDelete}
/>

<style>
  .drawer-overlay {
    position: fixed;
    inset: 0;
    z-index: 900;
    display: flex;
    justify-content: flex-end;
    background: var(--overlay);
  }

  .drawer {
    display: flex;
    flex-direction: column;
    width: min(440px, 100vw);
    height: 100%;
    background: var(--surface-raised);
    color: var(--text);
    border-left: 1px solid var(--border);
    box-shadow: var(--shadow);
    outline: none;
    animation: drawer-in 160ms ease;
  }

  @keyframes drawer-in {
    from {
      transform: translateX(16px);
      opacity: 0;
    }
    to {
      transform: translateX(0);
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .drawer {
      animation: none;
    }
  }

  .drawer-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-4) var(--space-3);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .drawer-heading {
    min-width: 0;
  }

  .drawer-title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
    color: var(--text);
  }

  .drawer-subtitle {
    margin: var(--space-1) 0 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .icon-button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }

  .icon-button:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .icon-button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .drawer-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: var(--space-4);
  }

  .drawer-status {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: 0;
    color: var(--text-muted);
    font-size: var(--text-sm);
  }

  .drawer-state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-4) 0;
  }

  .drawer-state-title {
    margin: 0;
    font-size: var(--text-base);
    font-weight: 600;
    color: var(--text);
  }

  .drawer-state-detail {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .drawer-error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .drawer-error.inline {
    margin-bottom: var(--space-3);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
  }

  .hidden-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .hidden-item {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
  }

  .hidden-item-main {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .hidden-item-top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .hidden-issue {
    font-family: 'SF Mono', Monaco, monospace;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .hidden-reason {
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .hidden-reason.deleted {
    color: var(--danger);
  }

  .hidden-meta {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin: 0;
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .hidden-meta code {
    font-family: 'SF Mono', Monaco, monospace;
  }

  .hidden-comment {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text);
    overflow-wrap: anywhere;
  }

  .hidden-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .hidden-actions .btn {
    min-height: 32px;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-xs);
  }

  .spinner {
    display: inline-block;
    width: 12px;
    height: 12px;
    border: 2px solid var(--border);
    border-top-color: var(--text-muted);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>

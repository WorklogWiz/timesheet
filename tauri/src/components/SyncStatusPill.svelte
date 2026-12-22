<script lang="ts">
  import type { TaskSession } from '../lib/types';
  import {
    formatSessionTimeRange,
    getSessionSyncState,
    getSyncDescription,
    getSyncLabel,
    type SessionSyncState,
  } from '../lib/sessionStatus';

  interface Props {
    session: TaskSession;
    state?: SessionSyncState;
  }

  let { session, state: stateOverride }: Props = $props();

  const uid = $props.id();
  const popoverId = `${uid}-popover`;

  let open = $state(false);
  let rootEl = $state<HTMLDivElement | null>(null);

  const resolvedState = $derived(stateOverride ?? getSessionSyncState(session));
  const label = $derived(getSyncLabel(resolvedState));
  const description = $derived(getSyncDescription(resolvedState, session));
  const accessibleLabel = $derived(`Sync status: ${label}. ${description}`);
  const dateText = $derived.by(() => {
    const date = new Date(session.start_date);
    if (Number.isNaN(date.getTime())) {
      return session.start_date;
    }
    return date.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
  });
  const timeRange = $derived(formatSessionTimeRange(session));

  function toggle() {
    open = !open;
  }

  function close() {
    open = false;
  }

  function handleWindowClick(event: MouseEvent) {
    if (!open) {
      return;
    }
    if (rootEl && event.target instanceof Node && !rootEl.contains(event.target)) {
      open = false;
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (open && event.key === 'Escape') {
      event.preventDefault();
      open = false;
    }
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleWindowKeydown} />

<div class="pill-wrap" bind:this={rootEl}>
  <button
    type="button"
    class="sync-pill sync-{resolvedState}"
    aria-label={accessibleLabel}
    title={accessibleLabel}
    aria-expanded={open}
    aria-haspopup="dialog"
    aria-controls={open ? popoverId : undefined}
    onclick={toggle}
  >
    <span class="pill-icon" aria-hidden="true">
      {#if resolvedState === 'in_jira'}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3">
          <polyline points="20 6 9 17 4 12" />
        </svg>
      {:else if resolvedState === 'active'}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <circle cx="12" cy="12" r="9" />
          <polyline points="12 7 12 12 15 14" />
        </svg>
      {:else if resolvedState === 'needs_attention'}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" />
          <line x1="12" y1="9" x2="12" y2="13" />
          <line x1="12" y1="17" x2="12.01" y2="17" />
        </svg>
      {:else}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M12 20h9" />
          <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
        </svg>
      {/if}
    </span>
    <span class="pill-text">{label}</span>
  </button>

  {#if open}
    <div id={popoverId} class="sync-popover" role="dialog" aria-label="Sync details">
      <p class="popover-title">{label}</p>
      <p class="popover-description">{description}</p>
      <dl class="popover-details">
        <div class="detail-row">
          <dt>Issue</dt>
          <dd>{session.issue_key || 'No issue key'}</dd>
        </div>
        {#if session.tracker_worklog_id}
          <div class="detail-row">
            <dt>Worklog ID</dt>
            <dd><code>{session.tracker_worklog_id}</code></dd>
          </div>
        {/if}
        <div class="detail-row">
          <dt>Date</dt>
          <dd>{dateText}</dd>
        </div>
        {#if timeRange}
          <div class="detail-row">
            <dt>Time</dt>
            <dd>{timeRange}</dd>
          </div>
        {/if}
      </dl>
      <button type="button" class="btn btn-secondary popover-close" onclick={close}>Close</button>
    </div>
  {/if}
</div>

<style>
  .pill-wrap {
    position: relative;
    display: inline-flex;
    max-width: 100%;
  }

  .sync-pill {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: 32px;
    padding: 2px var(--space-2);
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--surface-muted);
    color: var(--text-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 500;
    line-height: 1.4;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color 150ms ease,
      border-color 150ms ease,
      box-shadow 150ms ease;
  }

  .sync-pill:hover {
    border-color: var(--border-strong);
    background: var(--surface-hover);
  }

  .sync-pill:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    box-shadow: 0 0 0 3px var(--focus-ring);
  }

  .sync-pill.sync-in_jira {
    background: var(--success-soft);
    color: var(--success);
  }

  .sync-pill.sync-draft {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .sync-pill.sync-needs_attention {
    background: var(--warning-soft);
    color: var(--warning);
  }

  .sync-pill.sync-active {
    background: var(--success-soft);
    color: var(--success);
  }

  .pill-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .pill-icon svg {
    display: block;
  }

  .pill-text {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .sync-popover {
    position: absolute;
    top: calc(100% + var(--space-1));
    right: 0;
    z-index: 20;
    width: min(260px, 70vw);
    padding: var(--space-3);
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow);
    text-align: left;
    white-space: normal;
  }

  .popover-title {
    margin: 0 0 var(--space-1);
    font-size: var(--text-sm);
    font-weight: 600;
  }

  .popover-description {
    margin: 0 0 var(--space-2);
    font-size: var(--text-xs);
    color: var(--text-muted);
    line-height: 1.4;
  }

  .popover-details {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin: 0 0 var(--space-3);
  }

  .detail-row {
    display: flex;
    gap: var(--space-2);
    font-size: var(--text-xs);
  }

  .detail-row dt {
    flex-shrink: 0;
    min-width: 68px;
    color: var(--text-muted);
  }

  .detail-row dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .detail-row code {
    font-family: 'SF Mono', Monaco, monospace;
  }

  .popover-close {
    min-height: 32px;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-xs);
  }
</style>

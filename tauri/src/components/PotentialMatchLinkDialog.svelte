<script lang="ts">
  import { createBubbler, stopPropagation } from 'svelte/legacy';

  const bubble = createBubbler();
  import type { LinkDiff, PotentialMatch } from '../lib/types';

  interface Props {
    match?: PotentialMatch | null;
    diffs?: LinkDiff[];
    linking?: boolean;
    error?: string | null;
    onConfirm: () => void;
    onCancel: () => void;
  }

  let {
    match = null,
    diffs = [],
    linking = false,
    error = null,
    onConfirm,
    onCancel
  }: Props = $props();

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape' && !linking) {
      onCancel();
    }
  }
</script>

{#if match}
  <div class="modal-overlay" role="presentation" onclick={() => !linking && onCancel()} onkeydown={handleKeydown}>
    <div
      class="modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="link-confirm-title"
      tabindex="-1"
      onclick={stopPropagation(bubble('click'))}
      onkeydown={stopPropagation(bubble('keydown'))}
    >
      <div class="modal-header">
        <h2 id="link-confirm-title">Confirm Link</h2>
        <button class="close-btn" onclick={onCancel} disabled={linking}>✕</button>
      </div>

      <div class="modal-body">
        <p class="link-description">
          The local draft differs from the Jira worklog in {match.issue_key}. Linking keeps the
          draft's local ID and tags and adopts the Jira values shown below.
        </p>

        {#if error}
          <div class="error-message" role="alert">{error}</div>
        {/if}

        <div class="comparison">
          <div class="comparison-row comparison-header">
            <span class="label"></span>
            <span class="value-head">Local draft</span>
            <span class="value-head">Jira worklog</span>
          </div>
          {#each diffs as diff}
            <div class="comparison-row">
              <span class="label">{diff.field}</span>
              <span class="value local-value">{diff.local}</span>
              <span class="value remote-value">{diff.remote}</span>
            </div>
          {/each}
        </div>
      </div>

      <div class="modal-footer">
        <button class="btn variant-ghost-surface" onclick={onCancel} disabled={linking}>Cancel</button>
        <button class="btn variant-filled-primary" onclick={onConfirm} disabled={linking}>
          {linking ? 'Linking…' : 'Link anyway'}
        </button>
      </div>
    </div>
  </div>
{/if}

<style>
  .modal-overlay {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.55);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1100;
  }

  .modal {
    background: var(--bg-primary);
    border-radius: 12px;
    width: 90%;
    max-width: 560px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.35);
    overflow: hidden;
  }

  .modal-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 16px 20px;
    border-bottom: 1px solid var(--border-color);
  }

  .modal-header h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }

  .close-btn {
    padding: 4px 8px;
    background: transparent;
    border: none;
    cursor: pointer;
    font-size: 18px;
    color: var(--text-secondary);
  }

  .close-btn:hover:not(:disabled) {
    color: var(--text-primary);
  }

  .modal-body {
    padding: 20px;
  }

  .link-description {
    margin: 0 0 16px;
    font-size: 13px;
    color: var(--text-secondary);
  }

  .error-message {
    padding: 10px 12px;
    background: #fee2e2;
    border: 1px solid #f87171;
    border-radius: 6px;
    color: #dc2626;
    font-size: 13px;
    margin-bottom: 16px;
    word-break: break-word;
  }

  .comparison {
    border: 1px solid var(--border-color);
    border-radius: 8px;
    overflow: hidden;
  }

  .comparison-row {
    display: grid;
    grid-template-columns: 80px 1fr 1fr;
    gap: 10px;
    padding: 8px 12px;
    font-size: 12px;
    border-top: 1px solid var(--border-color);
  }

  .comparison-row:first-child {
    border-top: none;
  }

  .comparison-header {
    background: var(--bg-secondary);
    font-weight: 600;
    color: var(--text-secondary);
  }

  .label {
    color: var(--text-secondary);
  }

  .value {
    word-break: break-word;
  }

  .local-value {
    color: #b45309;
  }

  .remote-value {
    color: #1d4ed8;
  }

  .modal-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 16px 20px;
    border-top: 1px solid var(--border-color);
  }

  @media (prefers-color-scheme: dark) {
    .error-message {
      background: #450a0a;
      border-color: #dc2626;
    }

    .local-value {
      color: #fbbf24;
    }

    .remote-value {
      color: #60a5fa;
    }
  }
</style>

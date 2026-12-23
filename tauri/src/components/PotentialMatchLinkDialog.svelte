<script lang="ts">
  import Modal from './Modal.svelte';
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

  function handleClose() {
    if (!linking) {
      onCancel();
    }
  }
</script>

{#snippet footer()}
  <button type="button" class="btn btn-secondary" onclick={onCancel} disabled={linking}>
    Cancel
  </button>
  <button type="button" class="btn btn-primary" onclick={onConfirm} disabled={linking}>
    {linking ? 'Linking…' : 'Link anyway'}
  </button>
{/snippet}

<Modal
  show={match !== null}
  title="Confirm Link"
  size="md"
  closeOnOverlay={!linking}
  closeDisabled={linking}
  onClose={handleClose}
  {footer}
>
  {#if match}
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
  {/if}
</Modal>

<style>
  .link-description {
    margin: 0 0 var(--space-4);
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .error-message {
    padding: var(--space-2) var(--space-3);
    margin-bottom: var(--space-4);
    border: 1px solid var(--danger);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .comparison {
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    overflow: hidden;
  }

  .comparison-row {
    display: grid;
    grid-template-columns: 80px 1fr 1fr;
    gap: var(--space-2);
    padding: var(--space-2) var(--space-3);
    font-size: var(--text-xs);
    border-top: 1px solid var(--border);
  }

  .comparison-row:first-child {
    border-top: none;
  }

  .comparison-header {
    background: var(--surface-muted);
    font-weight: 600;
    color: var(--text-muted);
  }

  .label {
    color: var(--text-muted);
  }

  .value {
    overflow-wrap: anywhere;
  }

  .local-value {
    color: var(--warning);
  }

  .remote-value {
    color: var(--accent);
  }
</style>

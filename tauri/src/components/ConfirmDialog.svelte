<script lang="ts">
  import Modal from './Modal.svelte';

  interface Props {
    show: boolean;
    title: string;
    message: string;
    confirmLabel: string;
    cancelLabel?: string;
    destructive?: boolean;
    busy?: boolean;
    error?: string;
    onConfirm: () => void;
    onCancel: () => void;
  }

  let {
    show,
    title,
    message,
    confirmLabel,
    cancelLabel = 'Cancel',
    destructive = false,
    busy = false,
    error,
    onConfirm,
    onCancel,
  }: Props = $props();

  function handleCancel() {
    if (busy) {
      return;
    }
    onCancel();
  }
</script>

{#snippet footer()}
  <button type="button" class="btn btn-secondary" disabled={busy} onclick={handleCancel}>
    {cancelLabel}
  </button>
  <button
    type="button"
    class={destructive ? 'btn btn-danger' : 'btn btn-primary'}
    disabled={busy}
    aria-busy={busy}
    onclick={onConfirm}
  >
    {confirmLabel}
  </button>
{/snippet}

<Modal {show} {title} onClose={handleCancel} size="sm" {footer}>
  <p class="confirm-message">{message}</p>
  {#if error}
    <p class="confirm-error" role="alert">{error}</p>
  {/if}
</Modal>

<style>
  .confirm-message {
    margin: 0;
    white-space: pre-line;
  }

  .confirm-error {
    margin: var(--space-3) 0 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }
</style>

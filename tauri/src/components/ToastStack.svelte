<script lang="ts">
  import { dismissToast, toasts } from '../lib/toasts';
</script>

<div class="toast-stack">
  {#each $toasts as toast (toast.id)}
    <div class="toast toast-{toast.kind}" role="status" aria-live="polite">
      <span class="toast-message">{toast.message}</span>
      <button
        type="button"
        class="toast-dismiss"
        aria-label="Dismiss notification"
        title="Dismiss notification"
        onclick={() => dismissToast(toast.id)}
      >
        <svg
          width="14"
          height="14"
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
    </div>
  {/each}
</div>

<style>
  .toast-stack {
    position: fixed;
    top: var(--space-4);
    right: var(--space-4);
    z-index: 1100;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: min(360px, calc(100vw - var(--space-6)));
    pointer-events: none;
  }

  .toast {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-3);
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-left: 3px solid var(--accent);
    border-radius: var(--radius-md);
    box-shadow: var(--shadow);
    font-size: var(--text-sm);
    pointer-events: auto;
    animation: toast-in 150ms ease;
  }

  .toast-success {
    border-left-color: var(--success);
  }

  .toast-error {
    border-left-color: var(--danger);
  }

  .toast-message {
    flex: 1;
    min-width: 0;
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  .toast-dismiss {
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
    transition:
      background-color 150ms ease,
      color 150ms ease;
  }

  .toast-dismiss:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .toast-dismiss:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  @keyframes toast-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>

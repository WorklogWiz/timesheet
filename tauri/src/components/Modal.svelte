<script lang="ts">
  import type { Snippet } from 'svelte';

  interface Props {
    show: boolean;
    title: string;
    description?: string;
    size?: 'sm' | 'md' | 'lg';
    closeOnOverlay?: boolean;
    closeDisabled?: boolean;
    onClose: () => void;
    children: Snippet;
    footer?: Snippet;
  }

  let {
    show,
    title,
    description,
    size = 'md',
    closeOnOverlay = false,
    closeDisabled = false,
    onClose,
    children,
    footer,
  }: Props = $props();

  const uid = $props.id();
  const titleId = `${uid}-title`;
  const descriptionId = `${uid}-description`;

  const FOCUSABLE_SELECTOR =
    'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), [tabindex]:not([tabindex="-1"])';

  let panelEl = $state<HTMLDivElement | null>(null);
  let wasOpen = false;
  let restoreTarget: HTMLElement | null = null;

  function getFocusableElements(): HTMLElement[] {
    if (!panelEl) {
      return [];
    }
    return Array.from(panelEl.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter(
      (el) => !el.hasAttribute('hidden') && el.getAttribute('aria-hidden') !== 'true'
    );
  }

  // Capture the element that opened the dialog and restore focus when it closes.
  $effect(() => {
    if (show) {
      if (!wasOpen) {
        wasOpen = true;
        const active = typeof document !== 'undefined' ? document.activeElement : null;
        restoreTarget =
          active instanceof HTMLElement && active !== document.body ? active : null;
      }
    } else if (wasOpen) {
      wasOpen = false;
      restoreTarget?.focus();
      restoreTarget = null;
    }
  });

  // Move focus into the dialog when it opens.
  $effect(() => {
    if (show && panelEl && !panelEl.contains(document.activeElement)) {
      panelEl.focus();
    }
  });

  // Restore focus if the dialog is unmounted while still open.
  $effect(() => {
    return () => {
      if (restoreTarget) {
        restoreTarget.focus();
        restoreTarget = null;
      }
    };
  });

  function requestClose() {
    if (closeDisabled) {
      return;
    }
    onClose();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!show) {
      return;
    }

    if (event.key === 'Escape') {
      if (closeDisabled) {
        return;
      }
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
    if (closeOnOverlay && event.target === event.currentTarget) {
      requestClose();
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if show}
  <div class="modal-overlay" role="presentation" onclick={handleOverlayClick}>
    <div
      class="modal-panel modal-{size}"
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={description ? descriptionId : undefined}
      tabindex="-1"
      bind:this={panelEl}
    >
      <header class="modal-header">
        <div class="modal-heading">
          <h2 id={titleId} class="modal-title">{title}</h2>
          {#if description}
            <p id={descriptionId} class="modal-description">{description}</p>
          {/if}
        </div>
        <button
          type="button"
          class="modal-close"
          aria-label="Close dialog"
          title="Close dialog"
          disabled={closeDisabled}
          onclick={requestClose}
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

      <div class="modal-body">
        {@render children()}
      </div>

      {#if footer}
        <footer class="modal-footer">
          {@render footer()}
        </footer>
      {/if}
    </div>
  </div>
{/if}

<style>
  .modal-overlay {
    position: fixed;
    inset: 0;
    z-index: 1000;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: var(--space-4);
    background: var(--overlay);
  }

  .modal-panel {
    width: 100%;
    max-height: 90vh;
    overflow-y: auto;
    background: var(--surface-raised);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow);
    outline: none;
  }

  .modal-sm {
    max-width: 380px;
  }

  .modal-md {
    max-width: 500px;
  }

  .modal-lg {
    max-width: 720px;
  }

  .modal-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-4);
    padding: var(--space-4) var(--space-6) var(--space-2);
  }

  .modal-heading {
    min-width: 0;
  }

  .modal-title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
    color: var(--text);
  }

  .modal-description {
    margin: var(--space-1) 0 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .modal-close {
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

  .modal-close:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }

  .modal-close:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .modal-close:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .modal-body {
    padding: var(--space-3) var(--space-6) var(--space-4);
    font-size: var(--text-base);
    color: var(--text);
  }

  .modal-footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-6) var(--space-4);
    border-top: 1px solid var(--border);
  }
</style>

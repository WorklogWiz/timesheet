<script module lang="ts">
  export const WHATS_NEW_VERSION = 'local-drafts-model-v1';
  export const WHATS_NEW_STORAGE_KEY = 'whatsNewDismissedVersion';
</script>

<script lang="ts">
  const STORAGE_KEY = WHATS_NEW_STORAGE_KEY;

  function loadDismissed(): boolean {
    if (typeof window === 'undefined') {
      return false;
    }
    try {
      return localStorage.getItem(STORAGE_KEY) === WHATS_NEW_VERSION;
    } catch {
      return false;
    }
  }

  let dismissed = $state(loadDismissed());
  const uid = $props.id();
  const titleId = `${uid}-title`;

  function dismiss() {
    dismissed = true;
    try {
      localStorage.setItem(STORAGE_KEY, WHATS_NEW_VERSION);
    } catch {
      // Storage may be unavailable; keep the card dismissed in memory.
    }
  }
</script>

{#if !dismissed}
  <section class="whats-new-card" aria-labelledby={titleId}>
    <div class="whats-new-copy">
      <h2 id={titleId} class="whats-new-title">What's new: local drafts and Jira</h2>
      <p class="whats-new-detail">
        Sessions without an issue stay local as drafts, syncing uploads completed drafts to Jira,
        and Jira stays the source of truth for project worklogs.
      </p>
    </div>
    <button type="button" class="btn btn-secondary whats-new-dismiss" onclick={dismiss}>
      Got it
    </button>
  </section>
{/if}

<style>
  .whats-new-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-4);
    flex-wrap: wrap;
    flex-shrink: 0;
    padding: var(--space-3) var(--space-4);
    background: var(--accent-soft);
    border-bottom: 1px solid var(--border);
    color: var(--text);
  }

  .whats-new-copy {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1 1 260px;
  }

  .whats-new-title {
    margin: 0;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .whats-new-detail {
    margin: 0;
    font-size: var(--text-xs);
    line-height: 1.5;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }

  .whats-new-dismiss {
    flex-shrink: 0;
  }
</style>

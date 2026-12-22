<script lang="ts">
  interface Props {
    onConnect: () => void;
    onUseLocally: () => void;
  }

  let { onConnect, onUseLocally }: Props = $props();

  const uid = $props.id();
  const titleId = `${uid}-title`;
</script>

<section class="first-run-card" aria-labelledby={titleId}>
  <div class="first-run-copy">
    <h3 id={titleId} class="first-run-title">Welcome to Timesheet</h3>
    <p class="first-run-detail">
      Connect Jira to sync worklogs, or use Timesheet locally. Sessions without a Jira issue stay
      as local drafts on this computer until you connect Jira.
    </p>
  </div>
  <div class="first-run-actions">
    <button type="button" class="btn btn-primary" onclick={onConnect}>Connect Jira</button>
    <button type="button" class="btn btn-secondary" onclick={onUseLocally}>
      Use locally without Jira
    </button>
  </div>
</section>

<style>
  .first-run-card {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    max-width: 560px;
    margin: var(--space-6) auto;
    padding: var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.04);
  }

  .first-run-copy {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .first-run-title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
    color: var(--text);
  }

  .first-run-detail {
    margin: 0;
    font-size: var(--text-sm);
    line-height: 1.5;
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }

  .first-run-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>

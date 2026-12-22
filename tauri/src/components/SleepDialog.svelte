<script lang="ts">
  import Modal from './Modal.svelte';
  import { api } from '../lib/api';
  import {
    clearSleepPrompt,
    SLEEP_PROMPT_ACTIONS,
    sleepPrompt,
    type SleepPrompt,
  } from '../lib/stores';
  import type { SleepAction } from '../lib/types';

  let busyAction = $state<SleepAction | null>(null);
  let error = $state<string | null>(null);
  let dismissed = $state(false);
  let lastPrompt: SleepPrompt | null = null;

  const prompt = $derived($sleepPrompt);
  const show = $derived(prompt !== null && !dismissed);

  $effect(() => {
    if ($sleepPrompt !== lastPrompt) {
      lastPrompt = $sleepPrompt;
      dismissed = false;
      error = null;
      busyAction = null;
    }
  });

  async function choose(action: SleepAction) {
    busyAction = action;
    error = null;
    try {
      await api.sleepAction(action);
      clearSleepPrompt();
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      busyAction = null;
    }
  }

  function handleClose() {
    // Non-blocking: dismissing leaves the pending prompt reachable from the timer widget.
    dismissed = true;
  }
</script>

{#snippet footer()}
  {#each SLEEP_PROMPT_ACTIONS as entry (entry.action)}
    <button
      type="button"
      class={entry.action === 'continue' ? 'btn btn-primary' : 'btn btn-secondary'}
      disabled={busyAction !== null}
      onclick={() => void choose(entry.action)}
    >
      {entry.label}
    </button>
  {/each}
{/snippet}

<Modal {show} title="System wake detected" size="md" onClose={handleClose} {footer}>
  {#if prompt}
    <div class="sleep-summary">
      <p>
        Your computer was asleep for <strong>{prompt.sleepDuration}</strong>.
      </p>
      <p>
        {#if prompt.issueKey}
          You have an active timer running for
          <span class="issue-key">{prompt.issueKey}</span>.
        {:else}
          You have an active timer running.
        {/if}
      </p>
      <p class="question">What would you like to do?</p>
    </div>
    {#if error}
      <p class="sleep-error" role="alert">{error}</p>
    {/if}
  {/if}
</Modal>

<style>
  .sleep-summary {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .sleep-summary p {
    margin: 0;
    color: var(--text);
  }

  .issue-key {
    font-family: 'SF Mono', Monaco, monospace;
    font-weight: 600;
    color: var(--accent);
    background: var(--accent-soft);
    padding: 1px var(--space-2);
    border-radius: var(--radius-sm);
  }

  .question {
    font-weight: 500;
  }

  .sleep-error {
    margin: var(--space-3) 0 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }
</style>

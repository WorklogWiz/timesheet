<script lang="ts">
  import {
    hiddenSessionsDrawerOpen,
    SESSION_FILTER_OPTIONS,
    sessionFilter,
  } from '../lib/sessionView';

  let open = $state(false);
  let rootEl = $state<HTMLDivElement | null>(null);

  const currentLabel = $derived(
    SESSION_FILTER_OPTIONS.find((option) => option.value === $sessionFilter)?.label ?? 'All'
  );

  function handleWindowClick(event: MouseEvent) {
    if (!open) return;
    if (rootEl && event.target instanceof Node && !rootEl.contains(event.target)) {
      open = false;
    }
  }

  function handleWindowKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && open) {
      event.preventDefault();
      open = false;
    }
  }

  function chooseFilter(value: typeof $sessionFilter) {
    sessionFilter.set(value);
    open = false;
  }

  function openHiddenSessions() {
    hiddenSessionsDrawerOpen.set(true);
    open = false;
  }
</script>

<svelte:window onclick={handleWindowClick} onkeydown={handleWindowKeydown} />

<div class="filter-dropdown" bind:this={rootEl}>
  <button
    type="button"
    class="filter-trigger"
    aria-haspopup="menu"
    aria-expanded={open}
    aria-label={`Filter sessions: ${currentLabel}`}
    title="Filter sessions"
    onclick={() => (open = !open)}
  >
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
      <path d="M3 5h18" />
      <path d="M6 12h12" />
      <path d="M10 19h4" />
    </svg>
    <span class="filter-label">{currentLabel}</span>
    <svg class="filter-chevron" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
      <polyline points="6 9 12 15 18 9" />
    </svg>
  </button>

  {#if open}
    <div class="filter-menu" role="menu" aria-label="Session filters">
      {#each SESSION_FILTER_OPTIONS as option (option.value)}
        <button
          type="button"
          class="filter-option"
          role="menuitemradio"
          aria-checked={$sessionFilter === option.value}
          onclick={() => chooseFilter(option.value)}
        >
          <span>{option.label}</span>
          {#if $sessionFilter === option.value}
            <span class="filter-check" aria-hidden="true">✓</span>
          {/if}
        </button>
      {/each}
      <div class="filter-separator" role="separator"></div>
      <button
        type="button"
        class="filter-option"
        role="menuitem"
        onclick={openHiddenSessions}
      >
        <span>Hidden sessions</span>
      </button>
    </div>
  {/if}
</div>

<style>
  .filter-dropdown {
    position: relative;
    flex-shrink: 0;
  }

  .filter-trigger {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    height: 32px;
    min-height: 32px;
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--text-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
  }

  .filter-trigger:hover,
  .filter-trigger[aria-expanded='true'] {
    background: var(--surface-hover);
    color: var(--text);
  }

  .filter-trigger:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .filter-label {
    max-width: 110px;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .filter-chevron {
    opacity: 0.7;
    flex-shrink: 0;
  }

  .filter-menu {
    position: absolute;
    top: calc(100% + var(--space-1));
    left: 0;
    z-index: 900;
    min-width: 180px;
    padding: var(--space-1);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    box-shadow: var(--shadow);
  }

  .filter-option {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    width: 100%;
    min-height: 30px;
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 500;
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }

  .filter-option:hover,
  .filter-option:focus-visible {
    background: var(--accent-soft);
    color: var(--accent);
    outline: none;
  }

  .filter-check {
    color: var(--accent);
    font-weight: 700;
  }

  .filter-separator {
    height: 1px;
    margin: var(--space-1) 0;
    background: var(--border);
  }
</style>

<script lang="ts">
  import { api } from '../lib/api';
  import type { JiraIssue } from '../lib/types';

  interface Props {
    id: string;
    value?: string;
    inputClass?: string;
    placeholder?: string;
    disabled?: boolean;
    projectFilter?: string | null;
  }

  let {
    id,
    value = $bindable(''),
    inputClass = 'input',
    placeholder = 'e.g. PROJ-123 (optional)',
    disabled = false,
    projectFilter = null,
  }: Props = $props();

  const listboxId = $props.id();
  let rootEl = $state<HTMLDivElement | null>(null);
  let issues = $state<JiraIssue[]>([]);
  let loaded = $state(false);
  let loading = $state(false);
  let loadError = $state<string | null>(null);
  let open = $state(false);
  let activeIndex = $state(-1);

  const filteredIssues = $derived.by(() => {
    const query = value.trim().toLowerCase();
    let list = issues;
    if (query) {
      list = list.filter(
        (issue) =>
          issue.key.toLowerCase().includes(query) || issue.summary.toLowerCase().includes(query)
      );
    } else if (projectFilter?.trim()) {
      const prefix = `${projectFilter.trim().toUpperCase()}-`;
      list = list.filter((issue) => issue.key.toUpperCase().startsWith(prefix));
    }
    return [...list].sort((a, b) => a.key.localeCompare(b.key)).slice(0, 30);
  });

  async function ensureIssues() {
    if (loaded || loading) return;
    loading = true;
    loadError = null;
    try {
      issues = await api.getAllJiraIssues();
      loaded = true;
    } catch (error) {
      loadError = error instanceof Error ? error.message : String(error);
    } finally {
      loading = false;
    }
  }

  function openList() {
    if (disabled) return;
    open = true;
    activeIndex = -1;
    void ensureIssues();
  }

  function handleInput(event: Event) {
    value = (event.currentTarget as HTMLInputElement).value;
    open = true;
    activeIndex = -1;
    void ensureIssues();
  }

  function selectIssue(issue: JiraIssue) {
    value = issue.key;
    open = false;
    activeIndex = -1;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (disabled) return;
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      if (!open) {
        openList();
        return;
      }
      if (filteredIssues.length > 0) {
        activeIndex = (activeIndex + 1) % filteredIssues.length;
      }
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      if (open && filteredIssues.length > 0) {
        activeIndex = (activeIndex - 1 + filteredIssues.length) % filteredIssues.length;
      }
    } else if (event.key === 'Enter') {
      if (open && activeIndex >= 0 && filteredIssues[activeIndex]) {
        event.preventDefault();
        selectIssue(filteredIssues[activeIndex]);
      }
    } else if (event.key === 'Escape') {
      if (open) {
        event.preventDefault();
        event.stopPropagation();
        open = false;
        activeIndex = -1;
      }
    } else if (event.key === 'Tab') {
      open = false;
      activeIndex = -1;
    }
  }

  function handleWindowMousedown(event: MouseEvent) {
    if (!open) return;
    if (rootEl && event.target instanceof Node && !rootEl.contains(event.target)) {
      open = false;
      activeIndex = -1;
    }
  }
</script>

<svelte:window onmousedown={handleWindowMousedown} />

<div class="issue-input" bind:this={rootEl}>
  <input
    {id}
    class={inputClass}
    type="text"
    role="combobox"
    aria-autocomplete="list"
    aria-expanded={open}
    aria-controls={listboxId}
    aria-activedescendant={activeIndex >= 0 ? `${listboxId}-option-${activeIndex}` : undefined}
    value={value}
    {placeholder}
    {disabled}
    autocomplete="off"
    spellcheck="false"
    onfocus={openList}
    oninput={handleInput}
    onkeydown={handleKeydown}
  />

  {#if open}
    <div class="issue-suggestions" id={listboxId} role="listbox">
      {#if loading && !loaded}
        <div class="suggestion-status">Loading issues…</div>
      {:else if loadError}
        <div class="suggestion-status error" role="alert">{loadError}</div>
      {:else if filteredIssues.length === 0}
        <div class="suggestion-status">No matching issues</div>
      {:else}
        {#each filteredIssues as issue, index (issue.key)}
          <button
            type="button"
            id={`${listboxId}-option-${index}`}
            class={{ suggestion: true, active: index === activeIndex }}
            role="option"
            aria-selected={index === activeIndex}
            tabindex="-1"
            onmousedown={(event) => event.preventDefault()}
            onclick={() => selectIssue(issue)}
            onmouseenter={() => (activeIndex = index)}
          >
            <span class="suggestion-key">{issue.key}</span>
            <span class="suggestion-summary">{issue.summary}</span>
          </button>
        {/each}
      {/if}
    </div>
  {/if}
</div>

<style>
  .issue-input {
    position: relative;
    flex: 1;
    min-width: 0;
  }

  .issue-input :global(input) {
    width: 100%;
  }

  .issue-suggestions {
    position: absolute;
    top: calc(100% + var(--space-1));
    left: 0;
    right: 0;
    z-index: 60;
    max-height: 220px;
    overflow-y: auto;
    padding: var(--space-1);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--surface-raised);
    box-shadow: var(--shadow);
  }

  .suggestion {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    width: 100%;
    min-height: 28px;
    padding: var(--space-1) var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font-family: inherit;
    font-size: var(--text-xs);
    text-align: left;
    cursor: pointer;
  }

  .suggestion:hover,
  .suggestion.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .suggestion-key {
    flex-shrink: 0;
    font-family: 'SF Mono', Monaco, monospace;
    font-size: 11px;
    font-weight: 600;
  }

  .suggestion-summary {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-muted);
  }

  .suggestion.active .suggestion-summary,
  .suggestion:hover .suggestion-summary {
    color: inherit;
  }

  .suggestion-status {
    padding: var(--space-2);
    color: var(--text-muted);
    font-size: var(--text-xs);
  }

  .suggestion-status.error {
    color: var(--danger);
  }
</style>

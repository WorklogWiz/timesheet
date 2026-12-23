<script lang="ts">
  import type { JiraProjectInfo } from '../lib/types';

  interface Props {
    projects: JiraProjectInfo[];
    selected: string[];
    loading?: boolean;
    error?: string;
    onChange: (keys: string[]) => void;
  }

  let { projects, selected, loading = false, error = '', onChange }: Props = $props();

  let query = $state('');

  const selectedSet = $derived(new Set(selected));

  const filteredProjects = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) {
      return projects;
    }
    return projects.filter(
      (project) =>
        project.key.toLowerCase().includes(q) || project.name.toLowerCase().includes(q)
    );
  });

  // Keep selected keys visible as chips even when they are not part of the
  // fetched project list (e.g. manual keys or a failed fetch).
  const selectedChips = $derived(
    selected.map((key) => {
      const match = projects.find((project) => project.key === key);
      return { key, name: match?.name ?? '' };
    })
  );

  function toggleProject(key: string) {
    if (selectedSet.has(key)) {
      onChange(selected.filter((selectedKey) => selectedKey !== key));
    } else {
      onChange([...selected, key]);
    }
  }

  function removeProject(key: string) {
    onChange(selected.filter((selectedKey) => selectedKey !== key));
  }
</script>

<div class="project-multi-select">
  <div class="selected-region" aria-label="Selected projects" role="group">
    {#if selectedChips.length === 0}
      <span class="all-projects">All projects</span>
    {:else}
      <div class="chips">
        {#each selectedChips as chip (chip.key)}
          <span class="chip" title={chip.name || chip.key}>
            <span class="chip-key">{chip.key}</span>
            {#if chip.name}
              <span class="chip-name">{chip.name}</span>
            {/if}
            <button
              type="button"
              class="chip-remove"
              aria-label={`Remove ${chip.key}`}
              onclick={() => removeProject(chip.key)}
            >
              ×
            </button>
          </span>
        {/each}
      </div>
    {/if}
  </div>

  <input
    class="input project-search"
    type="search"
    placeholder="Search projects"
    aria-label="Search projects"
    autocomplete="off"
    spellcheck="false"
    bind:value={query}
  />

  {#if loading}
    <p class="state" role="status">Loading projects…</p>
  {:else if error}
    <p class="state state-error" role="alert">{error}</p>
  {:else if projects.length === 0}
    <p class="state">No projects available.</p>
  {:else if filteredProjects.length === 0}
    <p class="state">No projects match “{query.trim()}”.</p>
  {:else}
    <div class="project-options" role="group" aria-label="Available projects">
      {#each filteredProjects as project (project.key)}
        <button
          type="button"
          class="project-option"
          aria-pressed={selectedSet.has(project.key)}
          onclick={() => toggleProject(project.key)}
        >
          <span class="project-key">{project.key}</span>
          <span class="project-name">{project.name}</span>
        </button>
      {/each}
    </div>
  {/if}
</div>

<style>
  .project-multi-select {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .selected-region {
    min-height: 34px;
    display: flex;
    align-items: center;
    padding: var(--space-2) var(--space-3);
    border: 1px dashed var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-muted);
    font-size: var(--text-sm);
  }

  .all-projects {
    color: var(--text-muted);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    min-height: 32px;
    padding: 0 var(--space-1) 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--text);
    font-size: var(--text-xs);
  }

  .chip-key {
    font-weight: 600;
  }

  .chip-name {
    color: var(--text-muted);
  }

  .chip-remove {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--text-muted);
    font-size: 14px;
    line-height: 1;
    cursor: pointer;
  }

  .chip-remove:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .chip-remove:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .project-search {
    width: 100%;
  }

  .state {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--text-muted);
  }

  .state-error {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
  }

  .project-options {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 220px;
    overflow-y: auto;
    padding: var(--space-1);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }

  .project-option {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    width: 100%;
    min-height: 32px;
    padding: var(--space-1) var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text);
    font-family: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .project-option:hover {
    background: var(--surface-hover);
  }

  .project-option:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .project-option[aria-pressed='true'] {
    background: var(--accent-soft);
    border-color: var(--accent);
  }

  .project-key {
    font-weight: 600;
    font-family: 'SF Mono', Monaco, monospace;
  }

  .project-name {
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>

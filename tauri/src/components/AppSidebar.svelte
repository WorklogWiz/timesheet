<script lang="ts">
  import type { Route } from '../lib/types';

  interface Props {
    currentRoute: Route;
    collapsed: boolean;
    onToggleCollapsed: () => void;
  }

  let { currentRoute, collapsed, onToggleCollapsed }: Props = $props();

  const NAV_ITEMS: Array<{ route: Route; label: string }> = [
    { route: '/sessions', label: 'Sessions' },
    { route: '/week', label: 'Week' },
  ];
</script>

<aside id="app-sidebar" class={{ sidebar: true, collapsed }} aria-label="Sidebar">
  <div class="sidebar-top" data-tauri-drag-region>
    {#if !collapsed}
      <button
        type="button"
        class="sidebar-collapse"
        onclick={onToggleCollapsed}
        aria-label="Collapse sidebar"
        aria-expanded="true"
        aria-controls="app-sidebar"
        title="Collapse sidebar"
      >
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <rect x="3" y="4" width="18" height="16" rx="2" />
          <line x1="9" y1="4" x2="9" y2="20" />
        </svg>
      </button>
    {/if}
  </div>

  <nav class="sidebar-nav" aria-label="Primary">
    {#each NAV_ITEMS as item (item.route)}
      <a
        class={{ 'nav-link': true, active: currentRoute === item.route }}
        href={`#${item.route}`}
        aria-label={item.label}
        aria-current={currentRoute === item.route ? 'page' : undefined}
        title={collapsed ? item.label : undefined}
      >
        <svg class="nav-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          {#if item.route === '/sessions'}
            <line x1="8" y1="6" x2="21" y2="6" />
            <line x1="8" y1="12" x2="21" y2="12" />
            <line x1="8" y1="18" x2="21" y2="18" />
            <line x1="3" y1="6" x2="3.01" y2="6" />
            <line x1="3" y1="12" x2="3.01" y2="12" />
            <line x1="3" y1="18" x2="3.01" y2="18" />
          {:else}
            <rect x="3" y="4" width="18" height="18" rx="2" ry="2" />
            <line x1="16" y1="2" x2="16" y2="6" />
            <line x1="8" y1="2" x2="8" y2="6" />
            <line x1="3" y1="10" x2="21" y2="10" />
          {/if}
        </svg>
        {#if !collapsed}
          <span class="nav-label">{item.label}</span>
        {/if}
      </a>
    {/each}
  </nav>

  <div class="sidebar-footer">
    <a
      class={{ 'nav-link': true, active: currentRoute === '/settings' }}
      href="#/settings"
      aria-label="Settings"
      aria-current={currentRoute === '/settings' ? 'page' : undefined}
      title={collapsed ? 'Settings' : undefined}
    >
      <svg class="nav-icon" width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
        <circle cx="12" cy="12" r="3" />
        <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
      </svg>
      {#if !collapsed}
        <span class="nav-label">Settings</span>
      {/if}
    </a>
  </div>
</aside>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 208px;
    height: 100%;
    flex-shrink: 0;
    padding: 0 var(--space-2) var(--space-3);
    background: var(--surface);
    border-right: 1px solid var(--border);
    box-sizing: border-box;
    overflow: hidden;
    transition:
      width 150ms ease,
      padding 150ms ease;
  }

  .sidebar.collapsed {
    width: var(--sidebar-collapsed-width, 56px);
    padding: var(--space-2) var(--space-2);
  }

  .sidebar-top {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    height: 52px;
    flex-shrink: 0;
    padding: 0 var(--space-2) 0 var(--space-3);
    box-sizing: border-box;
  }

  :global(.app-shell.macos) .sidebar-top {
    padding-left: 88px;
  }

  .sidebar-collapse {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    padding: 0;
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }

  .sidebar-collapse:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .sidebar-collapse:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .sidebar-nav,
  .sidebar-footer {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    width: 100%;
  }

  .sidebar-footer {
    margin-top: auto;
    padding-top: var(--space-2);
    border-top: 1px solid var(--border);
  }

  .nav-link {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-height: 32px;
    padding: var(--space-2);
    border: none;
    border-radius: var(--radius-sm);
    background: transparent;
    color: var(--text-muted);
    font-family: inherit;
    font-size: var(--text-sm);
    font-weight: 500;
    text-align: left;
    text-decoration: none;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background-color 150ms ease,
      color 150ms ease;
  }

  .sidebar.collapsed .nav-link {
    justify-content: center;
    padding: var(--space-2) 0;
  }

  .nav-link:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .nav-link:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .nav-link.active {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .nav-icon {
    flex-shrink: 0;
  }

  .nav-label {
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>

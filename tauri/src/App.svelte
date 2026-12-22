<script lang="ts">
  import "./app.css"; // Tailwind + Skeleton styles
  import { onMount } from "svelte";
  import { writable } from "svelte/store";
  import { emit, listen } from "@tauri-apps/api/event";
  import { initTheme, theme } from "./lib/theme";
  import { initSleepMonitor } from "./lib/sleepMonitor";
  import { clearSleepPrompt, pendingAddSession } from "./lib/stores";
  import { sessionSearchQuery } from "./lib/sessionView";
  import { syncDialogOpen } from "./lib/dialogs";
  import { goToToday, shiftWeek, weekTitle } from "./lib/weekNavigation";
  import type { Route } from "./lib/types";

  // Import views
  import SessionsView from "./views/SessionsView.svelte";
  import WeekView from "./views/WeekView.svelte";
  import SettingsView from "./views/SettingsView.svelte";
  import AppSidebar from "./components/AppSidebar.svelte";
  import TimerBar from "./components/TimerBar.svelte";
  import SyncStatusChip from "./components/SyncStatusChip.svelte";
  import SyncDialog from "./components/SyncDialog.svelte";
  import SleepDialog from "./components/SleepDialog.svelte";
  import ToastStack from "./components/ToastStack.svelte";
  import WhatsNewCard from "./components/WhatsNewCard.svelte";
  import SessionFilterDropdown from "./components/SessionFilterDropdown.svelte";

  // Sessions is the default landing route; the timer lives in the title bar.
  const DEFAULT_ROUTE: Route = "/sessions";
  const ROUTES: Route[] = ["/sessions", "/week", "/settings"];
  const ROUTE_TITLES: Record<Route, string> = {
    "/sessions": "Sessions",
    "/week": "Week",
    "/settings": "Settings",
  };
  const SIDEBAR_STORAGE_KEY = "sidebarCollapsed";
  const isMac =
    typeof navigator !== "undefined" &&
    /Mac/.test(navigator.platform || navigator.userAgent);

  function isRoute(value: string): value is Route {
    return (ROUTES as string[]).includes(value);
  }

  function loadSidebarCollapsed(): boolean {
    if (typeof window === "undefined") {
      return false;
    }
    try {
      return localStorage.getItem(SIDEBAR_STORAGE_KEY) === "true";
    } catch {
      return false;
    }
  }

  // Router state
  const currentRoute = writable<Route>(DEFAULT_ROUTE);
  let sidebarCollapsed = $state(loadSidebarCollapsed());

  function toggleSidebar() {
    sidebarCollapsed = !sidebarCollapsed;
    try {
      localStorage.setItem(SIDEBAR_STORAGE_KEY, String(sidebarCollapsed));
    } catch {
      // Storage may be unavailable (private mode, quota); keep in-memory state.
    }
  }

  function openAddSession() {
    pendingAddSession.set(true);
    if ($currentRoute !== "/sessions") {
      window.location.hash = "#/sessions";
    }
  }

  // Initialize theme and sleep monitor on mount
  onMount(() => {
    let destroyed = false;
    const cleanups: Array<() => void> = [];
    const register = (promise: Promise<() => void>) => {
      promise
        .then((unlisten) => {
          if (destroyed) {
            unlisten();
          } else {
            cleanups.push(unlisten);
          }
        })
        .catch((error) => console.error("Failed to listen for event:", error));
    };

    initTheme();
    void initSleepMonitor();

    // Handle hash-based routing
    function handleRoute() {
      const hash = window.location.hash.slice(1);
      currentRoute.set(isRoute(hash) ? hash : DEFAULT_ROUTE);
    }

    // Refresh data when window gains focus (to pick up CLI changes)
    function handleWindowFocus() {
      emit("refresh-data", {});
    }

    // Initial route
    handleRoute();

    // Listen for hash changes
    window.addEventListener("hashchange", handleRoute);

    // Listen for window focus to refresh data when user switches back to app
    // This picks up changes made by CLI or other external tools
    window.addEventListener("focus", handleWindowFocus);

    // Tray and sleep actions navigate the single main window via events
    register(
      listen<string>("navigate", (event) => {
        window.location.hash = event.payload;
      })
    );

    register(
      listen("open-add-session", () => {
        pendingAddSession.set(true);
        window.location.hash = "#/sessions";
      })
    );

    // Any successful sleep action (tray or dialog) clears the pending prompt.
    register(
      listen("sleep-handled", () => {
        clearSleepPrompt();
      })
    );

    // Tray Sync opens the same in-app Sync with Jira dialog.
    register(
      listen("open-sync-dialog", () => {
        syncDialogOpen.set(true);
      })
    );

    return () => {
      destroyed = true;
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
      window.removeEventListener("hashchange", handleRoute);
      window.removeEventListener("focus", handleWindowFocus);
    };
  });
</script>

<div class={{ 'app-shell': true, macos: isMac }} data-theme={$theme}>
  <AppSidebar
    currentRoute={$currentRoute}
    collapsed={sidebarCollapsed}
    onToggleCollapsed={toggleSidebar}
  />

  <div class="app-main">
    <header class="unified-toolbar" data-tauri-drag-region>
      <div class="toolbar-leading">
        {#if sidebarCollapsed}
          <button
            type="button"
            class="toolbar-toggle"
            onclick={toggleSidebar}
            aria-label="Expand sidebar"
            aria-expanded="false"
            aria-controls="app-sidebar"
            title="Expand sidebar"
          >
            <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
              <rect x="3" y="4" width="18" height="16" rx="2" />
              <line x1="9" y1="4" x2="9" y2="20" />
            </svg>
          </button>
        {/if}
        {#if $currentRoute === "/sessions"}
          <div class="session-toolbar-controls">
            <input
              class="input toolbar-search"
              type="search"
              placeholder="Search sessions"
              aria-label="Search sessions"
              value={$sessionSearchQuery}
              oninput={(event) => {
                sessionSearchQuery.set((event.currentTarget as HTMLInputElement).value);
              }}
            />
            <SessionFilterDropdown />
          </div>
        {/if}
        {#if $currentRoute === "/week"}
          <div class="week-toolbar" role="group" aria-label="Week navigation">
            <div class="toolbar-button-group" role="group" aria-label="Week controls">
              <button
                type="button"
                class="toolbar-group-button"
                onclick={() => shiftWeek(-7)}
                aria-label="Previous week"
                title="Previous week"
              >
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                  <polyline points="15 18 9 12 15 6" />
                </svg>
              </button>
              <button
                type="button"
                class="toolbar-group-button"
                onclick={goToToday}
                title="Go to this week"
              >
                Today
              </button>
              <button
                type="button"
                class="toolbar-group-button"
                onclick={() => shiftWeek(7)}
                aria-label="Next week"
                title="Next week"
              >
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
                  <polyline points="9 18 15 12 9 6" />
                </svg>
              </button>
            </div>
          </div>
        {/if}
      </div>
      <h1 class="toolbar-title" data-tauri-drag-region>
        {$currentRoute === "/week" ? $weekTitle : ROUTE_TITLES[$currentRoute]}
      </h1>
      <div class="toolbar-actions">
        <!-- Persistent compact timer in the title bar. -->
        <TimerBar variant="compact" />
        <button
          type="button"
          class="toolbar-icon-button"
          onclick={openAddSession}
          aria-label="Add session"
          title="Add session"
        >
          <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <line x1="12" y1="8" x2="12" y2="16" />
            <line x1="8" y1="12" x2="16" y2="12" />
          </svg>
        </button>
        <SyncStatusChip />
      </div>
    </header>

    <WhatsNewCard />

    <main class="app-content">
      <div class="view-pane" hidden={$currentRoute !== "/sessions"}>
        <SessionsView visible={$currentRoute === "/sessions"} />
      </div>
      <div class="view-pane" hidden={$currentRoute !== "/week"}>
        <WeekView visible={$currentRoute === "/week"} />
      </div>
      <div class="view-pane" hidden={$currentRoute !== "/settings"}>
        <SettingsView />
      </div>
    </main>
  </div>
</div>

<SleepDialog />
<SyncDialog />
<ToastStack />

<style>
  :global(html),
  :global(body),
  :global(#app) {
    height: 100%;
  }

  :global(body) {
    margin: 0;
    padding: 0;
    overflow: hidden;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto,
      Helvetica, Arial, sans-serif;
    background-color: var(--bg-secondary);
    color: var(--text-primary);
    font-size: 14px;
  }

  .app-shell {
    display: flex;
    flex-direction: row;
    width: 100%;
    height: 100vh;
    overflow: hidden;
    background: var(--bg-secondary);
    color: var(--text-primary);
  }

  .app-shell.macos {
    --sidebar-collapsed-width: 88px;
  }

  /* Unified macOS-style window toolbar: traffic lights, sidebar toggle,
     centered section title, persistent timer and sync status all share one
     draggable bar with the webview extending underneath the titlebar. */
  .unified-toolbar {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: var(--space-3);
    height: 52px;
    flex-shrink: 0;
    padding: 0 var(--space-3);
    background: var(--surface-muted);
    border-bottom: 1px solid var(--border);
    user-select: none;
    box-sizing: border-box;
  }


  .toolbar-leading {
    display: flex;
    align-items: center;
    justify-self: start;
    gap: var(--space-2);
    min-width: 0;
  }

  .toolbar-toggle {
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

  .toolbar-toggle:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .toolbar-toggle:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .session-toolbar-controls {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .toolbar-search {
    flex: 0 1 170px;
    width: 170px;
    min-width: 100px;
    height: 32px;
    min-height: 32px;
    padding: 0 var(--space-2);
    font-size: var(--text-xs);
  }

  .toolbar-title {
    margin: 0;
    justify-self: center;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .week-toolbar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }

  .toolbar-button-group {
    display: inline-flex;
    align-items: center;
    height: 32px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
    overflow: hidden;
    flex-shrink: 0;
  }

  .toolbar-group-button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-width: 32px;
    height: 100%;
    padding: 0 var(--space-2);
    border: none;
    border-right: 1px solid var(--border);
    border-radius: 0;
    background: transparent;
    color: var(--text-muted);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 600;
    cursor: pointer;
  }

  .toolbar-group-button:last-child {
    border-right: none;
  }

  .toolbar-group-button:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .toolbar-group-button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .toolbar-actions {
    display: flex;
    align-items: center;
    justify-self: end;
    gap: var(--space-2);
    min-width: 0;
  }


  .app-main {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }

  .app-content {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }

  .view-pane {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-width: 0;
    min-height: 0;
  }

  .view-pane[hidden] {
    display: none;
  }

  :global(button) {
    padding: 8px 16px;
    border: 1px solid var(--border-color);
    border-radius: 6px;
    background: var(--bg-primary);
    color: var(--text-primary);
    cursor: pointer;
    font-size: 13px;
    font-weight: 500;
    transition: all 0.15s;
  }

  :global(button:hover) {
    background: var(--hover-bg);
    border-color: var(--text-secondary);
  }

  :global(button:active) {
    transform: scale(0.98);
  }

  :global(button:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
  }
</style>

<script lang="ts">
  import { onMount } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { api } from '../lib/api';
  import { syncDialogOpen } from '../lib/dialogs';
  import { formatSyncStatus } from '../lib/syncStatus';
  import type { SyncStatus } from '../lib/types';

  let status = $state<SyncStatus | null>(null);
  let loadError = $state<string | null>(null);
  let configured = $state(true);
  let now = $state(new Date());

  function errorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  function isSyncStatus(value: unknown): value is SyncStatus {
    if (typeof value !== 'object' || value === null) {
      return false;
    }
    const record = value as Record<string, unknown>;
    return (
      typeof record.draft_count === 'number' &&
      typeof record.hidden_count === 'number' &&
      typeof record.syncing === 'boolean'
    );
  }

  async function loadStatus() {
    const [statusResult, configResult] = await Promise.allSettled([
      api.getSyncStatus(),
      api.getJiraConfig(),
    ]);
    if (statusResult.status === 'fulfilled') {
      status = statusResult.value;
      loadError = null;
    } else {
      loadError = errorMessage(statusResult.reason);
    }
    if (configResult.status === 'fulfilled') {
      configured = configResult.value !== null;
    }
  }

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
        .catch((error) => console.error('Failed to listen for event:', error));
    };

    void loadStatus();

    register(listen('sync-status-changed', () => void loadStatus()));
    register(
      listen<SyncStatus>('sync-status', (event) => {
        if (isSyncStatus(event.payload)) {
          status = event.payload;
          loadError = null;
        } else {
          void loadStatus();
        }
      })
    );
    register(listen('refresh-data', () => void loadStatus()));
    register(listen('session-updated', () => void loadStatus()));

    const ticker = setInterval(() => {
      now = new Date();
    }, 60_000);

    return () => {
      destroyed = true;
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
      clearInterval(ticker);
    };
  });

  const formatted = $derived.by(() => {
    if (loadError) {
      return {
        label: 'Sync status unavailable',
        tone: 'error' as const,
        detail: loadError,
      };
    }
    if (!status) {
      return {
        label: 'Checking sync status…',
        tone: 'busy' as const,
        detail: 'Loading sync status.',
      };
    }
    return formatSyncStatus(status, now);
  });

  const hiddenDetail = $derived(
    status && status.hidden_count > 0
      ? `${status.hidden_count} hidden locally (no longer in Jira).`
      : ''
  );

  const fullDetail = $derived(
    [
      formatted.detail,
      configured ? '' : "Jira isn't configured — sessions stay on this computer.",
      hiddenDetail,
    ]
      .filter(Boolean)
      .join(' ')
  );

  const accessibleLabel = $derived(`Sync status: ${formatted.label}. ${fullDetail}`);

  function openDialog() {
    syncDialogOpen.set(true);
  }
</script>

<button
  type="button"
  class="sync-chip toolbar-icon-button tone-{formatted.tone}"
  aria-label={accessibleLabel}
  title={fullDetail}
  aria-haspopup="dialog"
  onclick={openDialog}
>
  <svg class="sync-icon" width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
    <path d="M21.5 2v6h-6M2.5 22v-6h6" />
    <path d="M2 11.5a10 10 0 0 1 18.8-4.3M22 12.5a10 10 0 0 1-18.8 4.2" />
  </svg>
  <span class="chip-dot" aria-hidden="true"></span>
</button>

<style>
  .sync-chip {
    position: relative;
    color: var(--text-muted);
  }

  .sync-icon {
    flex-shrink: 0;
  }

  .chip-dot {
    position: absolute;
    top: 4px;
    right: 4px;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-faint);
    border: 1.5px solid var(--surface-muted);
    box-sizing: content-box;
  }

  .tone-ok .chip-dot {
    background: var(--success);
  }

  .tone-warn .chip-dot {
    background: var(--warning);
  }

  .tone-error .chip-dot {
    background: var(--danger);
  }

  .tone-busy .chip-dot {
    background: var(--accent);
    animation: chip-pulse 1.2s ease-in-out infinite;
  }

  @keyframes chip-pulse {
    0%,
    100% {
      opacity: 0.45;
    }
    50% {
      opacity: 1;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .tone-busy .chip-dot {
      animation: none;
    }
  }
</style>

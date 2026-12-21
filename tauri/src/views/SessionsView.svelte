<script lang="ts">
  import { createBubbler, stopPropagation } from 'svelte/legacy';

  const bubble = createBubbler();
  import { onMount } from 'svelte';
  import { api } from '../lib/api';
  import { preferences } from '../lib/stores';
  import type { TaskSession, PotentialMatch, RefreshResult, PushResult, DraftSkip, DraftSkipReason, LinkDiff } from '../lib/types';
  import IssueSelector from '../components/IssueSelector.svelte';
  import PotentialMatchLinkDialog from '../components/PotentialMatchLinkDialog.svelte';
  import { emit, listen } from '@tauri-apps/api/event';

  let sessions: TaskSession[] = $state([]);
  let activeTimer: TaskSession | null = null;
  let loading = $state(true);  // Initial load (shows loading message)
  let refreshing = $state(false);  // Background refresh (shows spinner in footer)
  let error: string | null = $state(null);
  let actionError: string | null = $state(null);
  let actionWarning: string | null = $state(null);

  // Sync status
  let syncing = $state(false);
  let syncResult: { success: boolean; error?: string; message?: string } | null = $state(null);
  let syncResultTimeout: ReturnType<typeof setTimeout> | null = null;
  let syncError: string | null = $state(null);
  let selectedIds = $state(new Set<string>());
  let editingIssueKey: string | null = null;
  let showIssueSelector = $state(false);
  let currentEditingSessionId: string | null = null;

  // Sync panel state (mirror/draft model)
  const SYNC_RANGES: { days: number | null; label: string; short: string }[] = [
    { days: 30, label: '30 days', short: '30d' },
    { days: 90, label: '90 days', short: '90d' },
    { days: 180, label: '6 months', short: '6m' },
    { days: 365, label: '1 year', short: '1y' },
    { days: null, label: 'All time', short: 'All' },
  ];
  let showSyncPanel = $state(false);
  let showSyncOptions = $state(false);
  let syncRangeIndex = $state(0); // default: last 30 days
  let alsoUploadDrafts = $state(false);
  let syncPhase: 'idle' | 'download' | 'upload' = 'idle';
  let refreshResult: RefreshResult | null = $state(null);
  let pushResult: PushResult | null = $state(null);
  let refreshError: string | null = $state(null);
  let pushError: string | null = $state(null);
  let linkingId: string | null = $state(null); // local_id being linked
  let linkError: string | null = $state(null);
  let confirmLink: { match: PotentialMatch; diffs: LinkDiff[] } | null = $state(null);

  // Hidden sessions state
  let showHidden = $state(false);
  let hiddenSessions: TaskSession[] = $state([]);
  let loadingHidden = $state(false);
  let hiddenError: string | null = $state(null);
  let restoringId: string | null = $state(null);

  // Inline editing state
  let editingCell: { sessionId: string; field: string } | null = $state(null);
  let editingValue = $state('');
  let editingDate = $state('');
  let editingTime = $state('');
  let editingOriginalDate = '';
  let editingOriginalTime = '';

  // Week grouping state
  let expandedWeeks = $state(new Set<string>());

  interface WeekGroup {
    weekKey: string;
    weekLabel: string;
    sessions: TaskSession[];
    totalDuration: number;
  }

  // Add/Edit modal state
  let showEditModal = $state(false);
  let editingSession: TaskSession | null = $state(null);
  let editError: string | null = $state(null);
  let editForm = $state({
    startDate: '',
    startTime: '',
    endDate: '',
    endTime: '',
    issueKey: '',
    comment: ''
  });
  let editOriginal = {
    startDate: '',
    startTime: '',
    endDate: '',
    endTime: ''
  };

  // Delete confirmation modal state
  let showDeleteConfirmation = $state(false);
  let sessionsToDelete: string[] = $state([]);
  let deleteStep: 'choice' | 'confirm-jira' = $state('choice');
  let deleteError: string | null = $state(null);
  let deleting = $state(false);

  // Get time format preference from store
  let use24Hour = $state(false);
  preferences.subscribe(prefs => {
    use24Hour = prefs.use24HourFormat;
  });

  // Generate a consistent color for an issue key or time code
  function getTagColor(tag: string): { bg: string; text: string; shadow: string } {
    // Use a better hash function (DJB2) for better distribution
    let hash = 5381;
    for (let i = 0; i < tag.length; i++) {
      hash = ((hash << 5) + hash) + tag.charCodeAt(i); // hash * 33 + c
    }

    // Curated color palette (hues that look good together)
    // Using colors inspired by macOS system colors
    const colorPalette = [
      { hue: 211, name: 'Blue' },      // System blue
      { hue: 154, name: 'Green' },     // System green
      { hue: 349, name: 'Red' },       // System red
      { hue: 40, name: 'Orange' },     // System orange
      { hue: 281, name: 'Purple' },    // System purple
      { hue: 186, name: 'Teal' },      // Teal
      { hue: 320, name: 'Pink' },      // Pink
      { hue: 26, name: 'Brown' },      // Brown
      { hue: 200, name: 'Cyan' },      // Cyan
      { hue: 95, name: 'Lime' },       // Lime
      { hue: 265, name: 'Indigo' },    // Indigo
      { hue: 15, name: 'Coral' }       // Coral
    ];

    // Select a color from the palette based on hash
    const colorIndex = Math.abs(hash) % colorPalette.length;
    const hue = colorPalette[colorIndex].hue;

    // Use different saturation/lightness for light/dark mode
    const isDark = window.matchMedia('(prefers-color-scheme: dark)').matches;

    if (isDark) {
      return {
        bg: `hsl(${hue}, 45%, 25%)`,
        text: `hsl(${hue}, 65%, 80%)`,
        shadow: `hsla(${hue}, 45%, 15%, 0.4)`
      };
    } else {
      return {
        bg: `hsl(${hue}, 50%, 92%)`,
        text: `hsl(${hue}, 70%, 40%)`,
        shadow: `hsla(${hue}, 50%, 70%, 0.15)`
      };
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

    // Listen for refresh and session-updated events
    register(listen('refresh-data', () => {
      loadSessions();
    }));

    register(listen('session-updated', () => {
      console.log('SessionsView received session-updated event');
      loadSessions(true); // Preserve expanded weeks when reloading from external updates
    }));

    register(listen('timer-started', () => {
      console.log('SessionsView received timer-started event');
      loadSessions(true); // Preserve expanded weeks when timer starts
    }));

    // Listen for sync events
    // Open add-session modal when backend requests it (e.g. after "Worked on Something Else" sleep response)
    register(listen('open-add-session', () => {
      openAddModal();
    }));

    register(listen('sync-started', () => {
      console.log('Sync started');
      syncing = true;
      syncResult = null;
      syncError = null;
      // Clear any previous timeout
      if (syncResultTimeout) {
        clearTimeout(syncResultTimeout);
        syncResultTimeout = null;
      }
    }));

    register(listen<{
      success: boolean;
      added?: number;
      updated?: number;
      hidden_remote_removed?: number;
      fetch_errors?: string[];
      error?: string;
    }>('sync-completed', (event) => {
      console.log('Sync completed:', event.payload);
      syncing = false;

      const data = event.payload;
      const fetchErrors = data.fetch_errors ?? [];
      if (data.success) {
        const added = data.added ?? 0;
        const updated = data.updated ?? 0;
        const hidden = data.hidden_remote_removed ?? 0;
        const parts: string[] = [];
        if (added > 0) parts.push(`${added} added`);
        if (updated > 0) parts.push(`${updated} updated`);
        if (hidden > 0) parts.push(`${hidden} hidden (no longer in Jira)`);
        const summary = parts.length > 0 ? `Refreshed from Jira: ${parts.join(', ')}` : 'Everything is in sync';

        if (fetchErrors.length > 0) {
          // The tray refresh reports success even with per-issue fetch errors.
          syncError = fetchErrors.join('\n');
          syncResult = {
            success: false,
            error: `${summary} — ${fetchErrors.length} fetch error(s)`
          };
        } else {
          syncError = null;
          syncResult = { success: true, message: summary };
        }
      } else {
        const message = data.error || 'Refresh failed';
        syncError = message;
        syncResult = { success: false, error: message };
      }

      // Auto-hide success messages after 5 seconds, keep errors visible
      if (syncResult.success) {
        syncResultTimeout = setTimeout(() => {
          syncResult = null;
        }, 5000);
      }

      // Reload sessions after sync
      loadSessions(true);
      if (showHidden) loadHiddenSessions();
    }));

    void loadSessions();

    return () => {
      destroyed = true;
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
      if (syncResultTimeout) {
        clearTimeout(syncResultTimeout);
        syncResultTimeout = null;
      }
    };
  });

  // Helper to compare sessions for changes
  function sessionsChanged(oldSessions: TaskSession[], newSessions: TaskSession[]): boolean {
    if (oldSessions.length !== newSessions.length) return true;
    for (let i = 0; i < oldSessions.length; i++) {
      const o = oldSessions[i];
      const n = newSessions[i];
      if (o.id !== n.id ||
          o.start_date !== n.start_date ||
          o.end_date !== n.end_date ||
          o.issue_key !== n.issue_key ||
          o.comment !== n.comment ||
          o.synced_to_tracker !== n.synced_to_tracker ||
          o.tracker_worklog_id !== n.tracker_worklog_id) {
        return true;
      }
    }
    return false;
  }

  async function loadSessions(preserveExpandedWeeks = false) {
    const isInitialLoad = sessions.length === 0;

    try {
      // For initial load, show loading message. For refresh, show spinner in footer.
      if (isInitialLoad) {
        loading = true;
      } else {
        refreshing = true;
      }
      error = null;

      // Preserve the current expanded weeks state if requested
      const previousExpandedWeeks = preserveExpandedWeeks ? new Set(expandedWeeks) : null;

      const newSessions = await api.getAllSessions();
      const newActiveTimer = await api.getActiveTimer();

      // Only update if data actually changed
      if (sessionsChanged(sessions, newSessions)) {
        console.log('Sessions changed, updating view');
        sessions = newSessions;
      } else {
        console.log('Sessions unchanged, skipping re-render');
      }

      // Always update active timer (lightweight)
      activeTimer = newActiveTimer;

      // Restore expanded weeks or auto-expand only the most recent week
      if (previousExpandedWeeks && previousExpandedWeeks.size > 0) {
        expandedWeeks = previousExpandedWeeks;
      } else if (sessions.length > 0 && expandedWeeks.size === 0) {
        const weeks = groupSessionsByWeek(sessions);
        if (weeks.length > 0) {
          expandedWeeks = new Set([weeks[0].weekKey]);
        }
      }
    } catch (e) {
      error = e instanceof Error ? e.message : String(e);
      console.error('Error loading sessions:', e);
    } finally {
      loading = false;
      refreshing = false;
    }
  }

  function getWeekStart(date: Date): Date {
    const d = new Date(date);
    const day = d.getDay();
    const diff = d.getDate() - day + (day === 0 ? -6 : 1); // Adjust when day is Sunday
    d.setDate(diff);
    d.setHours(0, 0, 0, 0);
    return d;
  }

  function formatWeekLabel(weekStart: Date): string {
    const weekEnd = new Date(weekStart);
    weekEnd.setDate(weekEnd.getDate() + 6);

    const startStr = weekStart.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    const endStr = weekEnd.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });

    // Get week number
    const oneJan = new Date(weekStart.getFullYear(), 0, 1);
    const numberOfDays = Math.floor((weekStart.getTime() - oneJan.getTime()) / (24 * 60 * 60 * 1000));
    const weekNumber = Math.ceil((numberOfDays + oneJan.getDay() + 1) / 7);

    return `Week ${weekNumber} (${startStr} - ${endStr})`;
  }

  function groupSessionsByWeek(sessions: TaskSession[]): WeekGroup[] {
    const weeks = new Map<string, WeekGroup>();

    sessions.forEach(session => {
      const startDate = new Date(session.start_date);
      const weekStart = getWeekStart(startDate);
      const weekKey = weekStart.toISOString().split('T')[0];

      if (!weeks.has(weekKey)) {
        weeks.set(weekKey, {
          weekKey,
          weekLabel: formatWeekLabel(weekStart),
          sessions: [],
          totalDuration: 0
        });
      }

      const week = weeks.get(weekKey)!;
      week.sessions.push(session);

      // Calculate duration
      const start = new Date(session.start_date);
      const end = session.end_date ? new Date(session.end_date) : new Date();
      const duration = (end.getTime() - start.getTime()) / (1000 * 60 * 60); // hours
      week.totalDuration += duration;
    });

    // Sort weeks by date (most recent first)
    return Array.from(weeks.values()).sort((a, b) => b.weekKey.localeCompare(a.weekKey));
  }

  function toggleWeek(weekKey: string) {
    const next = new Set(expandedWeeks);
    if (next.has(weekKey)) {
      next.delete(weekKey);
    } else {
      next.add(weekKey);
    }
    expandedWeeks = next;
  }

  function formatHours(hours: number): string {
    const h = Math.floor(hours);
    const m = Math.round((hours - h) * 60);
    return `${h}h ${m}m`;
  }

  function errorMessage(e: unknown): string {
    return e instanceof Error ? e.message : String(e);
  }

  function formatLocalDate(dt: Date): string {
    const year = dt.getFullYear();
    const month = String(dt.getMonth() + 1).padStart(2, '0');
    const day = String(dt.getDate()).padStart(2, '0');
    return `${year}-${month}-${day}`;
  }

  function parseFormDateTime(dateStr: string, timeStr: string): string {
    const datetime = new Date(`${dateStr}T${timeStr}`);
    if (Number.isNaN(datetime.getTime())) {
      throw new Error('Invalid date or time');
    }
    return datetime.toISOString();
  }

  function startEditingCell(sessionId: string, field: string, currentValue: string) {
    editingCell = { sessionId, field };

    if (field === 'start_date' || field === 'end_date') {
      // Split datetime into date and time for editing
      const dt = new Date(currentValue);
      editingDate = formatLocalDate(dt);
      // Always use 24-hour format for editing: HH:MM
      const hours = dt.getHours().toString().padStart(2, '0');
      const minutes = dt.getMinutes().toString().padStart(2, '0');
      editingTime = `${hours}:${minutes}`;
      editingOriginalDate = editingDate;
      editingOriginalTime = editingTime;
      editingValue = '';
    } else {
      editingValue = currentValue;
      editingDate = '';
      editingTime = '';
      editingOriginalDate = '';
      editingOriginalTime = '';
    }
  }

  function cancelEditingCell() {
    editingCell = null;
    editingValue = '';
    editingDate = '';
    editingTime = '';
    editingOriginalDate = '';
    editingOriginalTime = '';
  }

  async function saveCell(sessionId: string, field: string) {
    try {
      const session = sessions.find(s => s.id === sessionId);
      if (!session) return;

      let startDate = session.start_date;
      let endDate = session.end_date;
      let comment = session.comment;

      if (field === 'start_date' || field === 'end_date') {
        const valueChanged = editingDate !== editingOriginalDate || editingTime !== editingOriginalTime;
        if (valueChanged) {
          // Combine date and time
          const datetime = parseFormDateTime(editingDate, editingTime);
          if (field === 'start_date') {
            startDate = datetime;
          } else {
            endDate = datetime;
          }
        }
      } else if (field === 'comment') {
        comment = editingValue;
      }

      const warnings = await api.updateSession(
        sessionId,
        startDate,
        endDate,
        session.issue_key || null,
        comment || null
      );

      // Emit event to refresh other views
      console.log('SessionsView (saveCell) emitting session-updated event for', sessionId);
      await emit('session-updated', { sessionId });

      actionError = null;
      syncError = null;
      actionWarning = warnings.length > 0 ? warnings.join('\n') : null;
      await loadSessions(true);
      cancelEditingCell();

      // Scroll to the updated session
      setTimeout(() => scrollToSession(sessionId), 100);
    } catch (e) {
      console.error('Failed to update session:', e);
      actionWarning = null;
      actionError = `Failed to update session: ${errorMessage(e)}`;
      // Drop the edit and reload so the previous values are shown again
      cancelEditingCell();
      await loadSessions(true);
    }
  }

  function handleCellKeyDown(e: KeyboardEvent, sessionId: string, field: string) {
    if (e.key === 'Enter') {
      e.preventDefault();
      saveCell(sessionId, field);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      cancelEditingCell();
    }
  }

  function toggleSelection(id: string) {
    console.log('toggleSelection called for id:', id);
    const next = new Set(selectedIds);
    if (next.has(id)) {
      next.delete(id);
      console.log('Deselected, new size:', next.size);
    } else {
      next.add(id);
      console.log('Selected, new size:', next.size);
    }
    selectedIds = next;
  }

  function formatDate(dateStr: string | null): string {
    if (!dateStr) return '';
    const date = new Date(dateStr);
    // Use system locale (undefined) to respect user's regional settings
    return new Intl.DateTimeFormat(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      hour12: !use24Hour, // Use preference from store
    }).format(date);
  }

  function formatDuration(startDate: string, endDate: string | null): string {
    const start = new Date(startDate);
    const end = endDate ? new Date(endDate) : new Date();
    const diff = end.getTime() - start.getTime();
    const hours = Math.floor(diff / 3600000);
    const minutes = Math.floor((diff % 3600000) / 60000);
    const seconds = Math.floor((diff % 60000) / 1000);
    return `${String(hours).padStart(2, '0')}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
  }

  function scrollToSession(sessionId: string) {
    const element = document.querySelector(`tr[data-session-id="${sessionId}"]`);
    if (element) {
      element.scrollIntoView({ behavior: 'smooth', block: 'center' });
      // Add a brief highlight effect
      element.classList.add('highlight-flash');
      setTimeout(() => element.classList.remove('highlight-flash'), 1500);
    }
  }

  function handleDelete() {
    console.log('handleDelete called, selectedIds:', Array.from(selectedIds));

    if (selectedIds.size === 0) {
      console.log('No sessions selected, returning');
      return;
    }

    // Show custom confirmation modal
    sessionsToDelete = Array.from(selectedIds);
    deleteStep = 'choice';
    deleteError = null;
    showDeleteConfirmation = true;
  }

  function cancelDelete() {
    if (deleting) return;
    console.log('Delete cancelled');
    showDeleteConfirmation = false;
    sessionsToDelete = [];
    deleteStep = 'choice';
    deleteError = null;
  }

  function getSessionsToDelete(allSessions: TaskSession[]): TaskSession[] {
    return allSessions.filter(s => sessionsToDelete.includes(s.id));
  }

  function getMirrorsToDelete(allSessions: TaskSession[]): TaskSession[] {
    return getSessionsToDelete(allSessions).filter(s => !!s.tracker_worklog_id);
  }

  function getDraftsToDelete(allSessions: TaskSession[]): TaskSession[] {
    return getSessionsToDelete(allSessions).filter(s => !s.tracker_worklog_id);
  }

  function nearestRemainingSessionId(): string | null {
    if (sessionsToDelete.length === 0) return null;
    const firstDeletedId = sessionsToDelete[0];
    const sessionIndex = sessions.findIndex(s => s.id === firstDeletedId);
    if (sessionIndex >= 0) {
      if (sessionIndex + 1 < sessions.length && !sessionsToDelete.includes(sessions[sessionIndex + 1].id)) {
        return sessions[sessionIndex + 1].id;
      }
      if (sessionIndex - 1 >= 0 && !sessionsToDelete.includes(sessions[sessionIndex - 1].id)) {
        return sessions[sessionIndex - 1].id;
      }
    }
    return null;
  }

  async function deleteSessionsWithScope(ids: string[], scope: 'local' | 'jira'): Promise<string[]> {
    const errors: string[] = [];
    for (const id of ids) {
      try {
        await api.deleteSession(id, scope);
      } catch (e) {
        errors.push(`${id}: ${errorMessage(e)}`);
      }
    }
    return errors;
  }

  async function refreshAfterDelete(): Promise<void> {
    await loadSessions(true);
    if (showHidden) await loadHiddenSessions();
  }

  async function finishDelete(nearestSessionId: string | null): Promise<void> {
    showDeleteConfirmation = false;
    sessionsToDelete = [];
    deleteStep = 'choice';
    deleteError = null;
    selectedIds = new Set();
    actionError = null;
    actionWarning = null;
    syncError = null;
    await emit('session-updated', { sessionId: null });
    await refreshAfterDelete();
    if (nearestSessionId) {
      setTimeout(() => scrollToSession(nearestSessionId), 100);
    }
  }

  async function handleDeleteFailure(errors: string[]): Promise<void> {
    deleteError = errors.join('\n');
    await refreshAfterDelete();
    // Keep only still-existing sessions in the dialog
    const remainingIds = new Set(sessions.map(s => s.id));
    sessionsToDelete = sessionsToDelete.filter(id => remainingIds.has(id));
    selectedIds = new Set(Array.from(selectedIds).filter(id => remainingIds.has(id)));
    if (sessionsToDelete.length === 0) {
      showDeleteConfirmation = false;
      deleteStep = 'choice';
    }
  }

  async function confirmLocalDelete() {
    if (deleting) return;
    deleting = true;
    deleteError = null;
    try {
      const nearestSessionId = nearestRemainingSessionId();
      const ids = [...sessionsToDelete];
      const errors = await deleteSessionsWithScope(ids, 'local');
      if (errors.length > 0) {
        await handleDeleteFailure(errors);
        return;
      }
      await finishDelete(nearestSessionId);
    } finally {
      deleting = false;
    }
  }

  async function confirmJiraDelete() {
    if (deleting) return;
    deleting = true;
    deleteError = null;
    try {
      const nearestSessionId = nearestRemainingSessionId();
      const selected = getSessionsToDelete(sessions);
      const mirrorIds = selected.filter(s => !!s.tracker_worklog_id).map(s => s.id);
      const draftIds = selected.filter(s => !s.tracker_worklog_id).map(s => s.id);
      const errors: string[] = [];
      errors.push(...await deleteSessionsWithScope(mirrorIds, 'jira'));
      if (draftIds.length > 0) {
        errors.push(...await deleteSessionsWithScope(draftIds, 'local'));
      }
      if (errors.length > 0) {
        await handleDeleteFailure(errors);
        return;
      }
      await finishDelete(nearestSessionId);
    } finally {
      deleting = false;
    }
  }

  function startEditingIssueKey(sessionId: string) {
    currentEditingSessionId = sessionId;
    showIssueSelector = true;
  }

  // Issue selector for the add/edit modal
  let showModalIssueSelector = $state(false);

  function handleModalIssueSelect(issueKey: string | null) {
    editForm.issueKey = issueKey || '';
    showModalIssueSelector = false;
  }

  function handleModalIssueCancel() {
    showModalIssueSelector = false;
  }

  async function handleIssueSelect(issueKey: string | null) {
    if (!currentEditingSessionId) return;
    const sessionId = currentEditingSessionId;

    try {
      let warnings: string[] = [];
      if (issueKey) {
        warnings = await api.assignIssueToSession(sessionId, issueKey);
      } else {
        // Remove issue assignment
        const session = sessions.find(s => s.id === sessionId);
        if (session) {
          warnings = await api.updateSession(
            sessionId,
            session.start_date,
            session.end_date,
            null,
            session.comment || null
          );
        }
      }

      showIssueSelector = false;
      currentEditingSessionId = null;

      // Emit event to refresh other views
      console.log('SessionsView (handleIssueSelect) emitting session-updated event for', sessionId);
      actionError = null;
      syncError = null;
      actionWarning = warnings.length > 0 ? warnings.join('\n') : null;
      await emit('session-updated', { sessionId });

      await loadSessions(true);

      // Scroll to the updated session
      setTimeout(() => scrollToSession(sessionId), 100);
    } catch (e) {
      console.error('Failed to update issue key:', e);
      actionWarning = null;
      actionError = `Error updating issue key: ${errorMessage(e)}`;
      showIssueSelector = false;
      currentEditingSessionId = null;
      await loadSessions(true);
    }
  }

  function handleIssueCancel() {
    showIssueSelector = false;
    currentEditingSessionId = null;
  }

  function openAddModal() {
    editingSession = null;
    editError = null;
    const now = new Date();
    const today = formatLocalDate(now);
    const time = now.toTimeString().slice(0, 5);
    editForm = {
      startDate: today,
      startTime: time,
      endDate: today,
      endTime: time,
      issueKey: '',
      comment: ''
    };
    showEditModal = true;
  }

  function openEditModal() {
    if (selectedIds.size !== 1) return;
    const sessionId = Array.from(selectedIds)[0];
    const session = sessions.find(s => s.id === sessionId);
    if (!session) return;

    editingSession = session;
    editError = null;
    const start = new Date(session.start_date);
    const end = session.end_date ? new Date(session.end_date) : new Date();

    const startDate = formatLocalDate(start);
    const startTime = start.toTimeString().slice(0, 5);
    const endDate = formatLocalDate(end);
    const endTime = end.toTimeString().slice(0, 5);

    editForm = {
      startDate,
      startTime,
      endDate,
      endTime,
      issueKey: session.issue_key || '',
      comment: session.comment || ''
    };
    editOriginal = { startDate, startTime, endDate, endTime };
    showEditModal = true;
  }

  function closeEditModal() {
    showEditModal = false;
    editingSession = null;
    editError = null;
  }

  async function saveSession() {
    editError = null;
    try {
      let startDateTime: string;
      let endDateTime: string | null;
      let warnings: string[] = [];

      if (editingSession) {
        // Preserve exact original timestamps when the time inputs were not changed
        const startChanged = editForm.startDate !== editOriginal.startDate || editForm.startTime !== editOriginal.startTime;
        const endChanged = editForm.endDate !== editOriginal.endDate || editForm.endTime !== editOriginal.endTime;
        startDateTime = startChanged
          ? parseFormDateTime(editForm.startDate, editForm.startTime)
          : editingSession.start_date;
        endDateTime = endChanged
          ? (editForm.endDate && editForm.endTime
              ? parseFormDateTime(editForm.endDate, editForm.endTime)
              : null)
          : editingSession.end_date;

        // Update existing session (mirrors write through to Jira)
        warnings = await api.updateSession(
          editingSession.id,
          startDateTime,
          endDateTime,
          editForm.issueKey || null,
          editForm.comment || null
        );
        await emit('session-updated', { sessionId: editingSession.id });
      } else {
        // Add new session
        startDateTime = parseFormDateTime(editForm.startDate, editForm.startTime);
        endDateTime = editForm.endDate && editForm.endTime
          ? parseFormDateTime(editForm.endDate, editForm.endTime)
          : null;
        await api.addSession(
          startDateTime,
          endDateTime,
          editForm.issueKey || null,
          editForm.comment || null
        );
      }

      closeEditModal();
      actionError = null;
      syncError = null;
      actionWarning = warnings.length > 0 ? warnings.join('\n') : null;
      await loadSessions();
    } catch (e) {
      editError = `Error saving session: ${errorMessage(e)}`;
      // Reload so the modal/form does not hide the previous stored values
      await loadSessions(true);
    }
  }

  // ============== Sync Panel (mirror/draft model) ==============

  function openSyncPanel() {
    showSyncPanel = true;
    linkError = null;
    confirmLink = null;
  }

  function closeSyncPanel() {
    showSyncPanel = false;
    showSyncOptions = false;
    confirmLink = null;
    linkError = null;
  }

  function toggleSyncOptions() {
    if (syncing) return;
    showSyncOptions = !showSyncOptions;
  }

  async function refreshForRange(days: number | null): Promise<RefreshResult> {
    return days === null ? api.refreshAllFromJira() : api.refreshFromJira(days);
  }

  // Used after linking a draft so the linked mirror is refreshed with the
  // currently selected history range.
  async function runRefresh(days: number | null = null) {
    if (syncing) return;
    syncing = true;
    syncPhase = 'download';
    refreshError = null;
    refreshResult = null;
    pushError = null;
    pushResult = null;
    linkError = null;
    confirmLink = null;
    try {
      refreshResult = await refreshForRange(days);
      syncError = null;
      actionError = null;
      actionWarning = null;
      await emit('session-updated', { sessionId: null });
      await loadSessions(true);
      if (showHidden) await loadHiddenSessions();
    } catch (e) {
      refreshError = errorMessage(e);
    } finally {
      syncing = false;
      syncPhase = 'idle';
    }
  }

  async function runSyncFromOptions() {
    if (syncing) return;
    const range = SYNC_RANGES[syncRangeIndex];
    syncing = true;
    syncPhase = 'download';
    refreshError = null;
    refreshResult = null;
    pushError = null;
    pushResult = null;
    linkError = null;
    confirmLink = null;
    try {
      refreshResult = await refreshForRange(range.days);
      syncError = null;
      actionError = null;
      actionWarning = null;
      await emit('session-updated', { sessionId: null });
      await loadSessions(true);
      if (showHidden) await loadHiddenSessions();
      if (alsoUploadDrafts) {
        syncPhase = 'upload';
        pushResult = await api.pushDrafts([]);
        await emit('session-updated', { sessionId: null });
        await loadSessions(true);
      }
      showSyncOptions = false;
    } catch (e) {
      if (syncPhase === 'upload') {
        pushError = errorMessage(e);
      } else {
        refreshError = errorMessage(e);
      }
    } finally {
      syncing = false;
      syncPhase = 'idle';
    }
  }

  function getPotentialMatches(refresh: RefreshResult | null, push: PushResult | null): PotentialMatch[] {
    const seen = new Set<string>();
    const matches: PotentialMatch[] = [];
    for (const match of [...(refresh?.potential_matches ?? []), ...(push?.potential_matches ?? [])]) {
      if (!seen.has(match.local_id)) {
        seen.add(match.local_id);
        matches.push(match);
      }
    }
    return matches;
  }

  function removePotentialMatch(localId: string) {
    if (refreshResult) {
      refreshResult = {
        ...refreshResult,
        potential_matches: refreshResult.potential_matches.filter(m => m.local_id !== localId)
      };
    }
    if (pushResult) {
      pushResult = {
        ...pushResult,
        potential_matches: pushResult.potential_matches.filter(m => m.local_id !== localId),
        skipped: pushResult.skipped.filter(s => s.local_id !== localId)
      };
    }
  }

  function localDurationSecs(session: TaskSession): number | null {
    if (!session.end_date) return null;
    const ms = new Date(session.end_date).getTime() - new Date(session.start_date).getTime();
    if (!Number.isFinite(ms)) return null;
    return Math.round(ms / 1000);
  }

  function computeLinkDiffs(match: PotentialMatch, local: TaskSession | undefined): LinkDiff[] {
    const diffs: LinkDiff[] = [];
    if (!local) {
      diffs.push({
        field: 'Draft',
        local: '(local draft not loaded)',
        remote: `${match.issue_key} · ${formatSyncDateTime(match.started_at)} · ${formatSyncDuration(match.duration_secs)}`
      });
      return diffs;
    }
    if ((local.issue_key || '') !== match.issue_key) {
      diffs.push({ field: 'Issue', local: local.issue_key || '(none)', remote: match.issue_key });
    }
    const localStartMs = new Date(local.start_date).getTime();
    const remoteStartMs = new Date(match.started_at).getTime();
    if (Number.isNaN(localStartMs) || localStartMs !== remoteStartMs) {
      diffs.push({
        field: 'Start',
        local: formatSyncDateTime(local.start_date),
        remote: formatSyncDateTime(match.started_at)
      });
    }
    const localDurationMs = local.end_date
      ? new Date(local.end_date).getTime() - new Date(local.start_date).getTime()
      : null;
    if (localDurationMs === null || !Number.isFinite(localDurationMs) || localDurationMs !== match.duration_secs * 1000) {
      const localDuration = localDurationSecs(local);
      diffs.push({
        field: 'Duration',
        local: localDuration === null ? '—' : formatSyncDuration(localDuration),
        remote: formatSyncDuration(match.duration_secs)
      });
    }
    const localComment = (local.comment ?? '').trim();
    const remoteComment = (match.comment ?? '').trim();
    if (localComment !== remoteComment) {
      diffs.push({
        field: 'Comment',
        local: localComment || '(no comment)',
        remote: remoteComment || '(no comment)'
      });
    }
    return diffs;
  }

  function requestLink(match: PotentialMatch) {
    if (linkingId !== null) return;
    const local = sessions.find(s => s.id === match.local_id);
    const diffs = computeLinkDiffs(match, local);
    linkError = null;
    if (diffs.length > 0) {
      confirmLink = { match, diffs };
      return;
    }
    void linkMatch(match);
  }

  async function linkMatch(match: PotentialMatch) {
    linkingId = match.local_id;
    linkError = null;
    try {
      await api.linkDraft(match.local_id, match.provider_worklog_id);
      confirmLink = null;
      removePotentialMatch(match.local_id);
      actionError = null;
      syncError = null;
      actionWarning = null;
      await emit('session-updated', { sessionId: match.local_id });
      // Refresh so the newly linked mirror matches Jira
      await runRefresh(SYNC_RANGES[syncRangeIndex].days);
      await loadSessions(true);
    } catch (e) {
      linkError = `Failed to link draft: ${errorMessage(e)}`;
    } finally {
      linkingId = null;
    }
  }

  function confirmLinkMatch() {
    if (confirmLink && linkingId === null) {
      void linkMatch(confirmLink.match);
    }
  }

  function cancelLinkMatch() {
    if (linkingId !== null) return;
    confirmLink = null;
    linkError = null;
  }

  function describeSkip(skip: DraftSkip, allSessions: TaskSession[]): string {
    const session = allSessions.find(s => s.id === skip.local_id);
    const label = session
      ? [session.issue_key || '(no issue)', formatSyncDateTime(session.start_date), session.comment || '']
          .filter(Boolean)
          .join(' · ')
      : `Draft ${skip.local_id}`;
    const reasons: Record<DraftSkipReason, string> = {
      Active: 'timer is still running',
      MissingIssueKey: 'no issue key assigned',
      InvalidDuration: 'invalid duration',
      PotentialMatch: 'possible duplicate in Jira — review below',
      FetchFailed: 'could not check Jira for duplicates',
      IssueNotFound: 'issue does not exist in Jira'
    };
    return `${label}: ${reasons[skip.reason] ?? skip.reason}`;
  }

  // ============== Hidden Sessions ==============

  async function loadHiddenSessions() {
    loadingHidden = true;
    hiddenError = null;
    try {
      hiddenSessions = await api.getHiddenSessions();
    } catch (e) {
      hiddenError = errorMessage(e);
    } finally {
      loadingHidden = false;
    }
  }

  async function toggleHidden() {
    showHidden = !showHidden;
    if (showHidden) {
      await loadHiddenSessions();
    }
  }

  async function restoreHiddenSession(id: string) {
    restoringId = id;
    hiddenError = null;
    try {
      await api.restoreSession(id);
      actionError = null;
      actionWarning = null;
      syncError = null;
      await emit('session-updated', { sessionId: id });
      await loadHiddenSessions();
      await loadSessions(true);
    } catch (e) {
      await loadHiddenSessions();
      await loadSessions(true);
      hiddenError = `Failed to restore session: ${errorMessage(e)}`;
    } finally {
      restoringId = null;
    }
  }

  function formatSyncDuration(seconds: number): string {
    if (!seconds) return '—';
    const h = Math.floor(seconds / 3600);
    const m = Math.floor((seconds % 3600) / 60);
    return h > 0 ? `${h}h ${m}m` : `${m}m`;
  }

  function formatSyncDateTime(dateStr: string): string {
    const d = new Date(dateStr);
    return d.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
  }
</script>

<div class="sessions-view">
  <div class="toolbar-container">
    <div class="drag-spacer" data-tauri-drag-region></div>
    <div class="button-group">
      <button class="btn btn-sm variant-filled icon-button" onclick={openAddModal} title="Add">
        <svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <line x1="12" y1="5" x2="12" y2="19"></line>
          <line x1="5" y1="12" x2="19" y2="12"></line>
        </svg>
      </button>
      <button
        class="btn btn-sm variant-filled-error icon-button"
        disabled={selectedIds.size === 0}
        onclick={handleDelete}
        title="Delete"
      >
        <svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <polyline points="3 6 5 6 21 6"></polyline>
          <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path>
        </svg>
      </button>
      <button
        class="btn btn-sm variant-filled icon-button sync-btn"
        onclick={openSyncPanel}
        disabled={syncing}
        title="Sync with Jira"
      >
        <svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M21.5 2v6h-6M2.5 22v-6h6M2 11.5a10 10 0 0 1 18.8-4.3M22 12.5a10 10 0 0 1-18.8 4.2"/>
        </svg>
      </button>
      <button
        class="btn btn-sm variant-filled icon-button"
        onclick={toggleHidden}
        title={showHidden ? 'Hide hidden sessions' : 'Show hidden sessions'}
        aria-pressed={showHidden}
      >
        <svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z"/>
          <circle cx="12" cy="12" r="3"/>
        </svg>
      </button>
    </div>
  </div>

  {#if syncError}
    <div class="sync-error-banner" role="alert">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="flex-shrink:0">
        <circle cx="12" cy="12" r="10"/>
        <line x1="12" y1="8" x2="12" y2="12"/>
        <line x1="12" y1="16" x2="12.01" y2="16"/>
      </svg>
      <span>Jira sync error: {syncError}</span>
      <a href="#/settings">Check settings</a>
      <button class="banner-dismiss" onclick={() => syncError = null} title="Dismiss">✕</button>
    </div>
  {/if}

  {#if actionError}
    <div class="sync-error-banner" role="alert">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="flex-shrink:0">
        <circle cx="12" cy="12" r="10"/>
        <line x1="12" y1="8" x2="12" y2="12"/>
        <line x1="12" y1="16" x2="12.01" y2="16"/>
      </svg>
      <span>{actionError}</span>
      <button class="banner-dismiss" onclick={() => actionError = null} title="Dismiss">✕</button>
    </div>
  {/if}

  {#if actionWarning}
    <div class="sync-warning-banner" role="alert">
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" style="flex-shrink:0">
        <path d="M10.29 3.86 1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/>
        <line x1="12" y1="9" x2="12" y2="13"/>
        <line x1="12" y1="17" x2="12.01" y2="17"/>
      </svg>
      <span>Warning: {actionWarning}</span>
      <button class="banner-dismiss" onclick={() => actionWarning = null} title="Dismiss">✕</button>
    </div>
  {/if}

  {#if showHidden}
    <div class="hidden-panel">
      <div class="hidden-panel-header">
        <span class="hidden-panel-title">Hidden sessions</span>
        <button class="banner-dismiss" onclick={() => showHidden = false} title="Close hidden sessions">✕</button>
      </div>
      {#if hiddenError}
        <div class="hidden-panel-error" role="alert">{hiddenError}</div>
      {/if}
      {#if loadingHidden}
        <div class="hidden-panel-status"><span class="spinner"></span> Loading hidden sessions…</div>
      {:else if hiddenSessions.length === 0}
        <div class="hidden-panel-status">No hidden sessions.</div>
      {:else}
        {#each hiddenSessions as hidden (hidden.id)}
          <div class="hidden-session-item">
            <div class="sync-item-info">
              <span class="sync-issue-tag">{hidden.issue_key || '(no issue)'}</span>
              <span class="sync-item-date">{formatSyncDateTime(hidden.start_date)}</span>
              {#if hidden.end_date}
                <span class="sync-item-duration">{formatSyncDuration(localDurationSecs(hidden) ?? 0)}</span>
              {/if}
              {#if hidden.comment}<span class="sync-item-comment">{hidden.comment}</span>{/if}
              {#if hidden.tracker_worklog_id}
                <span class="sync-diff-note">worklog {hidden.tracker_worklog_id}</span>
              {/if}
            </div>
            <button
              class="sync-link-btn"
              disabled={restoringId === hidden.id}
              onclick={() => restoreHiddenSession(hidden.id)}
            >
              {restoringId === hidden.id ? 'Restoring…' : 'Restore'}
            </button>
          </div>
        {/each}
      {/if}
    </div>
  {/if}

  <div class="content">
    {#if loading}
      <div class="loading">Loading sessions...</div>
    {:else if error}
      <div class="error">Error: {error}</div>
    {:else if sessions.length === 0}
      <div class="empty">No sessions yet. Start a timer to create your first session!</div>
    {:else}
      <div class="table-container">
        <table>
          <thead>
            <tr>
              <th class="w-10"></th>
              <th>Start Date</th>
              <th>Time Codes</th>
              <th class="w-12 text-center" title="Sync Status">Sync</th>
              <th>Comment</th>
              <th>End Date</th>
              <th class="w-24">Duration</th>
            </tr>
          </thead>
          <tbody>
            {#each groupSessionsByWeek(sessions) as week}
            <!-- Week header row -->
            <tr class="week-header" onclick={() => toggleWeek(week.weekKey)} role="button" tabindex="0" onkeydown={(e) => e.key === 'Enter' && toggleWeek(week.weekKey)}>
              <td colspan="7">
                <span class="week-toggle">{expandedWeeks.has(week.weekKey) ? '▼' : '▶'}</span>
                <span class="week-label">{week.weekLabel}</span>
                <span class="week-stats">{week.sessions.length} sessions · {formatHours(week.totalDuration)}</span>
              </td>
            </tr>
            <!-- Sessions for this week (only if expanded) -->
            {#if expandedWeeks.has(week.weekKey)}
              {#each week.sessions as session}
            <tr class={{ selected: selectedIds.has(session.id) }} data-session-id={session.id}>
              <td>
                <input
                  type="checkbox"
                  checked={selectedIds.has(session.id)}
                  onchange={() => toggleSelection(session.id)}
                />
              </td>
              <td
                class="editable-cell"
                onclick={() => startEditingCell(session.id, 'start_date', session.start_date)}
                role="button"
                tabindex="0"
              >
                {#if editingCell?.sessionId === session.id && editingCell?.field === 'start_date'}
                  <div class="datetime-edit">
                    <input
                      type="date"
                      bind:value={editingDate}
                      onblur={() => saveCell(session.id, 'start_date')}
                      onkeydown={(e) => handleCellKeyDown(e, session.id, 'start_date')}
                      class="inline-edit-input date-input"
                    />
                    <input
                      type="text"
                      bind:value={editingTime}
                      onblur={() => saveCell(session.id, 'start_date')}
                      onkeydown={(e) => handleCellKeyDown(e, session.id, 'start_date')}
                      class="inline-edit-input time-input"
                      placeholder="HH:MM"
                      pattern="[0-2][0-9]:[0-5][0-9]"
                    />
                  </div>
                {:else}
                  {formatDate(session.start_date)}
                {/if}
              </td>
              <td>
                <div class="tags">
                  {#if session.issue_key}
                    {const colors = $derived(getTagColor(session.issue_key))}
                    <span
                      class="tag issue-tag"
                      style="background: {colors.bg}; color: {colors.text}; box-shadow: inset 0 1px 2px {colors.shadow}, inset 0 0 1px {colors.shadow};"
                      onclick={() => startEditingIssueKey(session.id)}
                      onkeydown={(e) => e.key === 'Enter' && startEditingIssueKey(session.id)}
                      role="button"
                      tabindex="0"
                    >
                      {session.issue_key}
                    </span>
                  {:else}
                    <span class="tag no-issue-tag" onclick={() => startEditingIssueKey(session.id)} onkeydown={(e) => e.key === 'Enter' && startEditingIssueKey(session.id)} role="button" tabindex="0">
                      + Assign issue
                    </span>
                  {/if}
                  {#each session.time_codes as tc}
                    {const colors = $derived(getTagColor(tc.name))}
                    <span
                      class="tag"
                      style="background: {colors.bg}; color: {colors.text}; box-shadow: inset 0 1px 2px {colors.shadow}, inset 0 0 1px {colors.shadow};"
                    >
                      {tc.name}
                    </span>
                  {/each}
                </div>
              </td>
              <td class="text-center sync-status-cell">
                {#if session.in_progress}
                  <span class="sync-icon in-progress" title="Timer in progress">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                      <circle cx="12" cy="12" r="10"/>
                      <polyline points="12 6 12 12 16 14"/>
                    </svg>
                  </span>
                {:else if session.synced_to_tracker}
                  <span class="sync-icon synced" title="Mirror of a Jira worklog">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
                      <polyline points="20 6 9 17 4 12"/>
                    </svg>
                  </span>
                {:else if session.issue_key}
                  <span class="sync-icon unsynced" title="Local draft - upload from the Sync panel">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                      <path d="M21.5 2v6h-6M2.5 22v-6h6M2 11.5a10 10 0 0 1 18.8-4.3M22 12.5a10 10 0 0 1-18.8 4.2"/>
                    </svg>
                  </span>
                {:else}
                  <span class="sync-icon no-issue" title="Draft without an issue key">—</span>
                {/if}
              </td>
              <td
                class="editable-cell"
                onclick={() => startEditingCell(session.id, 'comment', session.comment || '')}
                role="button"
                tabindex="0"
              >
                {#if editingCell?.sessionId === session.id && editingCell?.field === 'comment'}
                  <input
                    type="text"
                    bind:value={editingValue}
                    onblur={() => saveCell(session.id, 'comment')}
                    onkeydown={(e) => handleCellKeyDown(e, session.id, 'comment')}
                    class="inline-edit-input"
                  />
                {:else}
                  {session.comment || ''}
                {/if}
              </td>
              <td
                class="editable-cell"
                onclick={() => startEditingCell(session.id, 'end_date', session.end_date || session.start_date)}
                role="button"
                tabindex="0"
              >
                {#if editingCell?.sessionId === session.id && editingCell?.field === 'end_date'}
                  <div class="datetime-edit">
                    <input
                      type="date"
                      bind:value={editingDate}
                      onblur={() => saveCell(session.id, 'end_date')}
                      onkeydown={(e) => handleCellKeyDown(e, session.id, 'end_date')}
                      class="inline-edit-input date-input"
                    />
                    <input
                      type="text"
                      bind:value={editingTime}
                      onblur={() => saveCell(session.id, 'end_date')}
                      onkeydown={(e) => handleCellKeyDown(e, session.id, 'end_date')}
                      class="inline-edit-input time-input"
                      placeholder="HH:MM"
                      pattern="[0-2][0-9]:[0-5][0-9]"
                    />
                  </div>
                {:else}
                  {formatDate(session.end_date)}
                {/if}
              </td>
              <td>{formatDuration(session.start_date, session.end_date)}</td>
            </tr>
              {/each}
            {/if}
          {/each}
        </tbody>
      </table>
      </div>
    {/if}
  </div>

  <div class="footer">
    <span class="entry-count">
      {#if refreshing || syncing}
        <span class="spinner"></span>
      {/if}
      {#if syncing}
        Syncing...
      {:else}
        {sessions.length} entries
      {/if}
    </span>

    <!-- Sync status in the middle -->
    <span class="sync-status-footer">
      {#if syncResult}
        {#if syncResult.success}
          <span class="sync-success">✓ {syncResult.message}</span>
        {:else}
          <span class="sync-error">✕ {syncResult.error || syncResult.message}</span>
        {/if}
      {/if}
    </span>

    <span>{selectedIds.size} items selected</span>
  </div>

  <!-- Add/Edit Modal -->
  {#if showEditModal}
    <div
      class="modal-overlay"
      role="presentation"
      onclick={closeEditModal}
      onkeydown={(e) => e.key === 'Escape' && closeEditModal()}
    >
      <div
        class="modal"
        role="dialog"
        aria-modal="true"
        tabindex="-1"
        onclick={stopPropagation(bubble('click'))}
        onkeydown={stopPropagation(bubble('keydown'))}
      >
        <div class="modal-header">
          <h2>{editingSession ? 'Edit Session' : 'Add Session'}</h2>
          <button class="close-btn" onclick={closeEditModal}>✕</button>
        </div>

        <div class="modal-body">
          {#if editError}
            <div class="edit-error" role="alert">{editError}</div>
          {/if}
          <div class="form-group">
            <label for="edit-start-date">Start Date & Time</label>
            <div class="datetime-input">
              <input id="edit-start-date" type="date" bind:value={editForm.startDate} />
              <input id="edit-start-time" type="time" bind:value={editForm.startTime} />
            </div>
          </div>

          <div class="form-group">
            <label for="edit-end-date">End Date & Time (optional)</label>
            <div class="datetime-input">
              <input id="edit-end-date" type="date" bind:value={editForm.endDate} />
              <input id="edit-end-time" type="time" bind:value={editForm.endTime} />
            </div>
          </div>

          <div class="form-group">
            <label for="edit-issue-key">Issue Key</label>
            <div class="issue-key-row">
              <input id="edit-issue-key" type="text" bind:value={editForm.issueKey} placeholder="e.g., PROJ-123" />
              <button type="button" class="browse-btn" onclick={() => showModalIssueSelector = true}>Browse</button>
            </div>
          </div>

          <div class="form-group">
            <label for="edit-comment">Comment</label>
            <textarea id="edit-comment" bind:value={editForm.comment} placeholder="What did you work on?" rows="3"></textarea>
          </div>
        </div>

        <div class="modal-footer">
          <button class="btn variant-ghost-surface" onclick={closeEditModal}>Cancel</button>
          <button class="btn variant-filled-primary" onclick={saveSession}>Save</button>
        </div>
      </div>
    </div>
  {/if}

  <!-- Delete Confirmation Modal -->
  {#if showDeleteConfirmation}
    <div
      class="modal-overlay"
      role="presentation"
      onclick={cancelDelete}
      onkeydown={(e) => e.key === 'Escape' && cancelDelete()}
    >
      <div
        class="modal confirmation-modal"
        role="dialog"
        aria-modal="true"
        tabindex="-1"
        onclick={stopPropagation(bubble('click'))}
        onkeydown={stopPropagation(bubble('keydown'))}
      >
        <div class="modal-header">
          <h2>Confirm Delete</h2>
          <button class="close-btn" onclick={cancelDelete}>✕</button>
        </div>

        <div class="modal-body">
          {#if deleteError}
            <div class="delete-error" role="alert">{deleteError}</div>
          {/if}
          {#if deleteStep === 'choice'}
            <p class="confirmation-text">
              Delete {sessionsToDelete.length} selected session(s)?
            </p>
            <p class="confirmation-warning">
              "Remove from this app" hides them locally and leaves Jira unchanged.
              "Delete from Jira" permanently deletes linked worklogs from Jira.
            </p>
          {:else}
            <p class="confirmation-text">
              This permanently deletes these worklogs from Jira. This cannot be undone.
            </p>
            <ul class="delete-target-list">
              {#each getMirrorsToDelete(sessions) as mirror (mirror.id)}
                <li>
                  <strong>{mirror.issue_key || '(no issue key)'}</strong>
                  — worklog ID <code>{mirror.tracker_worklog_id}</code>
                </li>
              {/each}
            </ul>
            {#if getDraftsToDelete(sessions).length > 0}
              <p class="confirmation-warning">
                {getDraftsToDelete(sessions).length} draft session(s) have no Jira worklog and will only be removed from this app.
              </p>
            {/if}
          {/if}
        </div>

        <div class="modal-footer">
          {#if deleteStep === 'choice'}
            <button class="btn variant-ghost-surface" onclick={cancelDelete} disabled={deleting}>Cancel</button>
            <button class="btn variant-filled-primary" onclick={confirmLocalDelete} disabled={deleting}>
              {deleting ? 'Removing…' : 'Remove from this app'}
            </button>
            <button
              class="btn variant-filled-error"
              onclick={() => { deleteError = null; deleteStep = 'confirm-jira'; }}
              disabled={deleting || getMirrorsToDelete(sessions).length === 0}
              title={getMirrorsToDelete(sessions).length === 0 ? 'No linked Jira worklogs selected' : 'Permanently delete linked worklogs from Jira'}
            >
              Delete from Jira…
            </button>
          {:else}
            <button class="btn variant-ghost-surface" onclick={() => { deleteError = null; deleteStep = 'choice'; }} disabled={deleting}>Back</button>
            <button class="btn variant-filled-error" onclick={confirmJiraDelete} disabled={deleting}>
              {deleting ? 'Deleting…' : 'Delete from Jira'}
            </button>
          {/if}
        </div>
      </div>
    </div>
  {/if}
</div>

<!-- Sync Panel -->
{#if showSyncPanel}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div class="sync-panel-overlay" onclick={closeSyncPanel} role="presentation">
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="sync-panel" onclick={stopPropagation(bubble('click'))} onkeydown={stopPropagation(bubble('keydown'))} role="dialog" aria-modal="true" tabindex="-1">
      <div class="sync-panel-header">
        <h2>Sync with Jira</h2>
        <button class="close-btn" onclick={closeSyncPanel} disabled={syncing}>✕</button>
      </div>

      <div class="sync-panel-body">
        <div class="sync-actions">
          <button
            class="btn variant-filled-primary"
            disabled={syncing}
            onclick={toggleSyncOptions}
          >
            {syncing ? 'Syncing…' : 'Sync with Jira'}
          </button>
        </div>
        <p class="sync-actions-hint">
          Choose how far back to download Jira worklogs, and optionally upload local drafts.
        </p>

        {#if showSyncOptions}
          <div class="sync-options" role="group" aria-label="Sync options">
            <div class="sync-range-header">
              <span class="sync-range-title">Download worklogs from the last</span>
              <span class="sync-range-value">{SYNC_RANGES[syncRangeIndex].label}</span>
            </div>
            <input
              class="sync-slider"
              type="range"
              min="0"
              max={SYNC_RANGES.length - 1}
              step="1"
              bind:value={syncRangeIndex}
              disabled={syncing}
              aria-label="How far back to download Jira worklogs"
            />
            <div class="sync-slider-ticks">
              {#each SYNC_RANGES as range, index}
                <button
                  type="button"
                  class={{ 'sync-tick': true, active: index === syncRangeIndex }}
                  disabled={syncing}
                  onclick={() => (syncRangeIndex = index)}
                >
                  {range.short}
                </button>
              {/each}
            </div>
            <p class="sync-range-description">
              {#if SYNC_RANGES[syncRangeIndex].days === null}
                Downloads your complete Jira worklog history. Read-only — never changes Jira.
              {:else}
                Downloads Jira worklogs started in the last {SYNC_RANGES[syncRangeIndex].label}. Read-only — never changes Jira.
              {/if}
            </p>
            <label class="sync-upload-option">
              <input type="checkbox" bind:checked={alsoUploadDrafts} disabled={syncing} />
              <span>Also upload local drafts to Jira</span>
            </label>
            <div class="sync-options-actions">
              <button
                type="button"
                class="btn variant-ghost-surface"
                disabled={syncing}
                onclick={() => (showSyncOptions = false)}
              >
                Cancel
              </button>
              <button
                type="button"
                class="btn variant-filled-primary"
                disabled={syncing}
                onclick={runSyncFromOptions}
              >
                {syncing ? 'Syncing…' : 'Sync'}
              </button>
            </div>
          </div>
        {/if}

        {#if refreshError}
          <div class="sync-panel-error" role="alert">{refreshError}</div>
        {/if}
        {#if refreshResult}
          <div class="sync-result">
            <div class="sync-result-title">Downloaded from Jira</div>
            <div class="sync-summary">
              <div class="summary-item">{refreshResult.added} added from Jira</div>
              <div class="summary-item">{refreshResult.updated} updated from Jira</div>
              <div class="summary-item">{refreshResult.hidden_remote_removed} hidden (no longer in Jira)</div>
            </div>
          </div>
          {#if refreshResult.missing_issues && refreshResult.missing_issues.length > 0}
            <div class="sync-section sync-section-warning">
              <div class="sync-section-title">
                {refreshResult.missing_issues.length} local issue(s) not found in this Jira
              </div>
              <div class="sync-section-desc">
                These issue keys don't exist in the connected Jira project. Their local history is kept unchanged.
              </div>
              <div class="sync-skip-item">{refreshResult.missing_issues.join(', ')}</div>
            </div>
          {/if}
          {#if refreshResult.fetch_errors.length > 0}
            <div class="sync-fetch-errors" role="alert">
              <div class="sync-fetch-errors-title">Jira fetch errors ({refreshResult.fetch_errors.length})</div>
              {#each refreshResult.fetch_errors as err}
                <div class="sync-fetch-error-item">{err}</div>
              {/each}
            </div>
          {/if}
        {/if}

        {#if pushError}
          <div class="sync-panel-error" role="alert">{pushError}</div>
        {/if}
        {#if pushResult}
          <div class="sync-result">
            <div class="sync-result-title">Uploaded to Jira</div>
            <div class="sync-summary">
              <div class="summary-item">{pushResult.uploaded} draft(s) uploaded to Jira</div>
            </div>
            {#if pushResult.skipped.length > 0}
              <div class="sync-section sync-section-warning">
                <div class="sync-section-title">{pushResult.skipped.length} draft(s) skipped</div>
                {#each pushResult.skipped as skip (skip.local_id + skip.reason)}
                  <div class="sync-skip-item">{describeSkip(skip, sessions)}</div>
                {/each}
              </div>
            {/if}
          </div>
          {#if pushResult.upload_errors.length > 0}
            <div class="sync-fetch-errors" role="alert">
              <div class="sync-fetch-errors-title">Upload errors ({pushResult.upload_errors.length})</div>
              {#each pushResult.upload_errors as err}
                <div class="sync-fetch-error-item">{err}</div>
              {/each}
            </div>
          {/if}
          {#if pushResult.fetch_errors.length > 0}
            <div class="sync-fetch-errors" role="alert">
              <div class="sync-fetch-errors-title">Jira fetch errors ({pushResult.fetch_errors.length})</div>
              {#each pushResult.fetch_errors as err}
                <div class="sync-fetch-error-item">{err}</div>
              {/each}
            </div>
          {/if}
        {/if}

        {#if getPotentialMatches(refreshResult, pushResult).length > 0}
          <div class="sync-section sync-section-warning">
            <div class="sync-section-title">
              {getPotentialMatches(refreshResult, pushResult).length} potential duplicate(s)
            </div>
            <div class="sync-section-desc">
              These local entries look like they already exist in Jira. Link them to avoid uploading as duplicates.
            </div>
            {#each getPotentialMatches(refreshResult, pushResult) as match (match.local_id)}
              <div class="sync-item">
                <div class="sync-item-info">
                  <span class="sync-issue-tag">{match.issue_key}</span>
                  <span class="sync-item-date">{formatSyncDateTime(match.started_at)}</span>
                  <span class="sync-item-duration">{formatSyncDuration(match.duration_secs)}</span>
                  {#if match.comment}<span class="sync-item-comment">{match.comment}</span>{/if}
                  {#if match.start_diff_minutes > 0}
                    <span class="sync-diff-note">(start differs by {match.start_diff_minutes}m)</span>
                  {/if}
                </div>
                <button
                  class="sync-link-btn"
                  disabled={linkingId !== null}
                  onclick={() => requestLink(match)}
                >
                  {linkingId === match.local_id ? 'Linking…' : 'Link'}
                </button>
              </div>
            {/each}
          </div>
        {/if}

        {#if linkError && !confirmLink}
          <div class="sync-panel-error" role="alert">{linkError}</div>
        {/if}

        {#if !refreshResult && !pushResult && !refreshError && !pushError && !showSyncOptions}
          <div class="sync-empty">Press “Sync with Jira” to choose how far back to download.</div>
        {/if}
      </div>

      <div class="sync-panel-footer">
        <button class="btn variant-ghost-surface" onclick={closeSyncPanel} disabled={syncing}>Close</button>
      </div>
    </div>
  </div>
{/if}

<!-- Issue Selector: re-assign issue on existing session row -->
<IssueSelector
  show={showIssueSelector}
  onSelect={handleIssueSelect}
  onCancel={handleIssueCancel}
/>

<!-- Issue Selector: pick issue from add/edit modal -->
<IssueSelector
  show={showModalIssueSelector}
  onSelect={handleModalIssueSelect}
  onCancel={handleModalIssueCancel}
/>

<!-- Potential Match Link Confirmation -->
<PotentialMatchLinkDialog
  match={confirmLink?.match ?? null}
  diffs={confirmLink?.diffs ?? []}
  linking={linkingId !== null}
  error={linkError}
  onConfirm={confirmLinkMatch}
  onCancel={cancelLinkMatch}
/>

<style>
  .sessions-view {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--bg-primary);
  }

  .sync-error-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 16px;
    background: #fff1f0;
    border-bottom: 1px solid #ffccc7;
    color: #cf1322;
    font-size: 13px;
  }

  .sync-error-banner span {
    flex: 1;
  }

  .sync-warning-banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 16px;
    background: #fffbe6;
    border-bottom: 1px solid #ffe58f;
    color: #ad6800;
    font-size: 13px;
    white-space: pre-wrap;
  }

  .sync-warning-banner span {
    flex: 1;
  }

  .sync-warning-banner .banner-dismiss {
    color: #ad6800;
  }

  .sync-error-banner a {
    color: #cf1322;
    font-weight: 600;
    text-decoration: underline;
    white-space: nowrap;
  }

  .banner-dismiss {
    background: none;
    border: none;
    cursor: pointer;
    color: #cf1322;
    opacity: 0.7;
    padding: 0 2px;
    font-size: 14px;
    line-height: 1;
  }

  .banner-dismiss:hover {
    opacity: 1;
  }

  @media (prefers-color-scheme: dark) {
    .sync-error-banner {
      background: #2a1215;
      border-color: #58181c;
      color: #ff7875;
    }

    .sync-warning-banner {
      background: #2b2111;
      border-color: #614700;
      color: #ffd666;
    }

    .sync-warning-banner .banner-dismiss {
      color: #ffd666;
    }

    .sync-error-banner a {
      color: #ff7875;
    }

    .banner-dismiss {
      color: #ff7875;
    }
  }

  .toolbar-container {
    display: flex;
    align-items: center;
    height: 52px; /* macOS titlebar height */
    padding-left: 68px; /* Space for traffic lights */
    padding-right: 16px;
    border-bottom: 1px solid rgba(0, 0, 0, 0.1);
  }

  .button-group {
    display: flex;
    gap: 2px; /* Tight spacing like macOS */
    align-items: center;
  }

  .drag-spacer {
    flex: 1; /* Takes up all remaining space */
    height: 100%;
    min-width: 20px; /* Ensure there's always some draggable area */
  }

  /* Override Skeleton button styles for native macOS icon buttons */
  .toolbar-container :global(button.icon-button) {
    width: 32px !important;
    height: 32px !important;
    padding: 0 !important;
    display: inline-flex !important;
    align-items: center !important;
    justify-content: center !important;
    border-radius: 50% !important;
    border: none !important;
    transition: all 0.1s ease !important;
    min-width: unset !important;
  }

  .toolbar-container :global(button.icon-button svg) {
    width: 18px !important;
    height: 18px !important;
  }

  @media (prefers-color-scheme: light) {
    .toolbar-container {
      background-color: #ececec;
    }

    .toolbar-container :global(button.icon-button) {
      background: rgba(0, 0, 0, 0.04) !important;
      color: #000000 !important;
      box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.15), inset 0 0 1px rgba(0, 0, 0, 0.1) !important;
    }

    .toolbar-container :global(button.icon-button:hover:not(:disabled)) {
      background: rgba(0, 0, 0, 0.08) !important;
      box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.2), inset 0 0 1px rgba(0, 0, 0, 0.15) !important;
    }

    .toolbar-container :global(button.icon-button:active:not(:disabled)) {
      background: rgba(0, 0, 0, 0.12) !important;
      box-shadow: inset 0 2px 4px rgba(0, 0, 0, 0.25), inset 0 0 1px rgba(0, 0, 0, 0.2) !important;
    }

    .toolbar-container :global(button.icon-button:disabled) {
      opacity: 0.4 !important;
    }
  }

  @media (prefers-color-scheme: dark) {
    .toolbar-container {
      background-color: #323232;
      border-bottom-color: rgba(255, 255, 255, 0.1);
    }

    .toolbar-container :global(button.icon-button) {
      background: rgba(0, 0, 0, 0.25) !important;
      color: #ffffff !important;
      box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.4), inset 0 0 1px rgba(0, 0, 0, 0.3) !important;
    }

    .toolbar-container :global(button.icon-button:hover:not(:disabled)) {
      background: rgba(0, 0, 0, 0.3) !important;
      box-shadow: inset 0 1px 3px rgba(0, 0, 0, 0.5), inset 0 0 1px rgba(0, 0, 0, 0.4) !important;
    }

    .toolbar-container :global(button.icon-button:active:not(:disabled)) {
      background: rgba(0, 0, 0, 0.4) !important;
      box-shadow: inset 0 2px 4px rgba(0, 0, 0, 0.6), inset 0 0 1px rgba(0, 0, 0, 0.5) !important;
    }

    .toolbar-container :global(button.icon-button:disabled) {
      opacity: 0.4 !important;
    }
  }

  .content {
    flex: 1;
    overflow: auto;
    min-height: 0;
  }

  .table-container {
    width: 100%;
    height: 100%;
  }

  .loading, .error, .empty {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    padding: 48px 24px;
    color: var(--text-secondary);
  }

  .error {
    color: #ff3b30;
  }

  table {
    width: 100%;
    border-collapse: collapse;
    background: var(--bg-primary);
    table-layout: fixed; /* Prevent resizing when editing */
  }

  /* Fixed column widths to prevent jumping */
  th:nth-child(1), td:nth-child(1) { width: 40px; } /* Checkbox */
  th:nth-child(2), td:nth-child(2) { width: 200px; } /* Start Date */
  th:nth-child(3), td:nth-child(3) { width: 180px; } /* Time Codes */
  th:nth-child(4), td:nth-child(4) { width: auto; } /* Comment - flexible */
  th:nth-child(5), td:nth-child(5) { width: 200px; } /* End Date */
  th:nth-child(6), td:nth-child(6) { width: 100px; } /* Duration */

  .editable-cell {
    cursor: pointer;
    position: relative;
    min-width: 120px; /* Prevent collapsing */
  }

  .editable-cell:hover {
    background: rgba(0, 122, 255, 0.05);
  }

  .datetime-edit {
    display: flex;
    gap: 4px;
    width: 100%;
  }

  .inline-edit-input {
    padding: 4px 8px;
    margin: 0;
    margin-left: -8px; /* Align with text position */
    border: none;
    border-radius: 4px;
    font-size: 13px;
    font-family: inherit;
    background: rgba(0, 122, 255, 0.08);
    color: var(--text-primary);
    line-height: 1.4;
    box-sizing: border-box;
  }

  .date-input {
    flex: 1;
    min-width: 120px;
  }

  .time-input {
    width: 60px;
    flex-shrink: 0;
    font-family: 'SF Mono', Monaco, 'Courier New', monospace;
    text-align: left;
  }

  .inline-edit-input:focus {
    outline: none;
    background: rgba(0, 122, 255, 0.12);
    box-shadow: inset 0 0 0 2px #007aff;
  }

  /* Style time/date picker indicators */
  .inline-edit-input::-webkit-calendar-picker-indicator {
    opacity: 0.6;
    cursor: pointer;
  }

  .inline-edit-input::-webkit-calendar-picker-indicator:hover {
    opacity: 1;
  }

  td {
    padding: 8px 12px;
    vertical-align: middle;
  }

  .footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 12px 16px;
    background: var(--bg-secondary);
    border-top: 1px solid var(--border-color);
    font-size: 13px;
    color: var(--text-secondary);
  }

  thead {
    position: sticky;
    top: 0;
    background: var(--bg-secondary);
    z-index: 1;
  }

  th {
    text-align: left;
    padding: 8px 16px;
    font-weight: 600;
    font-size: 11px;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    color: var(--text-secondary);
    border-bottom: 1px solid var(--border-color);
  }

  .week-header {
    background: var(--bg-secondary);
    cursor: pointer;
    user-select: none;
    transition: background 0.1s;
  }

  .week-header:hover {
    background: rgba(0, 122, 255, 0.05);
  }

  .week-header td {
    padding: 12px 16px !important;
    font-weight: 600;
    border-bottom: 1px solid var(--border-color);
  }

  .week-toggle {
    display: inline-block;
    width: 20px;
    font-size: 10px;
    color: var(--text-secondary);
  }

  .week-label {
    font-size: 14px;
    color: var(--text-primary);
    margin-right: 12px;
  }

  .week-stats {
    font-size: 12px;
    color: var(--text-secondary);
    font-weight: 400;
  }

  td {
    padding: 10px 16px;
    font-size: 13px;
    border-bottom: 1px solid var(--border-color);
  }

  tbody tr:hover {
    background: var(--bg-secondary);
  }

  tr.selected {
    background: rgba(0, 122, 255, 0.08);
  }

  input[type="checkbox"] {
    cursor: pointer;
  }

  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
  }

  .tag {
    display: inline-flex;
    align-items: center;
    padding: 4px 12px;
    border-radius: 12px;
    font-size: 12px;
    font-weight: 500;
    border: none;
    transition: all 0.1s ease;
    max-width: 140px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1.4;
  }

  /* Issue tag (sunken, elliptical) */
  .issue-tag {
    cursor: pointer;
  }

  /* No issue tag (clickable) */
  .no-issue-tag {
    cursor: pointer;
    font-size: 11px;
    padding: 4px 10px;
  }

  @media (prefers-color-scheme: light) {
    .no-issue-tag {
      background: rgba(0, 0, 0, 0.04);
      color: #666666;
      box-shadow: inset 0 1px 2px rgba(0, 0, 0, 0.12), inset 0 0 1px rgba(0, 0, 0, 0.08);
    }

    .no-issue-tag:hover {
      background: rgba(0, 0, 0, 0.08);
    }
  }

  @media (prefers-color-scheme: dark) {
    .no-issue-tag {
      background: rgba(255, 255, 255, 0.08);
      color: #999999;
      box-shadow: inset 0 1px 2px rgba(0, 0, 0, 0.3), inset 0 0 1px rgba(0, 0, 0, 0.2);
    }

    .no-issue-tag:hover {
      background: rgba(255, 255, 255, 0.12);
    }
  }

  .footer {
    display: flex;
    justify-content: space-between;
    padding: 12px 16px;
    border-top: 1px solid var(--border-color);
    background: var(--bg-secondary);
    font-size: 12px;
    color: var(--text-secondary);
  }

  /* Modal styles */
  .modal-overlay {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    background: rgba(0, 0, 0, 0.5);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1000;
  }

  .modal {
    background: var(--bg-primary);
    border-radius: 12px;
    width: 90%;
    max-width: 500px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
  }

  .modal-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 20px 24px;
    border-bottom: 1px solid var(--border-color);
  }

  .modal-header h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }

  .close-btn {
    padding: 4px 8px;
    background: transparent;
    border: none;
    cursor: pointer;
    font-size: 20px;
    color: var(--text-secondary);
    transition: color 0.15s;
  }

  .close-btn:hover {
    color: var(--text-primary);
  }

  .modal-body {
    padding: 24px;
  }

  .form-group {
    margin-bottom: 20px;
  }

  .form-group:last-child {
    margin-bottom: 0;
  }

  .form-group label {
    display: block;
    margin-bottom: 8px;
    font-size: 13px;
    font-weight: 500;
    color: var(--text-primary);
  }

  .form-group input[type="text"],
  .form-group input[type="date"],
  .form-group input[type="time"],
  .form-group textarea {
    width: 100%;
    padding: 8px 12px;
    font-size: 14px;
    border: 1px solid var(--border-color);
    border-radius: 6px;
    background: var(--bg-primary);
    color: var(--text-primary);
  }

  .form-group textarea {
    resize: vertical;
    font-family: inherit;
  }

  .datetime-input {
    display: grid;
    grid-template-columns: 1fr 120px;
    gap: 8px;
  }

  .issue-key-row {
    display: flex;
    gap: 8px;
    align-items: center;
  }

  .issue-key-row input {
    flex: 1;
  }

  .browse-btn {
    flex-shrink: 0;
    padding: 6px 12px;
    font-size: 12px;
    background: var(--bg-secondary);
    border: 1px solid var(--border-color);
    border-radius: 6px;
    cursor: pointer;
    white-space: nowrap;
  }

  .browse-btn:hover {
    background: var(--hover-bg);
  }

  .modal-footer {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 8px;
    padding: 16px 24px;
    border-top: 1px solid rgb(var(--color-surface-300));
  }

  /* Confirmation modal */
  .confirmation-modal {
    max-width: 400px;
  }

  .confirmation-text {
    margin: 0 0 12px 0;
    font-size: 15px;
    color: var(--text-primary);
  }

  .confirmation-warning {
    margin: 0;
    font-size: 13px;
    color: var(--text-secondary);
    font-style: italic;
  }

  /* Highlight flash effect for focused row */
  :global(tr.highlight-flash) {
    animation: flash 1.5s ease-in-out;
  }

  @keyframes flash {
    0%, 100% { background-color: transparent; }
    50% { background-color: rgba(0, 122, 255, 0.2); }
  }

  /* Sync status */
  .sync-status-cell {
    padding: 8px;
    vertical-align: middle;
  }

  .sync-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }

  .sync-icon svg {
    display: block;
  }

  .sync-icon.synced {
    color: #666;
    opacity: 0.8;
  }

  .sync-icon.unsynced {
    color: #888;
    opacity: 0.7;
    animation: pulse 2s ease-in-out infinite;
  }

  .sync-icon.in-progress {
    color: #555;
    opacity: 0.7;
  }

  .sync-icon.no-issue {
    opacity: 0.3;
    font-size: 14px;
    color: #999;
  }

  @keyframes pulse {
    0%, 100% { opacity: 0.7; }
    50% { opacity: 0.4; }
  }

  /* Footer entry count with spinner */
  .entry-count {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 100px;
  }

  .spinner {
    display: inline-block;
    width: 12px;
    height: 12px;
    border: 2px solid rgba(128, 128, 128, 0.3);
    border-top-color: rgba(128, 128, 128, 0.8);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  /* Sync status in footer */
  .sync-status-footer {
    flex: 1;
    text-align: center;
    font-size: 12px;
  }

  .sync-success {
    color: #34c759;
  }

  .sync-error {
    color: #ff3b30;
  }

  @media (prefers-color-scheme: dark) {
    .sync-success {
      color: #30d158;
    }
    .sync-error {
      color: #ff453a;
    }
  }

  /* Sync panel */
  .sync-panel-overlay {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    bottom: 0;
    background: rgba(0, 0, 0, 0.5);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 1000;
  }

  .sync-panel {
    background: var(--bg-primary);
    border-radius: 12px;
    width: 90%;
    max-width: 560px;
    max-height: 80vh;
    display: flex;
    flex-direction: column;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.3);
  }

  .sync-panel-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 20px 24px;
    border-bottom: 1px solid var(--border-color);
    flex-shrink: 0;
  }

  .sync-panel-header h2 {
    margin: 0;
    font-size: 18px;
    font-weight: 600;
  }

  .sync-panel-body {
    flex: 1;
    overflow-y: auto;
    padding: 16px 24px;
  }

  .sync-panel-footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 16px 24px;
    border-top: 1px solid var(--border-color);
    flex-shrink: 0;
  }

  .sync-panel-error {
    color: #ff3b30;
    font-size: 13px;
    padding: 8px 0;
    word-break: break-word;
  }

  .sync-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .sync-actions-hint {
    margin: 8px 0 14px;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .sync-options {
    margin-bottom: 14px;
    padding: 14px 16px;
    background: var(--bg-secondary);
    border: 1px solid var(--border-color);
    border-radius: 10px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .sync-range-header {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
  }

  .sync-range-title {
    font-size: 13px;
    color: var(--text-secondary);
  }

  .sync-range-value {
    font-size: 18px;
    font-weight: 650;
  }

  .sync-slider {
    width: 100%;
    margin: 0;
    accent-color: #0a84ff;
    cursor: pointer;
  }

  .sync-slider-ticks {
    display: flex;
    justify-content: space-between;
    margin-top: -6px;
  }

  .sync-tick {
    background: none;
    border: none;
    padding: 2px 4px;
    font-size: 11px;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .sync-tick.active {
    color: var(--text-primary);
    font-weight: 600;
  }

  .sync-range-description {
    margin: 0;
    font-size: 12px;
    color: var(--text-secondary);
  }

  .sync-upload-option {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    cursor: pointer;
  }

  .sync-options-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 2px;
  }

  .sync-result {
    margin-bottom: 14px;
  }

  .sync-result-title {
    font-weight: 600;
    font-size: 13px;
    margin-bottom: 4px;
  }

  .sync-skip-item {
    font-size: 12px;
    padding: 3px 0;
    color: var(--text-primary);
    word-break: break-word;
  }

  .sync-empty {
    font-size: 13px;
    color: var(--text-secondary);
    padding: 12px 0;
  }

  /* Hidden sessions panel */
  .hidden-panel {
    background: var(--bg-secondary);
    border-bottom: 1px solid var(--border-color);
    padding: 10px 16px;
    max-height: 220px;
    overflow-y: auto;
  }

  .hidden-panel-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
  }

  .hidden-panel-title {
    font-weight: 600;
    font-size: 13px;
  }

  .hidden-panel-error {
    color: #cf1322;
    font-size: 12px;
    margin-bottom: 6px;
    white-space: pre-wrap;
  }

  .hidden-panel-status {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--text-secondary);
    padding: 6px 0;
  }

  .hidden-session-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 6px 0;
    border-top: 1px solid var(--border-color);
  }

  .edit-error,
  .delete-error {
    padding: 10px 12px;
    background: #fee2e2;
    border: 1px solid #f87171;
    border-radius: 6px;
    color: #dc2626;
    font-size: 13px;
    margin-bottom: 16px;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .delete-target-list {
    margin: 8px 0 12px;
    padding-left: 20px;
    font-size: 13px;
    color: var(--text-primary);
  }

  .delete-target-list li {
    margin-bottom: 4px;
    word-break: break-word;
  }

  .delete-target-list code {
    font-family: 'SF Mono', Monaco, 'Courier New', monospace;
    font-size: 12px;
  }

  @media (prefers-color-scheme: dark) {
    .edit-error,
    .delete-error {
      background: #450a0a;
      border-color: #dc2626;
    }

    .hidden-panel-error {
      color: #ff7875;
    }
  }

  .sync-fetch-errors {
    background: rgba(255, 59, 48, 0.08);
    border: 1px solid rgba(255, 59, 48, 0.3);
    border-radius: 8px;
    padding: 10px 14px;
    margin-bottom: 14px;
  }

  .sync-fetch-errors-title {
    font-weight: 600;
    font-size: 13px;
    color: #ff3b30;
    margin-bottom: 6px;
  }

  .sync-fetch-error-item {
    font-size: 12px;
    color: rgba(255, 59, 48, 0.85);
    padding: 2px 0;
    word-break: break-word;
  }

  .sync-section {
    margin-bottom: 16px;
    border-radius: 8px;
    padding: 12px 16px;
  }

  .sync-section-warning {
    background: rgba(255, 149, 0, 0.08);
    border: 1px solid rgba(255, 149, 0, 0.3);
  }

  .sync-section-title {
    font-weight: 600;
    font-size: 14px;
    margin-bottom: 4px;
  }

  .sync-section-desc {
    font-size: 12px;
    color: var(--text-secondary);
    margin-bottom: 12px;
  }

  .sync-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 0;
    border-top: 1px solid var(--border-color);
  }

  .sync-item-info {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    align-items: center;
    font-size: 13px;
    flex: 1;
    min-width: 0;
  }

  .sync-issue-tag {
    background: rgba(0, 122, 255, 0.12);
    color: #007aff;
    padding: 2px 8px;
    border-radius: 10px;
    font-size: 12px;
    font-weight: 500;
    white-space: nowrap;
  }

  .sync-item-date {
    color: var(--text-primary);
    white-space: nowrap;
  }

  .sync-item-duration {
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .sync-item-comment {
    color: var(--text-secondary);
    font-style: italic;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 200px;
  }

  .sync-diff-note {
    color: #ff9500;
    font-size: 11px;
    white-space: nowrap;
  }

  .sync-link-btn {
    flex-shrink: 0;
    padding: 4px 12px;
    font-size: 12px;
    font-weight: 500;
    background: #007aff;
    color: white;
    border: none;
    border-radius: 6px;
    cursor: pointer;
    transition: background 0.15s;
  }

  .sync-link-btn:hover:not(:disabled) {
    background: #0066d6;
  }

  .sync-link-btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .sync-summary {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 8px 0;
  }

  .summary-item {
    font-size: 13px;
    color: var(--text-primary);
    padding: 4px 0;
  }

  @media (prefers-color-scheme: dark) {
    .sync-section-warning {
      background: rgba(255, 149, 0, 0.1);
      border-color: rgba(255, 149, 0, 0.25);
    }

    .sync-issue-tag {
      background: rgba(10, 132, 255, 0.2);
      color: #0a84ff;
    }

    .sync-link-btn {
      background: #0a84ff;
    }

    .sync-link-btn:hover:not(:disabled) {
      background: #409cff;
    }

    .sync-diff-note {
      color: #ff9f0a;
    }
  }
</style>


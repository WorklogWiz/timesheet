<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { get } from 'svelte/store';
  import { api } from '../lib/api';
  import { pendingAddSession, preferences,
    requestStartTimer,
  } from '../lib/stores';
  import type { TaskSession } from '../lib/types';
  import IssueInput from '../components/IssueInput.svelte';
  import SessionEditor from '../components/SessionEditor.svelte';
  import SyncStatusPill from '../components/SyncStatusPill.svelte';
  import HiddenSessionsDrawer from '../components/HiddenSessionsDrawer.svelte';
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import FirstRunCard from '../components/FirstRunCard.svelte';
  import { syncDialogOpen } from '../lib/dialogs';
  import { getTagStyle } from '../lib/tagColor';
  import { theme } from '../lib/theme';
  import {
    clearSessionFilters,
    hiddenSessionsDrawerOpen,
    sessionFilter,
    sessionSearchQuery,
  } from '../lib/sessionView';
  import { pushToast } from '../lib/toasts';
  import {
    filterSessions,
    formatDurationSeconds,
    sessionDurationSeconds,
    splitSelectedSessions,
  } from '../lib/sessionStatus';
  import { emit, listen } from '@tauri-apps/api/event';

  const FIRST_RUN_DISMISSED_KEY = 'firstRunCardDismissed';

  function loadFirstRunDismissed(): boolean {
    if (typeof window === 'undefined') {
      return false;
    }
    try {
      return localStorage.getItem(FIRST_RUN_DISMISSED_KEY) === 'true';
    } catch {
      return false;
    }
  }

  interface Props {
    visible?: boolean;
  }

  let { visible = true }: Props = $props();

  let sessions: TaskSession[] = $state([]);
  let loading = $state(true);  // Initial load (shows skeleton rows)
  let refreshing = $state(false);  // Background refresh (shows spinner in footer)
  let error: string | null = $state(null);
  let jiraConfigured: boolean | null = $state(null);
  let firstRunDismissed = $state(loadFirstRunDismissed());

  let selectedIds = $state(new Set<string>());

  // Shared with the title-bar search and filter controls.
  let lastSearchQuery = $sessionSearchQuery;
  let lastFilter = $sessionFilter;
  $effect(() => {
    const query = $sessionSearchQuery;
    const filter = $sessionFilter;
    if (query !== lastSearchQuery || filter !== lastFilter) {
      lastSearchQuery = query;
      lastFilter = filter;
      selectedIds = new Set();
    }
  });

  // Inline editing state
  let editingCell: { sessionId: string; field: 'start' | 'comment' | 'issue' } | null =
    $state(null);
  let editingValue = $state('');
  let editStartDate = $state('');
  let editStartTime = $state('');
  let editEndDate = $state('');
  let editEndTime = $state('');
  let editingOriginalStart = '';
  let editingOriginalEnd = '';
  let editingOriginalStartDate = '';
  let editingOriginalStartTime = '';
  let editingOriginalEndDate = '';
  let editingOriginalEndTime = '';
  let cellError: { sessionId: string; field: string; message: string } | null = $state(null);
  let cellSaving = $state(false);
  let inlineEditorEl = $state<HTMLElement | null>(null);
  let lastFocusedEditKey: string | null = null;

  $effect(() => {
    const cell = editingCell;
    const editor = inlineEditorEl;
    if (!cell) {
      lastFocusedEditKey = null;
      return;
    }
    if (!editor) {
      return;
    }
    const key = `${cell.sessionId}:${cell.field}`;
    if (lastFocusedEditKey === key) {
      return;
    }
    lastFocusedEditKey = key;
    editor.querySelector<HTMLElement>('input, select, textarea')?.focus();
  });

  // Month / week grouping state
  let expandedMonths = $state(new Set<string>());
  let expandedWeeks = $state(new Set<string>());
  let weeksInitialized = false;

  // Consume backend requests to open the add-session editor once visible.
  $effect(() => {
    if (!visible) return;
    if ($pendingAddSession) {
      pendingAddSession.set(false);
      openAddModal();
    }
  });

  interface WeekGroup {
    weekKey: string;
    weekLabel: string;
    monthKey: string;
    sessions: TaskSession[];
    totalDuration: number;
  }

  interface MonthGroup {
    monthKey: string;
    monthLabel: string;
    weeks: WeekGroup[];
    sessionCount: number;
    totalDuration: number;
  }

  // Shared session editor state
  let showEditor = $state(false);
  let editingSession: TaskSession | null = $state(null);

  // Scoped bulk delete confirmation state
  let bulkAction: 'remove' | 'jira' | null = $state(null);
  let bulkTargetIds: string[] = $state([]);
  let bulkError: string | null = $state(null);
  let deleting = $state(false);

  // Get time format preference from store
  const use24Hour = $derived($preferences.use24HourFormat);
  const activeTheme = $derived($theme);

  function tagStyle(tag: string): string {
    return getTagStyle(tag, activeTheme);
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
      void loadSessions();
    }));

    register(listen('session-updated', () => {
      console.log('SessionsView received session-updated event');
      void loadSessions();
    }));

    register(listen('timer-started', () => {
      console.log('SessionsView received timer-started event');
      void loadSessions();
    }));

    void loadSessions();
    void loadJiraConfigured();

    return () => {
      destroyed = true;
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
    };
  });

  async function loadJiraConfigured() {
    try {
      jiraConfigured = (await api.getJiraConfig()) !== null;
    } catch {
      // Unknown configuration state should not trigger the first-run card.
      jiraConfigured = null;
    }
  }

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

  async function loadSessions() {
    const isInitialLoad = sessions.length === 0;

    try {
      // For initial load, show loading message. For refresh, show spinner in footer.
      if (isInitialLoad) {
        loading = true;
      } else {
        refreshing = true;
      }
      error = null;

      const newSessions = await api.getAllSessions();

      // Only update if data actually changed
      if (sessionsChanged(sessions, newSessions)) {
        console.log('Sessions changed, updating view');
        sessions = newSessions;
      } else {
        console.log('Sessions unchanged, skipping re-render');
      }

      // Default to expanding the current week once, on the first load that has
      // sessions. Afterwards the user's expansion choices (including all
      // collapsed) are preserved across refreshes.
      if (!weeksInitialized && sessions.length > 0) {
        weeksInitialized = true;
        const weeks = groupSessionsByWeek(sessions);
        const months = groupWeeksByMonth(weeks);
        if (months.length > 0) {
          const now = new Date();
          const currentMonthKey = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, '0')}`;
          const currentMonth = months.find((month) => month.monthKey === currentMonthKey);
          expandedMonths = new Set([currentMonth ? currentMonthKey : months[0].monthKey]);
        }
        if (weeks.length > 0) {
          const currentWeekKey = getWeekStart(new Date()).toISOString().split('T')[0];
          const currentWeek = weeks.find((week) => week.weekKey === currentWeekKey);
          expandedWeeks = new Set([currentWeek ? currentWeekKey : weeks[0].weekKey]);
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

  function formatMonthLabel(monthKey: string): string {
    const [year, month] = monthKey.split('-').map(Number);
    return new Date(year, month - 1, 1).toLocaleDateString(undefined, {
      month: 'long',
      year: 'numeric',
    });
  }

  function groupSessionsByWeek(sessions: TaskSession[]): WeekGroup[] {
    const weeks = new Map<string, WeekGroup>();

    sessions.forEach(session => {
      const startDate = new Date(session.start_date);
      const weekStart = getWeekStart(startDate);
      const weekKey = weekStart.toISOString().split('T')[0];
      const monthKey = weekKey.slice(0, 7);

      if (!weeks.has(weekKey)) {
        weeks.set(weekKey, {
          weekKey,
          weekLabel: formatWeekLabel(weekStart),
          monthKey,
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

  function groupWeeksByMonth(weeks: WeekGroup[]): MonthGroup[] {
    const months = new Map<string, MonthGroup>();
    weeks.forEach((week) => {
      if (!months.has(week.monthKey)) {
        months.set(week.monthKey, {
          monthKey: week.monthKey,
          monthLabel: formatMonthLabel(week.monthKey),
          weeks: [],
          sessionCount: 0,
          totalDuration: 0,
        });
      }
      const month = months.get(week.monthKey)!;
      month.weeks.push(week);
      month.sessionCount += week.sessions.length;
      month.totalDuration += week.totalDuration;
    });
    return Array.from(months.values()).sort((a, b) => b.monthKey.localeCompare(a.monthKey));
  }

  function toggleMonth(monthKey: string) {
    const next = new Set(expandedMonths);
    if (next.has(monthKey)) {
      next.delete(monthKey);
    } else {
      next.add(monthKey);
    }
    expandedMonths = next;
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

  function parseDateTime(dateStr: string, timeStr: string): Date | null {
    if (!dateStr || !timeStr) {
      return null;
    }
    const parsed = new Date(`${dateStr}T${timeStr}`);
    return Number.isNaN(parsed.getTime()) ? null : parsed;
  }

  function formatLocalTime(dt: Date): string {
    const hours = dt.getHours().toString().padStart(2, '0');
    const minutes = dt.getMinutes().toString().padStart(2, '0');
    return `${hours}:${minutes}`;
  }

  function startEditingCell(session: TaskSession, field: 'start' | 'comment' | 'issue') {
    if (cellSaving) return;
    cellError = null;
    editingCell = { sessionId: session.id, field };

    if (field === 'start') {
      const start = new Date(session.start_date);
      editStartDate = formatLocalDate(start);
      editStartTime = formatLocalTime(start);
      if (session.end_date) {
        const end = new Date(session.end_date);
        editEndDate = formatLocalDate(end);
        editEndTime = formatLocalTime(end);
      } else {
        editEndDate = '';
        editEndTime = '';
      }
      editingOriginalStart = session.start_date;
      editingOriginalEnd = session.end_date ?? '';
      editingOriginalStartDate = editStartDate;
      editingOriginalStartTime = editStartTime;
      editingOriginalEndDate = editEndDate;
      editingOriginalEndTime = editEndTime;
      editingValue = '';
    } else if (field === 'comment') {
      editingValue = session.comment ?? '';
    } else {
      editingValue = session.issue_key ?? '';
    }
  }

  function focusEditTrigger(sessionId: string, field: string) {
    const rows = Array.from(document.querySelectorAll<HTMLElement>('tr[data-session-id]'));
    const row = rows.find((element) => element.dataset.sessionId === sessionId);
    row?.querySelector<HTMLElement>(`[data-edit-trigger="${field}"]`)?.focus();
  }

  function cancelEditingCell(restoreFocus = true) {
    if (cellSaving) return;
    const current = editingCell;
    editingCell = null;
    cellError = null;
    editingValue = '';
    editStartDate = '';
    editStartTime = '';
    editEndDate = '';
    editEndTime = '';
    if (restoreFocus && current) {
      void tick().then(() => focusEditTrigger(current.sessionId, current.field));
    }
  }

  function handleInlineWindowKeydown(event: KeyboardEvent) {
    if (!editingCell || event.key !== 'Escape' || event.defaultPrevented) {
      return;
    }
    const editor = inlineEditorEl;
    const target = event.target;
    if (!editor || !(target instanceof Node) || !editor.contains(target)) {
      return;
    }
    if (
      showEditor ||
      bulkAction !== null ||
      get(hiddenSessionsDrawerOpen) ||
      get(syncDialogOpen)
    ) {
      return;
    }
    event.preventDefault();
    cancelEditingCell();
  }

  function setCellError(sessionId: string, field: string, message: string) {
    cellError = { sessionId, field, message };
  }

  async function finishCellUpdate(sessionId: string, warnings: string[], field: string) {
    await emit('session-updated', { sessionId });
    if (warnings.length > 0) {
      pushToast(`Saved with warnings: ${warnings.join('; ')}`, 'info');
    }
    cancelEditingCell(false);
    await loadSessions();
    void tick().then(() => focusEditTrigger(sessionId, field));
    setTimeout(() => scrollToSession(sessionId), 100);
  }

  async function saveStartCell(session: TaskSession) {
    if (cellSaving) return;
    cellError = null;
    if (!editStartDate || !editStartTime) {
      setCellError(session.id, 'start', 'Start date and time are required.');
      return;
    }
    const start = parseDateTime(editStartDate, editStartTime);
    if (!start) {
      setCellError(session.id, 'start', 'Enter a valid start date and time.');
      return;
    }
    const isActive = session.end_date === null;
    const hasEndDate = editEndDate.trim() !== '';
    const hasEndTime = editEndTime.trim() !== '';
    if (!isActive && hasEndDate !== hasEndTime) {
      setCellError(session.id, 'start', 'Enter both end date and time, or leave both empty.');
      return;
    }
    if (!isActive && (!hasEndDate || !hasEndTime)) {
      setCellError(session.id, 'start', 'End date and time are required.');
      return;
    }
    let end: Date | null = null;
    if (!isActive && hasEndDate && hasEndTime) {
      end = parseDateTime(editEndDate, editEndTime);
      if (!end) {
        setCellError(session.id, 'start', 'Enter a valid end date and time.');
        return;
      }
      if (end.getTime() <= start.getTime()) {
        setCellError(session.id, 'start', 'End must be after start.');
        return;
      }
    }

    const startUnchanged =
      editStartDate === editingOriginalStartDate && editStartTime === editingOriginalStartTime;
    const startIso = startUnchanged ? editingOriginalStart : start.toISOString();
    const endUnchanged =
      hasEndDate &&
      editEndDate === editingOriginalEndDate &&
      editEndTime === editingOriginalEndTime &&
      editingOriginalEnd !== '';
    let endIso: string | null;
    if (isActive || !hasEndDate) {
      endIso = null;
    } else if (endUnchanged) {
      endIso = editingOriginalEnd;
    } else {
      endIso = end ? end.toISOString() : null;
    }

    cellSaving = true;
    try {
      const warnings = await api.updateSession(
        session.id,
        startIso,
        endIso,
        session.issue_key || null,
        session.comment || null
      );
      cellSaving = false;
      await finishCellUpdate(session.id, warnings, 'start');
    } catch (e) {
      cellSaving = false;
      setCellError(session.id, 'start', `Failed to update session: ${errorMessage(e)}`);
    }
  }

  async function saveCommentCell(session: TaskSession) {
    if (cellSaving) return;
    cellError = null;
    const comment = editingValue.trim() ? editingValue.trim() : null;
    cellSaving = true;
    try {
      const warnings = await api.updateSession(
        session.id,
        session.start_date,
        session.end_date,
        session.issue_key || null,
        comment
      );
      cellSaving = false;
      await finishCellUpdate(session.id, warnings, 'comment');
    } catch (e) {
      cellSaving = false;
      setCellError(session.id, 'comment', `Failed to update comment: ${errorMessage(e)}`);
    }
  }

  async function saveIssueCell(session: TaskSession) {
    if (cellSaving) return;
    cellError = null;
    const issueKey = editingValue.trim();
    cellSaving = true;
    try {
      let warnings: string[] = [];
      if (issueKey) {
        warnings = await api.assignIssueToSession(session.id, issueKey);
      } else {
        warnings = await api.updateSession(
          session.id,
          session.start_date,
          session.end_date,
          null,
          session.comment || null
        );
      }
      cellSaving = false;
      await finishCellUpdate(session.id, warnings, 'issue');
    } catch (e) {
      cellSaving = false;
      setCellError(session.id, 'issue', `Failed to update issue key: ${errorMessage(e)}`);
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

  function formatDateOnly(dateStr: string | null): string {
    if (!dateStr) return '';
    const date = new Date(dateStr);
    if (Number.isNaN(date.getTime())) return dateStr;
    return new Intl.DateTimeFormat(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
    }).format(date);
  }

  function formatTime(dateStr: string | null): string {
    if (!dateStr) return '';
    const date = new Date(dateStr);
    if (Number.isNaN(date.getTime())) return '';
    return new Intl.DateTimeFormat(undefined, {
      hour: '2-digit',
      minute: '2-digit',
      hour12: !use24Hour,
    }).format(date);
  }

  function endTimeLabel(session: TaskSession): string {
    if (session.end_date) return `to ${formatTime(session.end_date)}`;
    if (session.in_progress) return 'running';
    return 'no end time';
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

  function plural(count: number, singular: string, pluralForm = `${singular}s`): string {
    return `${count} ${count === 1 ? singular : pluralForm}`;
  }

  const selectedGroups = $derived(splitSelectedSessions(sessions, selectedIds));
  const deleteTargetGroups = $derived(splitSelectedSessions(sessions, bulkTargetIds));

  const deleteDialogTitle = $derived(
    bulkAction === 'remove' ? 'Remove from this app?' : 'Delete from Jira?'
  );
  const deleteDialogConfirmLabel = $derived(
    bulkAction === 'remove' ? 'Remove from this app' : 'Delete from Jira'
  );
  const deleteDialogMessage = $derived.by(() => {
    if (bulkAction === 'remove') {
      const count = bulkTargetIds.length;
      return `Remove ${plural(count, 'session')} from this app?\nRemoves from this app only; Jira is not changed.`;
    }
    if (bulkAction === 'jira') {
      const { mirrors, drafts } = deleteTargetGroups;
      const lines = [
        'Permanently deletes linked worklogs in Jira. Cannot be undone.',
        '',
        `Jira worklogs (${mirrors.length}):`,
        ...mirrors.map(
          (session) =>
            `• ${session.issue_key || '(no issue key)'} — ${formatDateOnly(session.start_date)} — ${formatDurationSeconds(sessionDurationSeconds(session))}`
        ),
      ];
      if (drafts.length > 0) {
        lines.push(
          '',
          `${plural(drafts.length, 'draft session')} ${drafts.length === 1 ? 'has' : 'have'} no Jira worklog and will be removed from this app only.`
        );
      }
      return lines.join('\n');
    }
    return '';
  });

  function requestBulkAction(action: 'remove' | 'jira') {
    if (selectedIds.size === 0 || deleting) return;
    if (action === 'jira' && !get(preferences).confirmJiraDelete) {
      // Skipping confirmation is only safe for pure mirror selections; mixed
      // selections also remove local drafts, which must be confirmed.
      const { drafts } = splitSelectedSessions(sessions, selectedIds);
      if (drafts.length === 0) {
        void deleteSelectedFromJiraWithoutConfirm();
        return;
      }
    }
    bulkTargetIds = Array.from(selectedIds);
    bulkError = null;
    bulkAction = action;
  }

  function cancelBulkAction() {
    if (deleting) return;
    bulkAction = null;
    bulkTargetIds = [];
    bulkError = null;
  }

  function clearSelection() {
    selectedIds = new Set();
  }

  function nearestRemainingSessionId(ids: string[]): string | null {
    if (ids.length === 0) return null;
    const firstDeletedId = ids[0];
    const sessionIndex = sessions.findIndex(s => s.id === firstDeletedId);
    if (sessionIndex >= 0) {
      if (sessionIndex + 1 < sessions.length && !ids.includes(sessions[sessionIndex + 1].id)) {
        return sessions[sessionIndex + 1].id;
      }
      if (sessionIndex - 1 >= 0 && !ids.includes(sessions[sessionIndex - 1].id)) {
        return sessions[sessionIndex - 1].id;
      }
    }
    return null;
  }

  function sessionDeleteLabel(id: string): string {
    const session = sessions.find(s => s.id === id);
    if (!session) return id;
    const date = formatDateOnly(session.start_date);
    return session.issue_key ? `${session.issue_key} (${date})` : date || id;
  }

  async function deleteSessionsWithScope(ids: string[], scope: 'local' | 'jira'): Promise<string[]> {
    const errors: string[] = [];
    for (const id of ids) {
      try {
        await api.deleteSession(id, scope);
      } catch (e) {
        errors.push(`${sessionDeleteLabel(id)}: ${errorMessage(e)}`);
      }
    }
    return errors;
  }

  async function refreshAfterDelete(): Promise<void> {
    await loadSessions();
  }

  function focusSessionRow(sessionId: string) {
    const row = document.querySelector<HTMLElement>(`tr[data-session-id="${sessionId}"]`);
    row?.querySelector<HTMLElement>('input[type="checkbox"], [data-edit-trigger]')?.focus();
  }

  async function finishDelete(nearestSessionId: string | null, message: string): Promise<void> {
    bulkAction = null;
    bulkTargetIds = [];
    bulkError = null;
    selectedIds = new Set();
    await emit('session-updated', { sessionId: null });
    await refreshAfterDelete();
    pushToast(message, 'success');
    if (nearestSessionId) {
      setTimeout(() => {
        scrollToSession(nearestSessionId);
        focusSessionRow(nearestSessionId);
      }, 100);
    }
  }

  async function handleDeleteFailure(errors: string[]): Promise<void> {
    await refreshAfterDelete();
    const remainingIds = new Set(sessions.map(s => s.id));
    bulkTargetIds = bulkTargetIds.filter(id => remainingIds.has(id));
    selectedIds = new Set(Array.from(selectedIds).filter(id => remainingIds.has(id)));
    if (bulkTargetIds.length === 0) {
      bulkAction = null;
      bulkError = null;
      pushToast(`Delete failed: ${errors.join('; ')}`, 'error');
      return;
    }
    if (bulkAction === 'jira') {
      const remaining = splitSelectedSessions(sessions, bulkTargetIds);
      if (remaining.mirrors.length === 0) {
        bulkAction = 'remove';
      }
    }
    bulkError = errors.join('\n');
  }

  async function runBulkDelete(
    action: 'remove' | 'jira',
    ids: string[]
  ): Promise<{ errors: string[]; message: string; nearestSessionId: string | null }> {
    const nearestSessionId = nearestRemainingSessionId(ids);
    const groups = splitSelectedSessions(sessions, ids);
    let errors: string[] = [];
    let message = '';

    if (action === 'remove') {
      errors = await deleteSessionsWithScope(ids, 'local');
      message = `Removed ${plural(ids.length, 'session')} from this app`;
    } else {
      const mirrorIds = groups.mirrors.map(s => s.id);
      const draftIds = groups.drafts.map(s => s.id);
      errors.push(...await deleteSessionsWithScope(mirrorIds, 'jira'));
      if (draftIds.length > 0) {
        errors.push(...await deleteSessionsWithScope(draftIds, 'local'));
      }
      const parts: string[] = [];
      if (groups.mirrors.length > 0) {
        parts.push(`Deleted ${plural(groups.mirrors.length, 'worklog')} from Jira`);
      }
      if (groups.drafts.length > 0) {
        parts.push(`removed ${plural(groups.drafts.length, 'draft')} from this app`);
      }
      message = parts.join(' and ');
    }

    return { errors, message, nearestSessionId };
  }

  async function confirmBulkDelete() {
    if (deleting || !bulkAction) return;
    const action = bulkAction;
    deleting = true;
    bulkError = null;
    try {
      const ids = [...bulkTargetIds];
      const { errors, message, nearestSessionId } = await runBulkDelete(action, ids);
      if (errors.length > 0) {
        await handleDeleteFailure(errors);
        return;
      }
      await finishDelete(nearestSessionId, message);
    } finally {
      deleting = false;
    }
  }

  async function deleteSelectedFromJiraWithoutConfirm() {
    if (deleting) return;
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    deleting = true;
    bulkError = null;
    try {
      const { errors, message, nearestSessionId } = await runBulkDelete('jira', ids);
      if (errors.length > 0) {
        await refreshAfterDelete();
        const remainingIds = new Set(sessions.map(s => s.id));
        selectedIds = new Set(Array.from(selectedIds).filter(id => remainingIds.has(id)));
        pushToast(`Delete failed: ${errors.join('; ')}`, 'error');
        return;
      }
      await finishDelete(nearestSessionId, message);
    } finally {
      deleting = false;
    }
  }

  function openAddModal() {
    editingSession = null;
    showEditor = true;
  }

  function closeEditor() {
    showEditor = false;
    editingSession = null;
  }

  async function handleSessionSaved(saved: TaskSession) {
    showEditor = false;
    editingSession = null;
    await emit('session-updated', { sessionId: saved.id });
    const start = new Date(saved.start_date);
    if (!Number.isNaN(start.getTime())) {
      const weekKey = getWeekStart(start).toISOString().split('T')[0];
      expandedMonths = new Set(expandedMonths).add(weekKey.slice(0, 7));
      expandedWeeks = new Set(expandedWeeks).add(weekKey);
    }
    await loadSessions();
    setTimeout(() => scrollToSession(saved.id), 100);
  }

  function clearFilters() {
    clearSessionFilters();
    selectedIds = new Set();
  }

  function goToTimer() {
    requestStartTimer();
  }

  function goToSettings() {
    window.location.hash = '#/settings';
  }

  function dismissFirstRunCard() {
    try {
      localStorage.setItem(FIRST_RUN_DISMISSED_KEY, 'true');
    } catch {
      // Storage may be unavailable; keep the card dismissed in memory.
    }
    firstRunDismissed = true;
  }

  function closeHiddenDrawer() {
    hiddenSessionsDrawerOpen.set(false);
  }

  async function handleHiddenChanged() {
    await emit('session-updated', { sessionId: null });
    await loadSessions();
  }

  const filteredSessions = $derived(
    filterSessions(sessions, { query: $sessionSearchQuery, filter: $sessionFilter })
  );
  const visibleWeeks = $derived(groupSessionsByWeek(filteredSessions));
  const visibleMonths = $derived(groupWeeksByMonth(visibleWeeks));
  const hasActiveFilter = $derived(
    $sessionFilter !== 'all' || $sessionSearchQuery.trim() !== ''
  );
  const isMonthExpanded = (monthKey: string) =>
    hasActiveFilter || expandedMonths.has(monthKey);
  const isWeekExpanded = (weekKey: string) => hasActiveFilter || expandedWeeks.has(weekKey);
  const showFirstRun = $derived(
    !loading &&
      !error &&
      sessions.length === 0 &&
      jiraConfigured === false &&
      !firstRunDismissed
  );

</script>

{#snippet pencilIcon()}
  <svg class="pencil" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
    <path d="M12 20h9" />
    <path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4Z" />
  </svg>
{/snippet}

<svelte:window onkeydown={handleInlineWindowKeydown} />

<div class="sessions-view">
  <div class="content">
    {#if selectedIds.size > 0}
      <div class="bulk-bar" role="region" aria-label="Bulk actions">
        <span class="bulk-count" aria-live="polite">{selectedIds.size} selected</span>
        <div class="bulk-actions">
          <button
            type="button"
            class="btn btn-secondary"
            onclick={() => requestBulkAction('remove')}
          >
            Remove from this app
          </button>
          <button
            type="button"
            class="btn btn-danger"
            disabled={selectedGroups.mirrors.length === 0}
            aria-describedby={selectedGroups.mirrors.length === 0 ? 'bulk-jira-hint' : undefined}
            title={selectedGroups.mirrors.length === 0
              ? 'Drafts are not in Jira'
              : 'Permanently delete linked worklogs from Jira'}
            onclick={() => requestBulkAction('jira')}
          >
            Delete from Jira…
          </button>
          {#if selectedGroups.mirrors.length === 0}
            <span id="bulk-jira-hint" class="bulk-hint">Drafts are not in Jira</span>
          {/if}
          <button type="button" class="btn btn-secondary" onclick={clearSelection}>
            Clear
          </button>
        </div>
      </div>
    {/if}

    {#if loading && sessions.length === 0}
      <div class="table-container" aria-busy="true">
        <table class="sessions-table" aria-label="Sessions">
          <thead>
            <tr>
              <th class="col-select" scope="col"><span class="sr-only">Select</span></th>
              <th class="col-start" scope="col">Start</th>
              <th class="col-issue" scope="col">Issue / tag</th>
              <th class="col-comment" scope="col">Comment</th>
              <th class="col-duration" scope="col">Duration</th>
              <th class="col-status" scope="col">Sync status</th>
            </tr>
          </thead>
          <tbody>
            {#each Array(5) as _, index (index)}
              <tr class="skeleton-row" aria-hidden="true">
                <td class="col-select"><span class="skeleton skeleton-box"></span></td>
                <td class="col-start">
                  <span class="skeleton skeleton-line wide"></span>
                  <span class="skeleton skeleton-line short"></span>
                </td>
                <td class="col-issue"><span class="skeleton skeleton-line wide"></span></td>
                <td class="col-comment"><span class="skeleton skeleton-line wide"></span></td>
                <td class="col-duration"><span class="skeleton skeleton-line short"></span></td>
                <td class="col-status"><span class="skeleton skeleton-pill"></span></td>
              </tr>
            {/each}
          </tbody>
        </table>
        <span class="sr-only" role="status">Loading sessions…</span>
      </div>
    {:else if error && sessions.length === 0}
      <div class="state-panel" role="alert">
        <p class="state-title">Couldn't load sessions</p>
        <p class="state-detail">{error}</p>
        <div class="state-actions">
          <button type="button" class="btn btn-primary" onclick={() => void loadSessions()}>
            Retry
          </button>
        </div>
      </div>
    {:else if sessions.length === 0}
      {#if showFirstRun}
        <FirstRunCard onConnect={goToSettings} onUseLocally={dismissFirstRunCard} />
      {:else}
        <div class="state-panel">
          <p class="state-title">No sessions yet</p>
          <p class="state-detail">
            {#if firstRunDismissed && jiraConfigured === false}
              Sessions without a Jira issue stay as local drafts on this computer until you connect
              Jira.
            {:else}
              Start a timer or use Add session in the title bar to get started.
            {/if}
          </p>
          <div class="state-actions">
            <button type="button" class="btn btn-primary" onclick={goToTimer}>Start timer</button>
          </div>
        </div>
      {/if}
    {:else}
      {#if error}
        <div class="inline-error" role="alert">
          <span>{error}</span>
          <button type="button" class="btn btn-secondary" onclick={() => void loadSessions()}>
            Retry
          </button>
        </div>
      {/if}

      {#if filteredSessions.length === 0}
        <div class="state-panel">
          <p class="state-title">No matching sessions</p>
          <p class="state-detail">Try a different search or filter.</p>
          <div class="state-actions">
            <button type="button" class="btn btn-secondary" onclick={clearFilters}>
              Clear search and filters
            </button>
          </div>
        </div>
      {:else}
        <div class="table-container">
          <table class="sessions-table" aria-label="Sessions">
            <colgroup>
              <col class="col-select" />
              <col class="col-start" />
              <col class="col-issue" />
              <col class="col-comment" />
              <col class="col-duration" />
              <col class="col-status" />
            </colgroup>
            <tbody>
              {#each visibleMonths as month (month.monthKey)}
                <tr class="month-header">
                  <td colspan="6">
                    <button
                      type="button"
                      class="month-header-button"
                      aria-expanded={isMonthExpanded(month.monthKey)}
                      onclick={() => toggleMonth(month.monthKey)}
                    >
                      <span class="month-toggle" aria-hidden="true">
                        {isMonthExpanded(month.monthKey) ? '▼' : '▶'}
                      </span>
                      <span class="month-label">{month.monthLabel}</span>
                      <span class="month-stats">
                        {month.weeks.length} {month.weeks.length === 1 ? 'week' : 'weeks'} · {month.sessionCount} sessions · {formatHours(month.totalDuration)}
                      </span>
                    </button>
                  </td>
                </tr>
                {#if isMonthExpanded(month.monthKey)}
                  {#each month.weeks as week (week.weekKey)}
                    <tr class="week-header">
                      <td colspan="6">
                        <button
                          type="button"
                          class="week-header-button"
                          aria-expanded={isWeekExpanded(week.weekKey)}
                          onclick={() => toggleWeek(week.weekKey)}
                        >
                          <span class="week-toggle" aria-hidden="true">
                            {isWeekExpanded(week.weekKey) ? '▼' : '▶'}
                          </span>
                          <span class="week-label">{week.weekLabel}</span>
                          <span class="week-stats">
                            {week.sessions.length} sessions · {formatHours(week.totalDuration)}
                          </span>
                        </button>
                      </td>
                    </tr>
                    {#if isWeekExpanded(week.weekKey)}
                  <tr class="column-header-row">
                    <th class="col-select" scope="col"><span class="sr-only">Select</span></th>
                    <th class="col-start" scope="col">Start</th>
                    <th class="col-issue" scope="col">Issue / tag</th>
                    <th class="col-comment" scope="col">Comment</th>
                    <th class="col-duration" scope="col">Duration</th>
                    <th class="col-status" scope="col">Sync status</th>
                  </tr>
                  {#each week.sessions as session (session.id)}
                    <tr
                      class={{ selected: selectedIds.has(session.id) }}
                      data-session-id={session.id}
                    >
                      <td class="col-select">
                        <input
                          type="checkbox"
                          checked={selectedIds.has(session.id)}
                          aria-label={`Select session ${session.issue_key || formatDateOnly(session.start_date)}`}
                          onchange={() => toggleSelection(session.id)}
                        />
                      </td>
                      <td class="col-start">
                        {#if editingCell?.sessionId === session.id && editingCell.field === 'start'}
                          <form
                            bind:this={inlineEditorEl}
                            class="inline-editor start-editor"
                            onsubmit={(event) => {
                              event.preventDefault();
                              void saveStartCell(session);
                            }}
                          >
                            <div class="inline-field">
                              <label class="sr-only" for={`edit-start-date-${session.id}`}>
                                Start date
                              </label>
                              <input
                                id={`edit-start-date-${session.id}`}
                                class="input inline-input date-input"
                                type="date"
                                bind:value={editStartDate}
                              />
                              <label class="sr-only" for={`edit-start-time-${session.id}`}>
                                Start time
                              </label>
                              <input
                                id={`edit-start-time-${session.id}`}
                                class="input inline-input time-input"
                                type="time"
                                bind:value={editStartTime}
                              />
                            </div>
                            <div class="inline-field">
                              <label class="sr-only" for={`edit-end-date-${session.id}`}>
                                End date (optional)
                              </label>
                              <input
                                id={`edit-end-date-${session.id}`}
                                class="input inline-input date-input"
                                type="date"
                                bind:value={editEndDate}
                                disabled={!session.end_date}
                              />
                              <label class="sr-only" for={`edit-end-time-${session.id}`}>
                                End time (optional)
                              </label>
                              <input
                                id={`edit-end-time-${session.id}`}
                                class="input inline-input time-input"
                                type="time"
                                bind:value={editEndTime}
                                disabled={!session.end_date}
                              />
                            </div>
                            <div class="inline-actions">
                              <button
                                type="submit"
                                class="btn btn-primary btn-xs"
                                disabled={cellSaving}
                              >
                                {cellSaving ? 'Saving…' : 'Save'}
                              </button>
                              <button
                                type="button"
                                class="btn btn-secondary btn-xs"
                                disabled={cellSaving}
                                onclick={() => cancelEditingCell()}
                              >
                                Cancel
                              </button>
                            </div>
                            {#if cellError?.sessionId === session.id && cellError.field === 'start'}
                              <p class="cell-error" role="alert">{cellError.message}</p>
                            {/if}
                          </form>
                        {:else}
                          <button
                            type="button"
                            class="cell-edit-trigger start-trigger"
                            data-edit-trigger="start"
                            aria-label={`Edit time for ${session.issue_key || 'session'}`}
                            onclick={() => startEditingCell(session, 'start')}
                            ondblclick={() => startEditingCell(session, 'start')}
                          >
                            <span class="cell-stack">
                              <span class="start-date">{formatDateOnly(session.start_date)}</span>
                              <span class="start-time">{formatTime(session.start_date)}</span>
                              <span
                                class={{ 'end-time': true, running: session.in_progress && !session.end_date }}
                              >
                                {endTimeLabel(session)}
                              </span>
                            </span>
                            {@render pencilIcon()}
                          </button>
                        {/if}
                      </td>
                      <td class="col-issue">
                        {#if editingCell?.sessionId === session.id && editingCell.field === 'issue'}
                          <form
                            bind:this={inlineEditorEl}
                            class="inline-editor issue-editor"
                            onsubmit={(event) => {
                              event.preventDefault();
                              void saveIssueCell(session);
                            }}
                          >
                            <div class="inline-field">
                              <label class="sr-only" for={`edit-issue-${session.id}`}>
                                Issue key
                              </label>
                              <IssueInput
                                id={`edit-issue-${session.id}`}
                                bind:value={editingValue}
                                inputClass="input inline-input"
                                placeholder="PROJ-123"
                                disabled={cellSaving}
                              />
                            </div>
                            <div class="inline-actions">
                              <button
                                type="submit"
                                class="btn btn-primary btn-xs"
                                disabled={cellSaving}
                              >
                                {cellSaving ? 'Saving…' : 'Save'}
                              </button>
                              <button
                                type="button"
                                class="btn btn-secondary btn-xs"
                                disabled={cellSaving}
                                onclick={() => cancelEditingCell()}
                              >
                                Cancel
                              </button>
                            </div>
                            {#if cellError?.sessionId === session.id && cellError.field === 'issue'}
                              <p class="cell-error" role="alert">{cellError.message}</p>
                            {/if}
                          </form>
                        {:else}
                          <div class="tags">
                            {#if session.issue_key}
                              <button
                                type="button"
                                class="tag issue-tag"
                                data-edit-trigger="issue"
                                style={tagStyle(session.issue_key)}
                                aria-label={`Edit issue ${session.issue_key}`}
                                onclick={() => startEditingCell(session, 'issue')}
                                ondblclick={() => startEditingCell(session, 'issue')}
                              >
                                <span class="tag-text">{session.issue_key}</span>
                                {@render pencilIcon()}
                              </button>
                            {:else}
                              <button
                                type="button"
                                class="tag no-issue-tag"
                                data-edit-trigger="issue"
                                aria-label="Assign issue"
                                onclick={() => startEditingCell(session, 'issue')}
                                ondblclick={() => startEditingCell(session, 'issue')}
                              >
                                + Assign issue
                              </button>
                            {/if}
                            {#each session.time_codes as tc (tc.id)}
                              <span class="tag tag-secondary">{tc.name}</span>
                            {/each}
                          </div>
                        {/if}
                      </td>
                      <td class="col-comment">
                        {#if editingCell?.sessionId === session.id && editingCell.field === 'comment'}
                          <form
                            bind:this={inlineEditorEl}
                            class="inline-editor comment-editor"
                            onsubmit={(event) => {
                              event.preventDefault();
                              void saveCommentCell(session);
                            }}
                          >
                            <div class="inline-field">
                              <label class="sr-only" for={`edit-comment-${session.id}`}>
                                Comment
                              </label>
                              <input
                                id={`edit-comment-${session.id}`}
                                class="input inline-input"
                                type="text"
                                bind:value={editingValue}
                                placeholder="What did you work on?"
                              />
                            </div>
                            <div class="inline-actions">
                              <button
                                type="submit"
                                class="btn btn-primary btn-xs"
                                disabled={cellSaving}
                              >
                                {cellSaving ? 'Saving…' : 'Save'}
                              </button>
                              <button
                                type="button"
                                class="btn btn-secondary btn-xs"
                                disabled={cellSaving}
                                onclick={() => cancelEditingCell()}
                              >
                                Cancel
                              </button>
                            </div>
                            {#if cellError?.sessionId === session.id && cellError.field === 'comment'}
                              <p class="cell-error" role="alert">{cellError.message}</p>
                            {/if}
                          </form>
                        {:else}
                          <button
                            type="button"
                            class="cell-edit-trigger comment-trigger"
                            data-edit-trigger="comment"
                            aria-label={`Edit comment${session.comment ? `: ${session.comment}` : ''}`}
                            onclick={() => startEditingCell(session, 'comment')}
                            ondblclick={() => startEditingCell(session, 'comment')}
                          >
                            <span class={{ 'cell-text': true, placeholder: !session.comment }}>
                              {session.comment || 'Add comment'}
                            </span>
                            {@render pencilIcon()}
                          </button>
                        {/if}
                      </td>
                      <td class="col-duration">
                        {formatDurationSeconds(sessionDurationSeconds(session))}
                      </td>
                      <td class="col-status">
                        <SyncStatusPill {session} />
                      </td>
                        </tr>
                      {/each}
                    {/if}
                  {/each}
                {/if}
              {/each}
            </tbody>
          </table>
        </div>
      {/if}
    {/if}
  </div>

  <div class="footer">
    <span class="entry-count">
      {#if refreshing}
        <span class="spinner" aria-hidden="true"></span>
      {/if}
      {#if hasActiveFilter}
        {filteredSessions.length} of {sessions.length} entries
      {:else}
        {sessions.length} entries
      {/if}
    </span>

    <span>{selectedIds.size} items selected</span>
  </div>

  <ConfirmDialog
    show={bulkAction !== null}
    title={deleteDialogTitle}
    message={deleteDialogMessage}
    confirmLabel={deleteDialogConfirmLabel}
    destructive={bulkAction === 'jira'}
    busy={deleting}
    error={bulkError ?? undefined}
    onConfirm={() => void confirmBulkDelete()}
    onCancel={cancelBulkAction}
  />

  <SessionEditor
    show={showEditor}
    session={editingSession}
    onSaved={(saved) => void handleSessionSaved(saved)}
    onCancel={closeEditor}
  />

  <HiddenSessionsDrawer
    show={$hiddenSessionsDrawerOpen}
    onClose={closeHiddenDrawer}
    onChanged={() => void handleHiddenChanged()}
  />
</div>

<style>
  .sessions-view {
    display: flex;
    flex-direction: column;
    flex: 1;
    height: 100%;
    min-height: 0;
    min-width: 0;
    background: var(--bg-primary);
  }

  .content {
    flex: 1;
    overflow-y: scroll;
    overflow-x: auto;
    min-height: 0;
    min-width: 0;
    scrollbar-gutter: stable;
  }

  .bulk-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-2) var(--space-4);
    background: var(--accent-soft);
    border-bottom: 1px solid var(--accent);
    color: var(--text);
    font-size: var(--text-sm);
  }

  .bulk-count {
    font-weight: 600;
  }

  .bulk-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }

  .bulk-actions .btn {
    min-height: 32px;
    padding: var(--space-1) var(--space-3);
    font-size: var(--text-xs);
  }

  .bulk-hint {
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .table-container {
    width: 100%;
    min-height: 100%;
  }

  .sessions-table {
    width: 100%;
    border-collapse: collapse;
    background: var(--surface);
    table-layout: fixed;
  }

  .sessions-table thead {
    position: sticky;
    top: 0;
    z-index: 2;
    background: var(--surface-muted);
  }

  .sessions-table th {
    padding: var(--space-2) var(--space-3);
    text-align: left;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.5px;
    color: var(--text-muted);
    border-bottom: 1px solid var(--border);
  }

  .sessions-table .column-header-row th {
    padding-top: var(--space-1);
    padding-bottom: var(--space-1);
    background: var(--surface);
    font-size: 10px;
  }

  .sessions-table td {
    padding: var(--space-2) var(--space-3);
    vertical-align: middle;
    font-size: var(--text-sm);
    color: var(--text);
    border-bottom: 1px solid var(--border);
  }

  .sessions-table .col-select { width: 60px; }
  .sessions-table th.col-select,
  .sessions-table td.col-select {
    padding-left: 32px;
  }
  .sessions-table tbody tr[data-session-id] td.col-select {
    position: relative;
  }
  .sessions-table tbody tr[data-session-id] td.col-select::before {
    content: '';
    position: absolute;
    left: 20px;
    top: 0;
    bottom: 0;
    width: 1px;
    background: var(--border);
  }
  .sessions-table .col-start { width: 170px; }
  .sessions-table .col-issue { width: 190px; }
  .sessions-table .col-comment { width: auto; }
  .sessions-table .col-duration { width: 96px; white-space: nowrap; }
  .sessions-table .col-status { width: 140px; }

  .sessions-table tbody tr:not(.month-header):not(.week-header):not(.column-header-row):hover {
    background: var(--surface-muted);
  }

  .sessions-table tr.selected {
    background: var(--accent-soft);
  }

  .sessions-table input[type="checkbox"] {
    cursor: pointer;
    accent-color: var(--accent);
  }

  .month-header td,
  .week-header td {
    padding: 0 !important;
  }

  .month-header-button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-3);
    border: none;
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    color: var(--text);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color 150ms ease;
  }

  .month-header-button:active {
    transform: none;
  }

  .month-header-button:hover {
    background: var(--surface-hover);
  }

  .month-header-button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .month-toggle {
    display: inline-block;
    width: 14px;
    font-size: 10px;
    color: var(--text-muted);
  }

  .month-label {
    font-size: var(--text-base);
    font-weight: 700;
    color: var(--text);
  }

  .month-stats {
    font-size: var(--text-xs);
    color: var(--text-muted);
    white-space: nowrap;
  }

  .week-header-button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-6);
    border: none;
    background: var(--surface-muted);
    color: var(--text);
    font-family: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color 150ms ease;
  }

  .week-header-button:active {
    transform: none;
  }

  .week-header-button:hover {
    background: var(--surface-hover);
  }

  .week-header-button:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .week-toggle {
    display: inline-block;
    width: 14px;
    font-size: 10px;
    color: var(--text-muted);
  }

  .week-label {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .week-stats {
    font-size: var(--text-xs);
    font-weight: 400;
    color: var(--text-muted);
  }

  .cell-edit-trigger {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--space-2);
    width: 100%;
    min-height: 32px;
    padding: var(--space-1);
    margin: calc(var(--space-1) * -1);
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: inherit;
    font-family: inherit;
    font-size: inherit;
    text-align: left;
    cursor: pointer;
  }

  .cell-edit-trigger:hover {
    background: var(--surface-hover);
    border-color: var(--border);
  }

  .cell-edit-trigger:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .cell-edit-trigger .pencil,
  .issue-tag .pencil {
    flex-shrink: 0;
    opacity: 0;
    color: var(--text-muted);
    transition: opacity 120ms ease;
  }

  .issue-tag .pencil {
    position: absolute;
    right: var(--space-2);
    pointer-events: none;
  }

  .cell-edit-trigger:hover .pencil,
  .cell-edit-trigger:focus-visible .pencil,
  .issue-tag:hover .pencil,
  .issue-tag:focus-visible .pencil {
    opacity: 1;
  }

  .cell-stack {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }

  .start-date {
    color: var(--text);
    white-space: nowrap;
  }

  .start-time {
    color: var(--text-muted);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }

  .end-time {
    color: var(--text-faint);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }

  .end-time.running {
    color: var(--success);
  }

  .cell-text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .cell-text.placeholder {
    color: var(--text-faint);
  }

  .inline-editor {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }

  .inline-field {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    align-items: center;
  }

  .inline-input {
    min-height: 32px;
    padding: var(--space-1) var(--space-2);
    font-size: var(--text-xs);
    flex: 1 1 110px;
    min-width: 0;
  }

  .date-input,
  .time-input {
    flex: 0 1 120px;
  }

  .time-input {
    flex-basis: 84px;
  }

  .inline-actions {
    display: flex;
    gap: var(--space-1);
  }

  .btn-xs {
    min-height: 32px;
    padding: 2px var(--space-2);
    font-size: var(--text-xs);
  }

  .cell-error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1);
    align-items: center;
  }

  .tag {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-1);
    max-width: 160px;
    min-height: 22px;
    padding: 0 var(--space-2);
    border: none;
    border-radius: 999px;
    background: var(--surface-muted);
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--border);
    font-family: inherit;
    font-size: var(--text-xs);
    font-weight: 500;
    line-height: 1;
  }

  .tag-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag-secondary {
    background: transparent;
    color: var(--text-muted);
    box-shadow: inset 0 0 0 1px var(--border);
  }

  .issue-tag {
    position: relative;
    min-height: 32px;
    cursor: pointer;
  }

  .issue-tag:hover {
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }

  .issue-tag:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .no-issue-tag {
    min-height: 32px;
    background: transparent;
    color: var(--text-muted);
    box-shadow: none;
    border: 1px dashed var(--border-strong);
    cursor: pointer;
  }

  .no-issue-tag:hover {
    background: var(--surface-hover);
    color: var(--text);
  }

  .no-issue-tag:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .state-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    min-height: 240px;
    padding: var(--space-6) var(--space-4);
    text-align: center;
    color: var(--text-muted);
  }

  .state-title {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
    color: var(--text);
  }

  .state-detail {
    margin: 0;
    max-width: 420px;
    font-size: var(--text-sm);
    color: var(--text-muted);
    overflow-wrap: anywhere;
  }

  .state-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }

  .inline-error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    margin: var(--space-3) var(--space-4) 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
  }

  .skeleton-row td {
    padding-top: var(--space-3);
    padding-bottom: var(--space-3);
  }

  .skeleton {
    display: inline-block;
    border-radius: var(--radius-sm);
    background: var(--surface-hover);
    animation: skeleton-pulse 1.4s ease-in-out infinite;
  }

  .skeleton-box {
    width: 16px;
    height: 16px;
  }

  .skeleton-line {
    display: block;
    height: 10px;
    margin: 3px 0;
  }

  .skeleton-line.wide { width: 80%; }
  .skeleton-line.short { width: 45%; }

  .skeleton-pill {
    width: 92px;
    height: 22px;
    border-radius: 999px;
  }

  @keyframes skeleton-pulse {
    0%, 100% { opacity: 0.55; }
    50% { opacity: 1; }
  }

  @media (prefers-reduced-motion: reduce) {
    .skeleton {
      animation: none;
    }
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }

  .footer {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    background: var(--surface-muted);
    border-top: 1px solid var(--border);
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  /* Highlight flash effect for focused row */
  :global(tr.highlight-flash) {
    animation: flash 1.5s ease-in-out;
  }

  @keyframes flash {
    0%, 100% { background-color: transparent; }
    50% { background-color: rgba(0, 122, 255, 0.2); }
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

</style>


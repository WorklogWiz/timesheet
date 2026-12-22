<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { get } from 'svelte/store';
  import { api } from '../lib/api';
  import { preferences } from '../lib/stores';
  import { getTagStyle } from '../lib/tagColor';
  import { theme } from '../lib/theme';
  import type { TaskSession } from '../lib/types';
  import SessionEditor from '../components/SessionEditor.svelte';
  import Modal from '../components/Modal.svelte';
  import { emit, listen } from '@tauri-apps/api/event';
  import {
    formatDurationSeconds,
    formatSessionTimeRange,
    getSessionSyncState,
    getSyncDescription,
    getSyncLabel,
    sessionDurationSeconds,
  } from '../lib/sessionStatus';
  import {
    getSessionBlockPosition,
    getSessionRangeFromOffset,
    getWeekStart,
    HOUR_HEIGHT,
    WORK_END_HOUR,
    WORK_START_HOUR,
  } from '../lib/week';
  import {
    goToToday,
    realignWeekStart,
    shiftWeek,
    weekNavigationToken,
    weekScrollMode,
    weekStart,
  } from '../lib/weekNavigation';

  interface Props {
    visible?: boolean;
  }

  let { visible = true }: Props = $props();

  let sessions: TaskSession[] = $state([]);
  let activeTimer: TaskSession | null = null;
  const currentWeekStart = $derived($weekStart);
  let loading = $state(true);
  let calendarContainer: HTMLElement | null = $state(null);
  const hours = Array.from({ length: 24 }, (_, i) => i);
  let savedScrollPosition = 0; // Store scroll position when navigating weeks
  let lastVisibleScroll = 0;
  let pendingScroll: 'working-hours' | 'restore' | null = 'working-hours';
  let now = $state(new Date());

  let wasVisible = $state(false);
  $effect(() => {
    if (visible === wasVisible) return;
    if (visible) {
      wasVisible = true;
      void tick().then(() => {
        if (!visible || !calendarContainer) return;
        if (pendingScroll !== null) {
          applyPendingScroll();
        } else if (lastVisibleScroll > 0) {
          calendarContainer.scrollTop = lastVisibleScroll;
        }
      });
    } else {
      wasVisible = false;
    }
  });

  function handleCalendarScroll(event: Event) {
    if (!visible) return;
    const el = event.currentTarget as HTMLElement | null;
    if (el) {
      lastVisibleScroll = el.scrollTop;
    }
  }

  // Shared session editor state
  let showEditor = $state(false);
  let editorSession = $state<TaskSession | null>(null);
  let editorPrefill = $state<{ start: string; end: string } | null>(null);

  const use24Hour = $derived($preferences.use24HourFormat);
  const firstDayOfWeek = $derived($preferences.firstDayOfWeek);
  const SHOW_WEEKENDS_KEY = 'weekShowWeekends';
  let showWeekends = $state(loadShowWeekends());

  function loadShowWeekends(): boolean {
    if (typeof window === 'undefined') return false;
    try {
      return localStorage.getItem(SHOW_WEEKENDS_KEY) === 'true';
    } catch {
      return false;
    }
  }

  function toggleShowWeekends(event: Event) {
    showWeekends = (event.currentTarget as HTMLInputElement).checked;
    try {
      localStorage.setItem(SHOW_WEEKENDS_KEY, String(showWeekends));
    } catch {
      // Presentation-only preference; keep in-memory state if storage is unavailable.
    }
  }

  interface WorkingHours {
    start: number;
    end: number;
  }

  const WORKING_HOURS_KEY = 'weekWorkingHours';
  const DEFAULT_WORKING_HOURS: WorkingHours = {
    start: WORK_START_HOUR,
    end: WORK_END_HOUR,
  };
  const START_HOUR_OPTIONS = Array.from({ length: 23 }, (_, i) => i);
  const END_HOUR_OPTIONS = Array.from({ length: 23 }, (_, i) => i + 1);

  function isValidWorkingHours(value: unknown): value is WorkingHours {
    if (typeof value !== 'object' || value === null) return false;
    const candidate = value as Partial<WorkingHours>;
    return (
      Number.isInteger(candidate.start) &&
      Number.isInteger(candidate.end) &&
      candidate.start! >= 0 &&
      candidate.end! <= 23 &&
      candidate.end! > candidate.start!
    );
  }

  function loadWorkingHours(): WorkingHours {
    if (typeof window === 'undefined') return DEFAULT_WORKING_HOURS;
    try {
      const raw = localStorage.getItem(WORKING_HOURS_KEY);
      if (!raw) return DEFAULT_WORKING_HOURS;
      const parsed: unknown = JSON.parse(raw);
      return isValidWorkingHours(parsed) ? parsed : DEFAULT_WORKING_HOURS;
    } catch {
      return DEFAULT_WORKING_HOURS;
    }
  }

  let workingHours = $state<WorkingHours>(loadWorkingHours());
  let showWorkingHoursEditor = $state(false);
  let workingStartInput = $state(DEFAULT_WORKING_HOURS.start);
  let workingEndInput = $state(DEFAULT_WORKING_HOURS.end);
  let workingHoursError = $state<string | null>(null);

  function openWorkingHoursEditor() {
    workingStartInput = workingHours.start;
    workingEndInput = workingHours.end;
    workingHoursError = null;
    showWorkingHoursEditor = true;
  }

  function closeWorkingHoursEditor() {
    showWorkingHoursEditor = false;
    workingHoursError = null;
  }

  function saveWorkingHours() {
    if (!Number.isInteger(workingStartInput) || !Number.isInteger(workingEndInput) || workingEndInput <= workingStartInput) {
      workingHoursError = 'End hour must be after start hour.';
      return;
    }
    workingHours = { start: workingStartInput, end: workingEndInput };
    try {
      localStorage.setItem(WORKING_HOURS_KEY, JSON.stringify(workingHours));
    } catch {
      // Presentation-only preference; keep in-memory state if storage is unavailable.
    }
    closeWorkingHoursEditor();
  }

  let lastFirstDayOfWeek = get(preferences).firstDayOfWeek;
  $effect(() => {
    if (firstDayOfWeek === lastFirstDayOfWeek) return;
    lastFirstDayOfWeek = firstDayOfWeek;
    realignWeekStart();
    void loadSessions();
  });

  let lastNavigationToken = 0;
  $effect(() => {
    const token = $weekNavigationToken;
    if (token === lastNavigationToken) return;
    lastNavigationToken = token;
    const mode = get(weekScrollMode);
    weekScrollMode.set('restore');
    const focusWasInside = calendarContainer?.contains(document.activeElement) ?? false;
    if (calendarContainer) {
      savedScrollPosition = calendarContainer.scrollTop;
    }
    pendingScroll = mode === 'working-hours' ? 'working-hours' : 'restore';
    if (focusWasInside) {
      calendarContainer?.focus({ preventScroll: true });
    }
    void loadSessions();
  });

  const activeTheme = $derived($theme);

  function formatTime(hour: number): string {
    // Create a date with the given hour and use preference for 12/24 hour format
    const date = new Date();
    date.setHours(hour, 0, 0, 0);
    return new Intl.DateTimeFormat(undefined, {
      hour: 'numeric',
      hour12: !use24Hour, // Use preference from store
    }).format(date);
  }

  const weekDays = $derived.by(() => {
    const days: Array<{ date: Date; daySessions: TaskSession[] }> = [];
    for (let offset = 0; offset < 7; offset += 1) {
      const date = new Date(currentWeekStart);
      date.setDate(date.getDate() + offset);
      const dayOfWeek = date.getDay();
      if (!showWeekends && (dayOfWeek === 0 || dayOfWeek === 6)) {
        continue;
      }
      const dateKey = date.toDateString();
      const daySessions = sessions
        .filter((session) => new Date(session.start_date).toDateString() === dateKey)
        .sort((a, b) => new Date(a.start_date).getTime() - new Date(b.start_date).getTime());
      days.push({ date, daySessions });
    }
    return days;
  });

  function applyPendingScroll() {
    if (!calendarContainer) return;
    if (pendingScroll === 'restore' && savedScrollPosition > 0) {
      calendarContainer.scrollTop = savedScrollPosition;
    } else if (pendingScroll === 'working-hours') {
      // Default to the configured working-hours start; each hour is HOUR_HEIGHT pixels.
      calendarContainer.scrollTop = workingHours.start * HOUR_HEIGHT;
    }
    pendingScroll = null;
  }

  function isToday(date: Date): boolean {
    return date.toDateString() === now.toDateString();
  }

  function getSessionDurationLabel(session: TaskSession): string {
    return formatDurationSeconds(sessionDurationSeconds(session, now));
  }

  function getTotalDurationLabel(list: TaskSession[]): string {
    let totalSeconds = 0;
    for (const session of list) {
      totalSeconds += sessionDurationSeconds(session, now) ?? 0;
    }
    if (totalSeconds <= 0) {
      return '';
    }
    return formatDurationSeconds(totalSeconds);
  }

  function getTotalHoursForDay(daySessions: TaskSession[]): string {
    return getTotalDurationLabel(daySessions);
  }

  function getSessionAriaLabel(session: TaskSession): string {
    const issue = session.issue_key?.trim() || 'No issue key';
    const range = formatSessionTimeRange(session, use24Hour);
    const duration = getSessionDurationLabel(session);
    const sync = getSyncLabel(getSessionSyncState(session));
    return `${issue}, ${range}, ${duration}, ${sync}`;
  }

  function getSessionPosition(session: TaskSession): { top: string; height: string } {
    const start = new Date(session.start_date);
    const end = session.end_date ? new Date(session.end_date) : null;
    return getSessionBlockPosition(start, end, now, HOUR_HEIGHT);
  }

  function getCurrentTimePosition(): string {
    const minutes = now.getHours() * 60 + now.getMinutes();
    return `${(minutes / 60) * HOUR_HEIGHT}px`;
  }

  function getStartMinutes(session: TaskSession): number {
    const start = new Date(session.start_date);
    return start.getHours() * 60 + start.getMinutes();
  }

  function openEditSession(session: TaskSession) {
    editorSession = session;
    editorPrefill = null;
    showEditor = true;
  }

  function openNewSession(start: Date, end: Date) {
    editorSession = null;
    editorPrefill = { start: start.toISOString(), end: end.toISOString() };
    showEditor = true;
  }

  function closeEditor() {
    showEditor = false;
    editorSession = null;
    editorPrefill = null;
  }

  async function handleSessionSaved(saved: TaskSession) {
    closeEditor();
    await loadSessions();
    try {
      await emit('session-updated', { sessionId: saved.id });
    } catch (error) {
      console.error('Failed to broadcast session update:', error);
    }
  }

  function handleDayClick(event: MouseEvent, dayDate: Date) {
    if (event.button !== 0) return;
    const target = event.target;
    if (target instanceof Element && target.closest('.session-block')) {
      return;
    }
    const content = event.currentTarget as HTMLElement | null;
    if (!content) return;
    const rect = content.getBoundingClientRect();
    // Keyboard activation has no pointer coordinates; default to working-hours start.
    const offsetY =
      event.detail === 0 ? workingHours.start * HOUR_HEIGHT : event.clientY - rect.top;
    const { start, end } = getSessionRangeFromOffset(offsetY, HOUR_HEIGHT, dayDate);
    openNewSession(start, end);
  }

  function isInputTarget(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    if (target.isContentEditable) return true;
    const tag = target.tagName;
    return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT';
  }

  function handleCalendarKeyDown(event: KeyboardEvent) {
    if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
    if (!calendarContainer) return;
    const active = document.activeElement;
    if (!(active instanceof Node) || !calendarContainer.contains(active)) return;
    if (isInputTarget(event.target)) return;
    if (event.key === '[') {
      event.preventDefault();
      shiftWeek(-7);
    } else if (event.key === ']') {
      event.preventDefault();
      shiftWeek(7);
    } else if (event.key === 't' || event.key === 'T') {
      event.preventDefault();
      goToToday();
    }
  }

  function focusSessionBlock(sessionId: string) {
    if (!calendarContainer) return;
    const buttons = calendarContainer.querySelectorAll<HTMLElement>('.session-block');
    for (const button of Array.from(buttons)) {
      if (button.dataset.sessionId === sessionId) {
        button.focus();
        return;
      }
    }
  }

  function handleSessionKeyDown(event: KeyboardEvent, session: TaskSession, dayIndex: number) {
    if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
    if (isInputTarget(event.target) || event.metaKey || event.ctrlKey || event.altKey) return;
    const targetDayIndex = dayIndex + (event.key === 'ArrowLeft' ? -1 : 1);
    const targetDay = weekDays[targetDayIndex];
    if (!targetDay) return;
    const targetDateKey = targetDay.date.toDateString();
    const candidates = sessions
      .filter((candidate) => new Date(candidate.start_date).toDateString() === targetDateKey)
      .sort((a, b) => getStartMinutes(a) - getStartMinutes(b));
    if (candidates.length === 0) return;
    const currentStart = getStartMinutes(session);
    let best = candidates[0];
    let bestDiff = Math.abs(getStartMinutes(best) - currentStart);
    for (const candidate of candidates.slice(1)) {
      const diff = Math.abs(getStartMinutes(candidate) - currentStart);
      if (diff < bestDiff) {
        best = candidate;
        bestDiff = diff;
      }
    }
    event.preventDefault();
    focusSessionBlock(best.id);
  }

  async function loadSessions() {
    // Only show the loading placeholder for the initial load. Refreshes keep
    // the calendar mounted so its scroll position is preserved.
    const initialLoad = calendarContainer === null;
    if (initialLoad) loading = true;
    const previousScroll =
      visible && calendarContainer ? calendarContainer.scrollTop : null;
    try {
      const allSessions = await api.getAllSessions();
      activeTimer = await api.getActiveTimer();
      console.log('WeekView - Active timer:', activeTimer);

      const rangeStart = getWeekStart(currentWeekStart, firstDayOfWeek);
      const rangeEnd = new Date(rangeStart);
      rangeEnd.setDate(rangeEnd.getDate() + 7);

      sessions = allSessions.filter(s => {
        const startDate = new Date(s.start_date);
        return startDate >= rangeStart && startDate < rangeEnd;
      });
    } catch (error) {
      console.error('Failed to load sessions:', error);
    } finally {
      loading = false;
      await tick();
      if (!visible) {
        // Apply the pending initial scroll once the view becomes visible.
        return;
      }
      if (pendingScroll !== null) {
        applyPendingScroll();
      } else if (previousScroll !== null && calendarContainer) {
        calendarContainer.scrollTop = previousScroll;
      }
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

    // Keep the current-time line in sync with the clock.
    now = new Date();
    const ticker = setInterval(() => {
      now = new Date();
    }, 60_000);

    // Listen for refresh and session-updated events
    register(listen('refresh-data', () => {
      void loadSessions();
    }));

    register(listen('session-updated', () => {
      console.log('WeekView received session-updated event');
      void loadSessions();
    }));

    register(listen('timer-started', () => {
      console.log('WeekView received timer-started event');
      void loadSessions();
    }));

    void loadSessions();

    return () => {
      destroyed = true;
      clearInterval(ticker);
      for (const cleanup of cleanups) cleanup();
      cleanups.length = 0;
    };
  });
</script>

<svelte:window onkeydown={handleCalendarKeyDown} />

<div class="week-view">
  <div class="week-legend">
    <span class="legend-hint">Click a block to edit · Click empty time to add · Scroll for more hours</span>
    <div class="legend-options">
      <button
        type="button"
        class="legend-working-hours"
        onclick={openWorkingHoursEditor}
        title="Configure working hours"
      >
        <span class="working-hours-swatch" aria-hidden="true"></span>
        Working hours {formatTime(workingHours.start)}–{formatTime(workingHours.end)}
      </button>
      <label class="weekend-toggle" for="week-show-weekends">
        <input
          id="week-show-weekends"
          type="checkbox"
          checked={showWeekends}
          onchange={toggleShowWeekends}
        />
        Show weekends
      </label>
    </div>
  </div>

  {#if loading}
    <div class="loading">Loading...</div>
  {:else}
    <section
      class="calendar-container"
      aria-label="Weekly calendar"
      tabindex="-1"
      bind:this={calendarContainer}
      onscroll={handleCalendarScroll}
    >
      <div class="calendar-grid" style="--day-columns: {weekDays.length}">
        <!-- Time labels column -->
        <div class="time-column">
          <div class="time-header"></div>
          <div class="time-labels">
            {#each hours as hour (hour)}
              <div class="time-label">
                {formatTime(hour)}
              </div>
            {/each}
          </div>
          <div class="time-footer"></div>
        </div>

        <!-- Day columns -->
        {#each weekDays as day, dayIndex (day.date.toISOString())}
          <div class="day-column">
            <div class={{ 'day-header': true, today: isToday(day.date) }}>
              <div class="day-name">{day.date.toLocaleDateString(undefined, { weekday: 'short' })}</div>
              <div class={{ 'day-date': true, 'today-date': isToday(day.date) }}>{day.date.getDate()}</div>
            </div>

            <div class="day-content" data-day-index={dayIndex}>
              <!-- Hour grid lines -->
              <div class="hour-lines">
                {#each hours as hour (hour)}
                  <div class="hour-line"></div>
                {/each}
              </div>

              <!-- Working-hours band -->
              <div
                class="working-hours-band"
                style="top: {workingHours.start * HOUR_HEIGHT}px; height: {(workingHours.end - workingHours.start) * HOUR_HEIGHT}px"
                aria-hidden="true"
              ></div>

              <!-- Empty-space click target (behind session blocks) -->
              <button
                type="button"
                class="day-slot-layer"
                tabindex="-1"
                aria-label={`Add session on ${day.date.toLocaleDateString(undefined, { weekday: 'long', month: 'long', day: 'numeric' })}`}
                onclick={(event) => handleDayClick(event, day.date)}
              ></button>

              <!-- Current time indicator -->
              {#if isToday(day.date)}
                <div class="current-time-line" style="top: {getCurrentTimePosition()}"></div>
              {/if}

              <!-- Sessions -->
              <div class="sessions-container">
                {#each day.daySessions as session (session.id)}
                  {const pos = $derived(getSessionPosition(session))}
                  {const syncState = $derived(getSessionSyncState(session))}
                  <button
                    type="button"
                    class={{ 'session-block': true, 'in-progress': session.in_progress }}
                    style="top: {pos.top}; height: {pos.height}"
                    data-session-id={session.id}
                    tabindex="0"
                    aria-label={getSessionAriaLabel(session)}
                    onclick={(event) => {
                      event.stopPropagation();
                      openEditSession(session);
                    }}
                    onkeydown={(event) => handleSessionKeyDown(event, session, dayIndex)}
                  >
                    <span class="session-content">
                      <span class="session-tags">
                        {#if session.issue_key}
                          <span class="session-tag" style={getTagStyle(session.issue_key, activeTheme)}>
                            {session.issue_key}
                          </span>
                        {:else}
                          <span class="session-tag no-issue-tag">No issue</span>
                        {/if}
                        {#each session.time_codes as tc}
                          <span class="session-tag session-tag-secondary">{tc.name}</span>
                        {/each}
                      </span>

                      <span class="session-meta">
                        <span class="session-time">{formatSessionTimeRange(session, use24Hour)}</span>
                        <span class="session-duration">{getSessionDurationLabel(session)}</span>
                      </span>

                      {#if session.comment}
                        <span class="session-comment">{session.comment}</span>
                      {/if}

                      <span class="session-sync" title={getSyncDescription(syncState, session)}>
                        <span class="sync-dot {syncState}" aria-hidden="true"></span>
                        <span class="sync-label">{getSyncLabel(syncState)}</span>
                      </span>
                    </span>
                  </button>
                {/each}
              </div>
            </div>

            <!-- Day total footer -->
            <div class="day-footer">
              <span class="day-total">{getTotalHoursForDay(day.daySessions) || '0h'}</span>
            </div>
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <SessionEditor
    show={showEditor}
    session={editorSession}
    prefillStart={editorPrefill?.start ?? null}
    prefillEnd={editorPrefill?.end ?? null}
    onSaved={(saved) => void handleSessionSaved(saved)}
    onCancel={closeEditor}
  />

  <Modal
    show={showWorkingHoursEditor}
    title="Working hours"
    description="Choose the hours highlighted in the Week view and used as the initial scroll position."
    onClose={closeWorkingHoursEditor}
  >
    <form
      class="working-hours-form"
      onsubmit={(event) => {
        event.preventDefault();
        saveWorkingHours();
      }}
    >
      <div class="working-hours-fields">
        <div class="field">
          <label for="working-start-hour">Start hour</label>
          <select
            id="working-start-hour"
            class="select"
            value={workingStartInput}
            onchange={(event) => {
              workingStartInput = Number((event.currentTarget as HTMLSelectElement).value);
            }}
          >
            {#each START_HOUR_OPTIONS as hour (hour)}
              <option value={hour}>{formatTime(hour)}</option>
            {/each}
          </select>
        </div>
        <div class="field">
          <label for="working-end-hour">End hour</label>
          <select
            id="working-end-hour"
            class="select"
            value={workingEndInput}
            onchange={(event) => {
              workingEndInput = Number((event.currentTarget as HTMLSelectElement).value);
            }}
          >
            {#each END_HOUR_OPTIONS as hour (hour)}
              <option value={hour}>{formatTime(hour)}</option>
            {/each}
          </select>
        </div>
      </div>
      {#if workingHoursError}
        <p class="form-error" role="alert">{workingHoursError}</p>
      {/if}
      <div class="modal-actions">
        <button type="button" class="btn btn-secondary" onclick={closeWorkingHoursEditor}>Cancel</button>
        <button type="submit" class="btn btn-primary">Save working hours</button>
      </div>
    </form>
  </Modal>
</div>

<style>
  .week-view {
    flex: 1;
    height: 100%;
    min-height: 0;
    min-width: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg-primary);
  }

  .week-legend {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-1) var(--space-4);
    padding: var(--space-2) var(--space-4);
    border-bottom: 1px solid var(--border);
    background: var(--surface);
    font-size: var(--text-xs);
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .legend-options {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-3);
  }

  .legend-working-hours {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    white-space: nowrap;
    padding: var(--space-1) var(--space-2);
    border: 1px solid transparent;
    border-radius: var(--radius-sm);
    background: transparent;
    color: inherit;
    font: inherit;
    cursor: pointer;
  }

  .legend-working-hours:hover {
    background: var(--surface-hover);
    border-color: var(--border);
    color: var(--text);
  }

  .legend-working-hours:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .working-hours-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .working-hours-fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-3);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }

  .field label {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text-muted);
  }

  .form-error {
    margin: 0;
    color: var(--danger);
    font-size: var(--text-sm);
  }

  .modal-actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
  }

  .weekend-toggle {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    white-space: nowrap;
    cursor: pointer;
    user-select: none;
  }

  .weekend-toggle input {
    margin: 0;
  }

  .working-hours-swatch {
    width: 14px;
    height: 10px;
    border-radius: 3px;
    background: var(--accent-soft);
    border: 1px solid var(--border);
  }

  .loading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
  }

  .calendar-container {
    flex: 1;
    overflow: auto;
    min-height: 0;
    min-width: 0;
    background: var(--bg-primary);
  }

  .calendar-container:focus {
    outline: none;
  }

  .calendar-grid {
    display: grid;
    grid-template-columns: 60px repeat(var(--day-columns, 7), minmax(0, 1fr));
    min-height: 100%;
  }

  /* Time column */
  .time-column {
    position: sticky;
    left: 0;
    z-index: 10;
    background: var(--bg-primary);
    border-right: 1px solid var(--border-color);
    display: flex;
    flex-direction: column;
  }

  .time-header {
    height: 60px;
    border-bottom: 1px solid var(--border-color);
    position: sticky;
    top: 0;
    z-index: 10;
    background: var(--bg-primary);
  }

  .time-labels {
    position: relative;
    flex: 1;
  }

  .time-footer {
    position: sticky;
    bottom: 0;
    background: var(--bg-secondary);
    border-top: 1px solid var(--border-color);
    min-height: 40px;
    z-index: 10;
  }

  .time-label {
    height: 60px;
    display: flex;
    align-items: flex-start;
    justify-content: flex-end;
    padding: 0 var(--space-2);
    font-size: 11px;
    color: var(--text-secondary);
    transform: translateY(-8px);
  }

  /* Day columns */
  .day-column {
    border-right: 1px solid var(--border-color);
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .day-column:last-child {
    border-right: none;
  }

  .day-footer {
    position: sticky;
    bottom: 0;
    background: var(--bg-secondary);
    border-top: 1px solid var(--border-color);
    padding: var(--space-2);
    display: flex;
    justify-content: center;
    align-items: center;
    z-index: 5;
    min-height: 40px;
  }

  .day-total {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text-primary);
  }

  .day-header {
    height: 60px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    border-bottom: 1px solid var(--border-color);
    background: var(--bg-primary);
    position: sticky;
    top: 0;
    z-index: 5;
  }

  .day-header.today {
    background: var(--bg-secondary);
  }

  .day-name {
    font-size: 11px;
    font-weight: 500;
    text-transform: uppercase;
    color: var(--text-secondary);
    letter-spacing: 0.5px;
  }

  .day-date {
    width: 28px;
    height: 28px;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: var(--text-lg);
    font-weight: 400;
    border-radius: 50%;
  }

  .day-date.today-date {
    background: var(--accent);
    color: var(--on-accent);
    font-weight: 600;
  }

  .day-content {
    position: relative;
    height: calc(24 * 60px); /* 24 hours * 60px per hour */
    flex: 1;
    cursor: pointer;
  }

  /* Hour grid lines */
  .hour-lines {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 100%;
    pointer-events: none;
    z-index: 1;
  }

  .hour-line {
    height: 60px;
    border-bottom: 1px solid var(--border-color);
  }

  /* Working-hours band (07:00–19:00) */
  .working-hours-band {
    position: absolute;
    left: 0;
    right: 0;
    background: var(--accent-soft);
    opacity: 0.4;
    pointer-events: none;
    z-index: 0;
  }

  .day-slot-layer {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 0;
    border: none;
    background: transparent;
    cursor: pointer;
    z-index: 0;
  }

  .day-slot-layer:active {
    transform: none;
  }

  .day-slot-layer:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  /* Current time indicator */
  .current-time-line {
    position: absolute;
    left: 0;
    right: 0;
    height: 2px;
    background: var(--danger);
    z-index: 5;
    pointer-events: none;
  }

  .current-time-line::before {
    content: '';
    position: absolute;
    left: -4px;
    top: -3px;
    width: 8px;
    height: 8px;
    background: var(--danger);
    border-radius: 50%;
  }

  /* Sessions */
  .sessions-container {
    position: absolute;
    top: 0;
    left: var(--space-1);
    right: var(--space-1);
    height: 100%;
    pointer-events: none;
    z-index: 2;
  }

  .session-block {
    position: absolute;
    left: 0;
    right: 0;
    width: 100%;
    display: block;
    margin: 0;
    padding: var(--space-1) var(--space-2);
    background: var(--accent-soft);
    color: var(--text-primary);
    border: none;
    border-left: 3px solid var(--accent);
    border-radius: var(--radius-sm);
    font: inherit;
    text-align: left;
    overflow: hidden;
    pointer-events: auto;
    cursor: pointer;
    transition: box-shadow 150ms ease, background-color 150ms ease;
    z-index: 2;
  }

  .session-block:hover {
    box-shadow: 0 0 0 1px var(--accent);
  }

  .session-block:active {
    transform: none;
  }

  .session-block:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
    box-shadow: 0 0 0 3px var(--focus-ring);
    z-index: 6;
  }

  .session-block.in-progress {
    background: var(--warning-soft);
    border-left-color: var(--warning);
  }

  .session-content {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    font-size: 11px;
    line-height: 1.3;
  }

  .session-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .session-tag {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    min-height: 20px;
    padding: 0 7px;
    border-radius: 999px;
    background: var(--surface);
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--border);
    font-size: 10px;
    font-weight: 600;
    max-width: 100px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    line-height: 1;
  }

  .session-tag-secondary {
    background: transparent;
    color: var(--text-muted);
  }

  .no-issue-tag {
    background: transparent;
    color: var(--text-muted);
  }

  .session-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 4px;
  }

  .session-time {
    font-weight: 600;
    color: var(--text-primary);
    white-space: nowrap;
  }

  .session-duration {
    font-size: 10px;
    color: var(--text-secondary);
    white-space: nowrap;
  }

  .session-comment {
    color: var(--text-secondary);
    font-size: 10px;
    overflow: hidden;
    text-overflow: ellipsis;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }

  .session-sync {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }

  .sync-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
    background: var(--text-faint);
  }

  .sync-dot.in-jira {
    background: var(--success);
  }

  .sync-dot.draft {
    background: var(--warning);
  }

  .sync-dot.needs_attention {
    background: var(--danger);
  }

  .sync-dot.active {
    background: var(--accent);
  }

  .sync-label {
    font-size: 10px;
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  @media (prefers-reduced-motion: reduce) {
    .session-block {
      transition: none;
    }
  }
</style>

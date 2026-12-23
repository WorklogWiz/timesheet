<script lang="ts">
  import Modal from './Modal.svelte';
  import IssueInput from './IssueInput.svelte';
  import { api } from '../lib/api';
  import { preferences } from '../lib/stores';
  import { pushToast } from '../lib/toasts';
  import type { TaskSession } from '../lib/types';

  interface Props {
    show: boolean;
    session?: TaskSession | null;
    prefillStart?: string | null;
    prefillEnd?: string | null;
    onSaved: (session: TaskSession, warnings: string[]) => void;
    onCancel: () => void;
  }

  let {
    show,
    session = null,
    prefillStart = null,
    prefillEnd = null,
    onSaved,
    onCancel,
  }: Props = $props();

  let startDate = $state('');
  let startTime = $state('');
  let endDate = $state('');
  let endTime = $state('');
  let issueKey = $state('');
  let comment = $state('');

  let startError = $state<string | null>(null);
  let endError = $state<string | null>(null);
  let formError = $state<string | null>(null);
  let warnings = $state<string[]>([]);
  let saving = $state(false);

  let wasOpen = false;
  let originalStart = '';
  let originalEnd = '';
  let originalStartDate = '';
  let originalStartTime = '';
  let originalEndDate = '';
  let originalEndTime = '';

  const projectFilter = $derived($preferences.defaultProject.trim() || null);
  // Active timers are edited in place but their end is controlled by stopping
  // the timer, never by the generic session editor.
  const isActiveSession = $derived(session !== null && session.end_date === null);

  function pad2(value: number): string {
    return String(value).padStart(2, '0');
  }

  function formatLocalDate(date: Date): string {
    return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
  }

  function formatLocalTime(date: Date): string {
    return `${pad2(date.getHours())}:${pad2(date.getMinutes())}`;
  }

  function parseLocalDateTime(dateStr: string, timeStr: string): Date | null {
    if (!dateStr || !timeStr) {
      return null;
    }
    const parsed = new Date(`${dateStr}T${timeStr}`);
    return Number.isNaN(parsed.getTime()) ? null : parsed;
  }

  function initializeForm() {
    startError = null;
    endError = null;
    formError = null;
    warnings = [];
    saving = false;

    if (session) {
      originalStart = session.start_date;
      originalEnd = session.end_date ?? '';

      const start = new Date(session.start_date);
      startDate = formatLocalDate(start);
      startTime = formatLocalTime(start);

      if (session.end_date) {
        const end = new Date(session.end_date);
        endDate = formatLocalDate(end);
        endTime = formatLocalTime(end);
      } else {
        endDate = '';
        endTime = '';
      }

      issueKey = session.issue_key ?? '';
      comment = session.comment ?? '';
    } else {
      originalStart = '';
      originalEnd = '';
      const now = new Date();
      const parsedStart = prefillStart ? new Date(prefillStart) : null;
      const hasPrefillStart = parsedStart !== null && !Number.isNaN(parsedStart.getTime());
      const parsedEnd = prefillEnd ? new Date(prefillEnd) : null;
      const hasPrefillEnd = parsedEnd !== null && !Number.isNaN(parsedEnd.getTime());

      // Default to a completed one-hour session ending now so saving a new
      // session without edits never creates an active/phantom timer session.
      const start = hasPrefillStart
        ? parsedStart
        : new Date(now.getTime() - 60 * 60 * 1000);
      let end: Date;
      if (hasPrefillEnd) {
        end = parsedEnd;
      } else if (hasPrefillStart) {
        end = new Date(start.getTime() + 60 * 60 * 1000);
      } else {
        end = now;
      }

      startDate = formatLocalDate(start);
      startTime = formatLocalTime(start);
      endDate = formatLocalDate(end);
      endTime = formatLocalTime(end);

      issueKey = '';
      comment = '';
    }

    originalStartDate = startDate;
    originalStartTime = startTime;
    originalEndDate = endDate;
    originalEndTime = endTime;
  }

  $effect(() => {
    if (show) {
      if (!wasOpen) {
        wasOpen = true;
        initializeForm();
      }
    } else {
      wasOpen = false;
    }
  });

  function handleCancel() {
    if (saving) {
      return;
    }
    onCancel();
  }

  function trimmedOrNull(value: string): string | null {
    const trimmed = value.trim();
    return trimmed ? trimmed : null;
  }

  async function handleSave() {
    if (saving) {
      return;
    }
    startError = null;
    endError = null;
    formError = null;
    warnings = [];

    if (!startDate) {
      startError = 'Start date is required.';
      return;
    }
    if (!startTime) {
      startError = 'Start time is required.';
      return;
    }
    const start = parseLocalDateTime(startDate, startTime);
    if (!start) {
      startError = 'Enter a valid start date and time.';
      return;
    }

    const hasEndDate = endDate.trim() !== '';
    const hasEndTime = endTime.trim() !== '';
    let end: Date | null = null;
    if (!isActiveSession) {
      if (hasEndDate !== hasEndTime) {
        endError = 'Enter both end date and time.';
        return;
      }
      if (!hasEndDate || !hasEndTime) {
        endError = 'End date and time are required.';
        return;
      }
      end = parseLocalDateTime(endDate, endTime);
      if (!end) {
        endError = 'Enter a valid end date and time.';
        return;
      }
      if (end.getTime() <= start.getTime()) {
        endError = 'End must be after start.';
        return;
      }
    }

    const startUnchanged =
      session !== null && startDate === originalStartDate && startTime === originalStartTime;
    const startIso = startUnchanged ? originalStart : start.toISOString();

    const endUnchanged =
      session !== null &&
      hasEndDate &&
      endDate === originalEndDate &&
      endTime === originalEndTime &&
      originalEnd !== '';
    let endIso: string | null;
    if (isActiveSession) {
      endIso = null;
    } else if (endUnchanged) {
      endIso = originalEnd;
    } else {
      endIso = end ? end.toISOString() : null;
    }

    const issue = trimmedOrNull(issueKey);
    const commentValue = trimmedOrNull(comment);

    saving = true;
    try {
      let savedId: string;
      let resultWarnings: string[] = [];
      if (session) {
        resultWarnings = await api.updateSession(
          session.id,
          startIso,
          endIso,
          issue,
          commentValue
        );
        savedId = session.id;
      } else {
        savedId = await api.addSession(startIso, endIso, issue, commentValue);
      }

      let fetched: TaskSession | null = null;
      if (typeof api.getSession === 'function') {
        try {
          fetched = await api.getSession(savedId);
        } catch {
          fetched = null;
        }
      }
      const saved: TaskSession = fetched ?? {
        id: savedId,
        issue_key: issue,
        start_date: startIso,
        end_date: endIso,
        comment: commentValue,
        in_progress: false,
        synced_to_tracker: session?.synced_to_tracker ?? false,
        tracker_worklog_id: session?.tracker_worklog_id ?? null,
        time_codes: session?.time_codes ?? [],
      };

      if (resultWarnings.length > 0) {
        warnings = resultWarnings;
        pushToast(`Saved with warnings: ${resultWarnings.join('; ')}`, 'info');
      } else {
        pushToast(session ? 'Session updated' : 'Session added', 'success');
      }
      onSaved(saved, resultWarnings);
    } catch (e) {
      formError = e instanceof Error ? e.message : String(e);
    } finally {
      saving = false;
    }
  }
</script>

{#snippet footer()}
  <button type="button" class="btn btn-secondary" disabled={saving} onclick={handleCancel}>
    Cancel
  </button>
  <button
    type="button"
    class="btn btn-primary"
    disabled={saving}
    aria-busy={saving}
    onclick={() => void handleSave()}
  >
    {saving ? 'Saving…' : 'Save'}
  </button>
{/snippet}

<Modal
  show={show}
  title={session ? 'Edit session' : 'New session'}
  size="md"
  onClose={handleCancel}
  {footer}
>
  <form
    class="session-form"
    novalidate
    onsubmit={(event) => {
      event.preventDefault();
      void handleSave();
    }}
  >
    <fieldset class="datetime-group">
      <legend>Start</legend>
      <div class="datetime-row">
        <div class="field">
          <label for="session-start-date">Start date</label>
          <input
            id="session-start-date"
            class="input"
            type="date"
            bind:value={startDate}
            aria-invalid={startError ? 'true' : undefined}
            aria-describedby={startError ? 'session-start-error' : undefined}
          />
        </div>
        <div class="field field-time">
          <label for="session-start-time">Start time</label>
          <input
            id="session-start-time"
            class="input"
            type="time"
            bind:value={startTime}
            aria-invalid={startError ? 'true' : undefined}
            aria-describedby={startError ? 'session-start-error' : undefined}
          />
        </div>
      </div>
      {#if startError}
        <p id="session-start-error" class="field-error" role="alert">{startError}</p>
      {/if}
    </fieldset>

    <fieldset class="datetime-group">
      <legend>End</legend>
      {#if isActiveSession}
        <p class="active-hint">Stop the timer from the timer bar to set an end time.</p>
      {/if}
      <div class="datetime-row">
        <div class="field">
          <label for="session-end-date">End date</label>
          <input
            id="session-end-date"
            class="input"
            type="date"
            bind:value={endDate}
            disabled={isActiveSession}
            aria-invalid={endError ? 'true' : undefined}
            aria-describedby={endError ? 'session-end-error' : undefined}
          />
        </div>
        <div class="field field-time">
          <label for="session-end-time">End time</label>
          <input
            id="session-end-time"
            class="input"
            type="time"
            bind:value={endTime}
            disabled={isActiveSession}
            aria-invalid={endError ? 'true' : undefined}
            aria-describedby={endError ? 'session-end-error' : undefined}
          />
        </div>
      </div>
      {#if endError}
        <p id="session-end-error" class="field-error" role="alert">{endError}</p>
      {/if}
    </fieldset>

    <div class="field">
      <label for="session-issue-key">Issue key</label>
      <IssueInput
        id="session-issue-key"
        bind:value={issueKey}
        placeholder="e.g. PROJ-123 (optional)"
        projectFilter={projectFilter}
      />
    </div>

    <div class="field">
      <label for="session-comment">Comment</label>
      <textarea
        id="session-comment"
        class="textarea"
        rows="3"
        bind:value={comment}
        placeholder="What did you work on?"
      ></textarea>
    </div>

    {#if formError}
      <p class="field-error form-error" role="alert">{formError}</p>
    {/if}

    {#if warnings.length > 0}
      <div class="editor-warnings" role="alert">
        <p class="editor-warnings-title">Saved, but Jira reported warnings:</p>
        <ul>
          {#each warnings as warning}
            <li>{warning}</li>
          {/each}
        </ul>
      </div>
    {/if}
  </form>
</Modal>

<style>
  .session-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }

  .datetime-group {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    border: none;
  }

  .datetime-group legend {
    margin-bottom: var(--space-2);
    padding: 0;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text);
  }

  .active-hint {
    margin: 0 0 var(--space-2);
    font-size: var(--text-xs);
    color: var(--text-muted);
  }

  .datetime-row {
    display: flex;
    gap: var(--space-2);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
    flex: 1;
  }

  .field-time {
    flex: 0 0 120px;
  }

  .field label {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text);
  }


  .field-error {
    margin: 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .form-error {
    margin-top: var(--space-1);
  }

  .editor-warnings {
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--warning-soft);
    color: var(--warning);
    font-size: var(--text-sm);
  }

  .editor-warnings-title {
    margin: 0 0 var(--space-1);
    font-weight: 600;
  }

  .editor-warnings ul {
    margin: 0;
    padding-left: var(--space-4);
    overflow-wrap: anywhere;
  }
</style>

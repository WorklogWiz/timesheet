import { writable } from 'svelte/store';
import type { SleepAction } from './types';

export type ThemePreference = 'system' | 'light' | 'dark';

// App preferences
export interface AppPreferences {
  use24HourFormat: boolean;
  themePreference: ThemePreference;
  firstDayOfWeek: 0 | 1;
  defaultProject: string;
  confirmJiraDelete: boolean;
}

export const DEFAULT_PREFERENCES: AppPreferences = {
  use24HourFormat: false,
  themePreference: 'system',
  firstDayOfWeek: 1,
  defaultProject: '',
  confirmJiraDelete: true,
};

const STORAGE_KEY = 'appPreferences';

function isThemePreference(value: unknown): value is ThemePreference {
  return value === 'system' || value === 'light' || value === 'dark';
}

function sanitizePreferences(value: unknown): AppPreferences {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) {
    return { ...DEFAULT_PREFERENCES };
  }

  const raw = value as Record<string, unknown>;
  return {
    use24HourFormat:
      typeof raw.use24HourFormat === 'boolean'
        ? raw.use24HourFormat
        : DEFAULT_PREFERENCES.use24HourFormat,
    themePreference: isThemePreference(raw.themePreference)
      ? raw.themePreference
      : DEFAULT_PREFERENCES.themePreference,
    firstDayOfWeek:
      raw.firstDayOfWeek === 0 || raw.firstDayOfWeek === 1
        ? raw.firstDayOfWeek
        : DEFAULT_PREFERENCES.firstDayOfWeek,
    defaultProject:
      typeof raw.defaultProject === 'string'
        ? raw.defaultProject
        : DEFAULT_PREFERENCES.defaultProject,
    confirmJiraDelete:
      typeof raw.confirmJiraDelete === 'boolean'
        ? raw.confirmJiraDelete
        : DEFAULT_PREFERENCES.confirmJiraDelete,
  };
}

// Load preferences from localStorage
export const loadPreferences = (): AppPreferences => {
  if (typeof window === 'undefined') {
    return { ...DEFAULT_PREFERENCES };
  }

  try {
    const stored = localStorage.getItem(STORAGE_KEY);
    if (!stored) {
      return { ...DEFAULT_PREFERENCES };
    }
    return sanitizePreferences(JSON.parse(stored));
  } catch {
    return { ...DEFAULT_PREFERENCES };
  }
};

// Save preferences to localStorage
const savePreferences = (prefs: AppPreferences) => {
  if (typeof window === 'undefined') {
    return;
  }

  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  } catch {
    // Storage may be unavailable (private mode, quota); keep in-memory prefs.
  }
};

// Create the store
function createPreferencesStore() {
  const { subscribe, set, update } = writable<AppPreferences>(loadPreferences());

  const updatePreferences = (patch: Partial<AppPreferences>) => {
    update((prefs) => {
      const newPrefs = { ...prefs, ...patch };
      savePreferences(newPrefs);
      return newPrefs;
    });
  };

  return {
    subscribe,
    setUse24Hour: (value: boolean) => updatePreferences({ use24HourFormat: value }),
    setThemePreference: (value: ThemePreference) => updatePreferences({ themePreference: value }),
    setFirstDayOfWeek: (value: 0 | 1) => updatePreferences({ firstDayOfWeek: value }),
    setDefaultProject: (value: string) => updatePreferences({ defaultProject: value }),
    setConfirmJiraDelete: (value: boolean) => updatePreferences({ confirmJiraDelete: value }),
    reset: () => {
      const defaultPrefs = { ...DEFAULT_PREFERENCES };
      savePreferences(defaultPrefs);
      set(defaultPrefs);
    },
  };
}

export const preferences = createPreferencesStore();

// Pending sleep/wake prompt. Stored so the dialog and the timer widget can both
// respond to the same event without relying on a transient event listener.
export interface SleepPrompt {
  sleepDuration: string;
  issueKey: string | null;
}

export const sleepPrompt = writable<SleepPrompt | null>(null);

export function setSleepPrompt(prompt: SleepPrompt): void {
  sleepPrompt.set(prompt);
}

export function clearSleepPrompt(): void {
  sleepPrompt.set(null);
}

// Set when the backend asks to open the add-session editor (for example after
// a "Worked on something else" sleep response). Consumed by SessionsView once
// it becomes visible.
export const pendingAddSession = writable(false);

export interface SleepPromptAction {
  action: SleepAction;
  label: string;
}

export const SLEEP_PROMPT_ACTIONS: ReadonlyArray<SleepPromptAction> = [
  { action: 'continue', label: 'Keep working' },
  { action: 'stop_at_sleep', label: 'Stop at sleep' },
  { action: 'worked_other', label: 'Worked on something else' },
  { action: 'stop_start_new', label: 'Stop & start new' },
];


/** Presentation shortcut for empty-state "Start timer" buttons to open the toolbar start dialog. */
export const startTimerRequest = writable(0);

export function requestStartTimer(): void {
  startTimerRequest.update((token) => token + 1);
}

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const DEFAULTS = {
  use24HourFormat: false,
  themePreference: 'system',
  firstDayOfWeek: 1,
  defaultProject: '',
  confirmJiraDelete: true,
} as const;

async function loadStore() {
  vi.resetModules();
  const { preferences } = await import('./stores');
  return preferences;
}

function readStoredPreferences(): Record<string, unknown> {
  return JSON.parse(localStorage.getItem('appPreferences') ?? '{}');
}

describe('preferences store', () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it('returns defaults when localStorage is empty', async () => {
    const preferences = await loadStore();
    expect(get(preferences)).toEqual(DEFAULTS);
  });

  it('merges missing fields with defaults', async () => {
    localStorage.setItem('appPreferences', JSON.stringify({ use24HourFormat: true }));
    const preferences = await loadStore();
    expect(get(preferences)).toEqual({ ...DEFAULTS, use24HourFormat: true });
  });

  it('falls back to defaults on malformed JSON', async () => {
    localStorage.setItem('appPreferences', '{not valid json');
    const preferences = await loadStore();
    expect(get(preferences)).toEqual(DEFAULTS);
  });

  it('falls back to defaults for invalid field values', async () => {
    localStorage.setItem(
      'appPreferences',
      JSON.stringify({
        use24HourFormat: 'yes',
        themePreference: 'neon',
        firstDayOfWeek: 4,
        defaultProject: 42,
        confirmJiraDelete: 'no',
      })
    );
    const preferences = await loadStore();
    expect(get(preferences)).toEqual(DEFAULTS);
  });

  it('falls back to defaults when localStorage read throws', async () => {
    const spy = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('storage denied');
    });
    try {
      const preferences = await loadStore();
      expect(get(preferences)).toEqual(DEFAULTS);
    } finally {
      spy.mockRestore();
    }
  });

  it('setUse24Hour updates the store and persists', async () => {
    const preferences = await loadStore();
    preferences.setUse24Hour(true);
    expect(get(preferences).use24HourFormat).toBe(true);
    expect(readStoredPreferences().use24HourFormat).toBe(true);
  });

  it('setThemePreference updates the store and persists', async () => {
    const preferences = await loadStore();
    preferences.setThemePreference('dark');
    expect(get(preferences).themePreference).toBe('dark');
    expect(readStoredPreferences().themePreference).toBe('dark');
  });

  it('setFirstDayOfWeek updates the store and persists', async () => {
    const preferences = await loadStore();
    preferences.setFirstDayOfWeek(0);
    expect(get(preferences).firstDayOfWeek).toBe(0);
    expect(readStoredPreferences().firstDayOfWeek).toBe(0);
  });

  it('setDefaultProject updates the store and persists', async () => {
    const preferences = await loadStore();
    preferences.setDefaultProject('PROJ');
    expect(get(preferences).defaultProject).toBe('PROJ');
    expect(readStoredPreferences().defaultProject).toBe('PROJ');
  });

  it('setConfirmJiraDelete updates the store and persists', async () => {
    const preferences = await loadStore();
    preferences.setConfirmJiraDelete(false);
    expect(get(preferences).confirmJiraDelete).toBe(false);
    expect(readStoredPreferences().confirmJiraDelete).toBe(false);
  });

  it('persists updates across reloads', async () => {
    const preferences = await loadStore();
    preferences.setUse24Hour(true);
    preferences.setThemePreference('light');
    preferences.setFirstDayOfWeek(0);
    preferences.setDefaultProject('TIME');
    preferences.setConfirmJiraDelete(false);

    const reloaded = await loadStore();
    expect(get(reloaded)).toEqual({
      use24HourFormat: true,
      themePreference: 'light',
      firstDayOfWeek: 0,
      defaultProject: 'TIME',
      confirmJiraDelete: false,
    });
  });

  it('does not throw when localStorage write fails', async () => {
    const spy = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('storage denied');
    });
    try {
      const preferences = await loadStore();
      expect(() => preferences.setUse24Hour(true)).not.toThrow();
      expect(get(preferences).use24HourFormat).toBe(true);
    } finally {
      spy.mockRestore();
    }
  });
});

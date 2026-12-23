import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

type ChangeListener = (event: MediaQueryListEvent) => void;

function installMatchMedia(initialMatches: boolean) {
  let matches = initialMatches;
  const listeners = new Set<ChangeListener>();
  const mql = {
    get matches() {
      return matches;
    },
    media: '(prefers-color-scheme: dark)',
    onchange: null,
    addEventListener: vi.fn((type: string, listener: ChangeListener) => {
      if (type === 'change') listeners.add(listener);
    }),
    removeEventListener: vi.fn((type: string, listener: ChangeListener) => {
      if (type === 'change') listeners.delete(listener);
    }),
    addListener: vi.fn(),
    removeListener: vi.fn(),
    dispatchEvent: vi.fn(() => true),
  };

  Object.defineProperty(window, 'matchMedia', {
    writable: true,
    configurable: true,
    value: vi.fn().mockReturnValue(mql),
  });

  return {
    mql,
    listenerCount: () => listeners.size,
    setDark(dark: boolean) {
      matches = dark;
      const event = { matches: dark, media: mql.media } as MediaQueryListEvent;
      for (const listener of [...listeners]) {
        listener(event);
      }
    },
  };
}

async function loadThemeModule() {
  vi.resetModules();
  return import('./theme');
}

describe('theme', () => {
  beforeEach(() => {
    localStorage.clear();
    delete document.documentElement.dataset.theme;
  });

  afterEach(() => {
    delete document.documentElement.dataset.theme;
    vi.restoreAllMocks();
  });

  it("applyThemePreference('dark') sets data-theme dark and theme store", async () => {
    installMatchMedia(false);
    const { applyThemePreference, theme } = await loadThemeModule();

    applyThemePreference('dark');

    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(get(theme)).toBe('dark');
  });

  it("applyThemePreference('light') sets data-theme light and theme store", async () => {
    installMatchMedia(true);
    const { applyThemePreference, theme } = await loadThemeModule();

    applyThemePreference('light');

    expect(document.documentElement.dataset.theme).toBe('light');
    expect(get(theme)).toBe('light');
  });

  it("applyThemePreference('system') removes the attribute and follows media", async () => {
    installMatchMedia(true);
    const { applyThemePreference, theme } = await loadThemeModule();

    applyThemePreference('system');

    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(get(theme)).toBe('dark');
  });

  it('updates the store on system changes only while in system mode', async () => {
    const media = installMatchMedia(false);
    const { applyThemePreference, theme } = await loadThemeModule();

    applyThemePreference('system');
    expect(get(theme)).toBe('light');
    expect(media.listenerCount()).toBe(1);

    media.setDark(true);
    expect(get(theme)).toBe('dark');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);

    applyThemePreference('light');
    expect(get(theme)).toBe('light');
    expect(document.documentElement.dataset.theme).toBe('light');
    expect(media.listenerCount()).toBe(0);

    media.setDark(true);
    expect(get(theme)).toBe('light');
    expect(document.documentElement.dataset.theme).toBe('light');

    applyThemePreference('dark');
    media.setDark(false);
    expect(get(theme)).toBe('dark');
    expect(document.documentElement.dataset.theme).toBe('dark');
  });

  it('initTheme applies the stored theme preference', async () => {
    installMatchMedia(false);
    localStorage.setItem('appPreferences', JSON.stringify({ themePreference: 'dark' }));
    const { initTheme, theme } = await loadThemeModule();

    initTheme();

    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(get(theme)).toBe('dark');
  });

  it('initTheme follows the system theme when preference is system', async () => {
    installMatchMedia(true);
    const { initTheme, theme } = await loadThemeModule();

    initTheme();

    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
    expect(get(theme)).toBe('dark');
  });
});

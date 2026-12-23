import { get, writable } from 'svelte/store';
import { preferences, type ThemePreference } from './stores';

export type Theme = 'light' | 'dark';

const DARK_MEDIA_QUERY = '(prefers-color-scheme: dark)';

// Create a store for the current resolved theme
export const theme = writable<Theme>('light');

let currentPreference: ThemePreference = 'system';
let systemMediaQuery: MediaQueryList | null = null;
let systemChangeListener: ((event: MediaQueryListEvent) => void) | null = null;

function getSystemMediaQuery(): MediaQueryList | null {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return null;
  }
  if (!systemMediaQuery) {
    systemMediaQuery = window.matchMedia(DARK_MEDIA_QUERY);
  }
  return systemMediaQuery;
}

// Detect OS theme
export function detectSystemTheme(): Theme {
  return getSystemMediaQuery()?.matches ? 'dark' : 'light';
}

function stopListeningForSystemChanges() {
  if (systemMediaQuery && systemChangeListener) {
    systemMediaQuery.removeEventListener('change', systemChangeListener);
  }
  systemChangeListener = null;
}

function startListeningForSystemChanges() {
  const mediaQuery = getSystemMediaQuery();
  if (!mediaQuery || systemChangeListener) {
    return;
  }

  systemChangeListener = (event: MediaQueryListEvent) => {
    if (currentPreference !== 'system') {
      return;
    }
    theme.set(event.matches ? 'dark' : 'light');
  };

  mediaQuery.addEventListener('change', systemChangeListener);
}

export function applyThemePreference(pref: ThemePreference): void {
  currentPreference = pref;
  const root = typeof document !== 'undefined' ? document.documentElement : null;

  if (pref === 'system') {
    root?.removeAttribute('data-theme');
    startListeningForSystemChanges();
    theme.set(detectSystemTheme());
    return;
  }

  stopListeningForSystemChanges();
  root?.setAttribute('data-theme', pref);
  theme.set(pref);
}

// Initialize theme from the stored preference
export function initTheme(): void {
  applyThemePreference(get(preferences).themePreference);
}

import { isLocale, type Locale } from '@kaiwen-technologies/i18n';

/**
 * The ONLY thing this application persists in the browser: the appearance preference and the language.
 * Neither is sensitive. No token, record, search text, draft or identifier is ever written to web storage.
 */
export const PREFERENCES_KEY = 'kaiwen-ui-appearance-preferences';

export type ThemePreference = 'light' | 'dark' | 'system';
export const THEME_PREFERENCES: readonly ThemePreference[] = ['light', 'dark', 'system'];

export interface Preferences {
  theme: ThemePreference;
  locale: Locale;
}

export function isThemePreference(v: unknown): v is ThemePreference {
  return v === 'light' || v === 'dark' || v === 'system';
}

function storage(): Storage | undefined {
  try {
    return typeof window === 'undefined' ? undefined : window.localStorage;
  } catch {
    return undefined; // storage disabled
  }
}

/** Reads and validates the stored preferences; anything malformed is ignored. */
export function loadPreferences(store: Storage | undefined = storage()): Partial<Preferences> {
  try {
    const raw = store?.getItem(PREFERENCES_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== 'object' || parsed === null) return {};
    const out: Partial<Preferences> = {};
    const { theme, locale } = parsed as Record<string, unknown>;
    if (isThemePreference(theme)) out.theme = theme;
    if (isLocale(locale)) out.locale = locale;
    return out;
  } catch {
    return {};
  }
}

/** Writes exactly `{ theme, locale }` under one key; nothing else. */
export function savePreferences(prefs: Preferences, store: Storage | undefined = storage()): void {
  try {
    store?.setItem(PREFERENCES_KEY, JSON.stringify({ theme: prefs.theme, locale: prefs.locale }));
  } catch {
    // storage full or disabled: the preference simply is not remembered
  }
}

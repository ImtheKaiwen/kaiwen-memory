import {
  I18nextProvider,
  createI18n,
  resolveLocale,
  type I18nInstance,
  type Locale,
} from '@kaiwen-technologies/i18n';
import * as React from 'react';
import { usePlatform } from './platform';
import {
  loadPreferences,
  savePreferences,
  type Preferences,
  type ThemePreference,
} from './preferences';

interface AppearanceValue {
  theme: ThemePreference;
  /** The theme actually applied ("system" resolved through the platform). */
  resolvedTheme: 'light' | 'dark';
  setTheme: (theme: ThemePreference) => void;
  locale: Locale;
  setLocale: (locale: Locale) => void;
}

const AppearanceContext = React.createContext<AppearanceValue | null>(null);

/**
 * Light/dark/system theme and language. The system theme comes from the platform adapter (which observes
 * `prefers-color-scheme` in the browser). Only `{ theme, locale }` is persisted (see preferences.ts).
 */
export function AppearanceProvider({ children }: { children: React.ReactNode }) {
  const platform = usePlatform();
  const [prefs, setPrefs] = React.useState<Preferences>(() => {
    const stored = loadPreferences();
    return {
      theme: stored.theme ?? 'system',
      locale: stored.locale ?? resolveLocale(platform.getSystemLocale()),
    };
  });
  const system = React.useSyncExternalStore(
    platform.subscribeSystemTheme.bind(platform),
    platform.getSystemTheme.bind(platform),
    platform.getSystemTheme.bind(platform),
  );
  const [i18n] = React.useState<I18nInstance>(() => createI18n(prefs.locale));

  const resolvedTheme = prefs.theme === 'system' ? system : prefs.theme;

  React.useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle('dark', resolvedTheme === 'dark');
    root.style.colorScheme = resolvedTheme;
  }, [resolvedTheme]);

  React.useEffect(() => {
    document.documentElement.lang = prefs.locale;
    if (i18n.language !== prefs.locale) void i18n.changeLanguage(prefs.locale);
  }, [i18n, prefs.locale]);

  // always the latest preferences, so writes happen in the event handler (not inside a state updater)
  const prefsRef = React.useRef(prefs);
  React.useEffect(() => {
    prefsRef.current = prefs;
  });

  const value = React.useMemo<AppearanceValue>(() => {
    const update = (patch: Partial<Preferences>) => {
      const next = { ...prefsRef.current, ...patch };
      prefsRef.current = next;
      savePreferences(next);
      setPrefs(next);
    };
    return {
      theme: prefs.theme,
      resolvedTheme,
      locale: prefs.locale,
      setTheme: (theme) => update({ theme }),
      setLocale: (locale) => update({ locale }),
    };
  }, [prefs, resolvedTheme]);

  return (
    <AppearanceContext.Provider value={value}>
      <I18nextProvider i18n={i18n}>{children}</I18nextProvider>
    </AppearanceContext.Provider>
  );
}

function useAppearance(): AppearanceValue {
  const v = React.useContext(AppearanceContext);
  if (!v) throw new Error('Appearance hooks must be used inside <AppearanceProvider>');
  return v;
}

export function useTheme() {
  const { theme, resolvedTheme, setTheme } = useAppearance();
  return { theme, resolvedTheme, setTheme };
}

export function useLocale() {
  const { locale, setLocale } = useAppearance();
  return { locale, setLocale };
}

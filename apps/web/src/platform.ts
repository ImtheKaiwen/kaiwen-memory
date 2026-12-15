import { MockPlatformAdapter, type ThemeMode } from '@kaiwen-technologies/platform';

/**
 * The browser build has no real platform adapter yet: a Local Web session and its authentication need ADR-0055
 * to be accepted first. Until then the app runs on the synthetic MockPlatformAdapter. It reflects the operating
 * system's theme and language (read-only browser APIs) and contacts nothing.
 */
export function createBrowserPreviewAdapter(win: Window = window): MockPlatformAdapter {
  const query = win.matchMedia('(prefers-color-scheme: dark)');
  const theme = (): ThemeMode => (query.matches ? 'dark' : 'light');
  const adapter = new MockPlatformAdapter({
    systemTheme: theme(),
    systemLocale: win.navigator.language,
  });
  query.addEventListener('change', () => adapter.setSystemTheme(theme()));
  return adapter;
}

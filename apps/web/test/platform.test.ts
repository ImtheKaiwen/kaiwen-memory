import { describe, expect, it, vi } from 'vitest';
import { createBrowserPreviewAdapter } from '../src/platform';

function fakeWindow(dark: boolean, language = 'tr-TR') {
  let listener: (() => void) | undefined;
  const query = {
    matches: dark,
    addEventListener: (_: string, l: () => void) => (listener = l),
  };
  const win = { matchMedia: vi.fn(() => query), navigator: { language } } as unknown as Window;
  return { win, flip: () => ((query.matches = !query.matches), listener?.()) };
}

describe('browser preview adapter', () => {
  it('mirrors the operating-system theme and language and follows changes', () => {
    const { win, flip } = fakeWindow(true);
    const a = createBrowserPreviewAdapter(win);
    expect(a.kind).toBe('mock');
    expect(a.getSystemTheme()).toBe('dark');
    expect(a.getSystemLocale()).toBe('tr-TR');
    flip();
    expect(a.getSystemTheme()).toBe('light');
  });
});

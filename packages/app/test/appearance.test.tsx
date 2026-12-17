import { act, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MockPlatformAdapter } from '@kaiwen-technologies/platform';
import { describe, expect, it, vi } from 'vitest';
import { PREFERENCES_KEY } from '../src/state/preferences';
import { useLocale, useTheme } from '../src/state/appearance';
import { useTranslation } from '@kaiwen-technologies/i18n';
import { renderApp } from './helpers';

function Probe() {
  const { theme, resolvedTheme, setTheme } = useTheme();
  const { locale, setLocale } = useLocale();
  const { t } = useTranslation();
  return (
    <div>
      <output aria-label="theme">{`${theme}/${resolvedTheme}`}</output>
      <output aria-label="locale">{locale}</output>
      <p>{t('common.close')}</p>
      <button onClick={() => setTheme('dark')}>dark</button>
      <button onClick={() => setTheme('light')}>light</button>
      <button onClick={() => setTheme('system')}>system</button>
      <button onClick={() => setLocale('tr')}>tr</button>
      <button onClick={() => setLocale('en')}>en</button>
    </div>
  );
}

import { render } from '@testing-library/react';
import { AppProviders } from '../src/AppProviders';

function renderProbe(platform = new MockPlatformAdapter()) {
  render(
    <AppProviders platform={platform}>
      <Probe />
    </AppProviders>,
  );
  return platform;
}

describe('theme provider', () => {
  it('defaults to system and follows the platform theme live', async () => {
    const platform = renderProbe(new MockPlatformAdapter({ systemTheme: 'light' }));
    expect(screen.getByLabelText('theme')).toHaveTextContent('system/light');
    expect(document.documentElement).not.toHaveClass('dark');
    act(() => platform.setSystemTheme('dark'));
    expect(screen.getByLabelText('theme')).toHaveTextContent('system/dark');
    expect(document.documentElement).toHaveClass('dark');
    expect(document.documentElement.style.colorScheme).toBe('dark');
  });

  it('explicit light/dark override the system, and system can be restored', async () => {
    const user = userEvent.setup();
    const platform = renderProbe(new MockPlatformAdapter({ systemTheme: 'dark' }));
    await user.click(screen.getByRole('button', { name: 'light' }));
    expect(document.documentElement).not.toHaveClass('dark');
    act(() => platform.setSystemTheme('light'));
    await user.click(screen.getByRole('button', { name: 'dark' }));
    expect(document.documentElement).toHaveClass('dark');
    await user.click(screen.getByRole('button', { name: 'system' }));
    expect(screen.getByLabelText('theme')).toHaveTextContent('system/light');
  });

  it('persists only the preference and the language, in one key', async () => {
    const user = userEvent.setup();
    renderProbe();
    expect(window.localStorage.length).toBe(0); // nothing is written until the user chooses
    await user.click(screen.getByRole('button', { name: 'dark' }));
    await user.click(screen.getByRole('button', { name: 'tr' }));
    expect(window.localStorage.length).toBe(1);
    expect(window.localStorage.key(0)).toBe(PREFERENCES_KEY);
    expect(JSON.parse(window.localStorage.getItem(PREFERENCES_KEY)!)).toEqual({
      theme: 'dark',
      locale: 'tr',
    });
    expect(window.sessionStorage.length).toBe(0);
  });

  it('restores the stored preference on the next start', () => {
    window.localStorage.setItem(PREFERENCES_KEY, JSON.stringify({ theme: 'dark', locale: 'tr' }));
    renderProbe();
    expect(screen.getByLabelText('theme')).toHaveTextContent('dark/dark');
    expect(screen.getByLabelText('locale')).toHaveTextContent('tr');
    expect(document.documentElement.lang).toBe('tr');
  });

  it('after a full interactive session nothing but the one preferences key exists in web storage', async () => {
    const user = userEvent.setup();
    renderApp({ path: '/preview' });
    await user.click(await screen.findByRole('button', { name: 'Show toast' }));
    await user.keyboard('{Control>}k{/Control}');
    await user.keyboard('{Escape}');
    const keys = Array.from({ length: window.localStorage.length }, (_, i) =>
      window.localStorage.key(i),
    );
    expect(keys.every((k) => k === PREFERENCES_KEY)).toBe(true);
    expect(window.sessionStorage.length).toBe(0);
    expect(document.cookie).toBe('');
  });
});

describe('locale switching', () => {
  it('switches the whole tree between English and Turkish and updates <html lang>', async () => {
    const user = userEvent.setup();
    renderProbe();
    expect(screen.getByText('Close')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'tr' }));
    await waitFor(() => expect(screen.getByText('Kapat')).toBeInTheDocument());
    expect(document.documentElement.lang).toBe('tr');
    await user.click(screen.getByRole('button', { name: 'en' }));
    await waitFor(() => expect(screen.getByText('Close')).toBeInTheDocument());
    expect(document.documentElement.lang).toBe('en');
  });

  it('starts from the platform locale when nothing is stored', () => {
    renderProbe(new MockPlatformAdapter({ systemLocale: 'tr-TR' }));
    expect(screen.getByLabelText('locale')).toHaveTextContent('tr');
    expect(screen.getByText('Kapat')).toBeInTheDocument();
  });

  it('an unsupported platform locale falls back to English', () => {
    renderProbe(new MockPlatformAdapter({ systemLocale: 'de-DE' }));
    expect(screen.getByLabelText('locale')).toHaveTextContent('en');
  });
});

describe('preference writes', () => {
  it('saves exactly once per change, from the event handler (not inside a state updater)', async () => {
    const user = userEvent.setup();
    const setItem = vi.spyOn(Storage.prototype, 'setItem');
    renderProbe();
    await user.click(screen.getByRole('button', { name: 'dark' }));
    expect(setItem).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole('button', { name: 'tr' }));
    expect(setItem).toHaveBeenCalledTimes(2);
    expect(JSON.parse(setItem.mock.calls[1]![1] as string)).toEqual({
      theme: 'dark',
      locale: 'tr',
    });
  });
});

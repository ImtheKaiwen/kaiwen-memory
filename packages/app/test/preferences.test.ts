import { beforeEach, describe, expect, it } from 'vitest';
import { PREFERENCES_KEY, loadPreferences, savePreferences } from '../src/state/preferences';

beforeEach(() => window.localStorage.clear());

describe('preferences storage', () => {
  it('stores only the appearance preference and the language under one non-sensitive key', () => {
    savePreferences({ theme: 'dark', locale: 'tr' });
    expect(window.localStorage.length).toBe(1);
    expect(window.localStorage.key(0)).toBe(PREFERENCES_KEY);
    expect(PREFERENCES_KEY).not.toMatch(/token|secret|credential|session|password/i);
    expect(JSON.parse(window.localStorage.getItem(PREFERENCES_KEY)!)).toEqual({
      theme: 'dark',
      locale: 'tr',
    });
    expect(window.sessionStorage.length).toBe(0);
  });

  it('never persists extra fields even if given', () => {
    savePreferences({ theme: 'light', locale: 'en', token: 'secret' } as never);
    expect(Object.keys(JSON.parse(window.localStorage.getItem(PREFERENCES_KEY)!)).sort()).toEqual([
      'locale',
      'theme',
    ]);
  });

  it('round-trips and ignores malformed or invalid stored values', () => {
    savePreferences({ theme: 'system', locale: 'tr' });
    expect(loadPreferences()).toEqual({ theme: 'system', locale: 'tr' });
    window.localStorage.setItem(PREFERENCES_KEY, '{"theme":"neon","locale":"xx","evil":1}');
    expect(loadPreferences()).toEqual({});
    window.localStorage.setItem(PREFERENCES_KEY, 'not json');
    expect(loadPreferences()).toEqual({});
    window.localStorage.setItem(PREFERENCES_KEY, '"string"');
    expect(loadPreferences()).toEqual({});
  });
});

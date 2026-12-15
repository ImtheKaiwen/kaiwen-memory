import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import {
  GENERIC_ERROR_CODES,
  MAPPED_ERROR_CODES,
  STATE_ERROR_CODES,
  createI18n,
  en,
  errorMessageKey,
  formatDate,
  formatDateTime,
  formatNumber,
  formatRelativeTime,
  resolveLocale,
  tr,
} from '../src';
import { previewEn, previewTr, registerPreviewCatalogs } from '../src/preview';

type Tree = { [k: string]: string | Tree };
function leaves(tree: Tree, prefix = ''): Record<string, string> {
  return Object.entries(tree).reduce<Record<string, string>>((acc, [k, v]) => {
    const key = prefix ? `${prefix}.${k}` : k;
    return typeof v === 'string' ? { ...acc, [key]: v } : { ...acc, ...leaves(v, key) };
  }, {});
}
const enKeys = leaves({ ...en, preview: previewEn } as unknown as Tree);
const trKeys = leaves({ ...tr, preview: previewTr } as unknown as Tree);
const vars = (s: string) => [...s.matchAll(/\{\{\s*(\w+)\s*\}\}/g)].map((m) => m[1]!).sort();

describe('catalogues', () => {
  it('Turkish has exactly the English keys (missing-key detection)', () => {
    expect(Object.keys(trKeys).sort()).toEqual(Object.keys(enKeys).sort());
  });

  it('no value is empty and no Turkish value is an untranslated copy except names and codes', () => {
    for (const [k, v] of [...Object.entries(enKeys), ...Object.entries(trKeys)])
      expect(v.trim(), k).not.toBe('');
    const allowedSame = new Set(['app.name', 'home.title', 'locale.en', 'locale.tr']);
    const copies = Object.keys(enKeys).filter(
      (k) => enKeys[k] === trKeys[k] && !allowedSame.has(k),
    );
    expect(copies).toEqual([]);
  });

  it('interpolation variables match between English and Turkish', () => {
    for (const k of Object.keys(enKeys)) expect(vars(trKeys[k]!), k).toEqual(vars(enKeys[k]!));
  });

  it('plural keys come in _one/_other pairs in both languages', () => {
    for (const keys of [enKeys, trKeys]) {
      for (const k of Object.keys(keys)) {
        if (k.endsWith('_one')) expect(keys[k.replace(/_one$/, '_other')], k).toBeDefined();
        if (k.endsWith('_other')) expect(keys[k.replace(/_other$/, '_one')], k).toBeDefined();
      }
    }
  });
});

describe('preview catalogue separation', () => {
  it('the main catalogues and instance carry no preview strings until they are registered', () => {
    expect('preview' in en).toBe(false);
    const i = createI18n('en');
    expect(i.exists('preview.title')).toBe(false);
    registerPreviewCatalogs(i);
    expect(i.exists('preview.title')).toBe(true);
  });
});

describe('locale switching', () => {
  it('translates, switches language at runtime and falls back to English for unknown keys', async () => {
    const i = createI18n('en');
    expect(i.t('common.close')).toBe('Close');
    await i.changeLanguage('tr');
    expect(i.t('common.close')).toBe('Kapat');
    expect(i.language).toBe('tr');
    // @ts-expect-error an unknown key is a compile-time error; at runtime it returns the key
    expect(i.t('no.such.key')).toBe('no.such.key');
  });

  it('plurals and interpolation work in both languages', async () => {
    const i = createI18n('en');
    registerPreviewCatalogs(i);
    expect(i.t('palette.results', { count: 1 })).toBe('1 command available');
    expect(i.t('palette.results', { count: 4 })).toBe('4 commands available');
    await i.changeLanguage('tr');
    expect(i.t('preview.table.summary', { page: 2, total: 5 })).toBe('Sayfa 2 / 5');
  });

  it('resolves BCP 47 tags to a supported locale', () => {
    expect(resolveLocale('tr-TR')).toBe('tr');
    expect(resolveLocale('en_GB')).toBe('en');
    expect(resolveLocale('de-DE')).toBe('en');
    expect(resolveLocale(undefined)).toBe('en');
  });
});

describe('Intl helpers', () => {
  const when = new Date(Date.UTC(2026, 11, 14, 15, 30));
  it('formats dates and numbers per locale', () => {
    expect(formatDate('en', when, { dateStyle: 'long', timeZone: 'UTC' })).toBe(
      'December 14, 2026',
    );
    expect(formatDate('tr', when, { dateStyle: 'long', timeZone: 'UTC' })).toBe('14 Aralık 2026');
    expect(formatDateTime('en', when, 'UTC')).toContain('Dec 14, 2026');
    expect(formatNumber('en', 1234567.5)).toBe('1,234,567.5');
    expect(formatNumber('tr', 1234567.5)).toBe('1.234.567,5');
  });

  it('formats relative time with the right unit and language', () => {
    const now = new Date('2026-12-15T12:00:00Z');
    expect(formatRelativeTime('en', new Date('2026-12-15T09:00:00Z'), now)).toBe('3 hours ago');
    expect(formatRelativeTime('tr', new Date('2026-12-15T09:00:00Z'), now)).toBe('3 saat önce');
    expect(formatRelativeTime('en', new Date('2026-12-17T12:00:00Z'), now)).toBe('in 2 days');
    expect(formatRelativeTime('en', now, now)).toBe('now');
    expect(formatRelativeTime('tr', now, now)).toBe('şimdi');
  });
});

describe('error code mapping (contracts/api-catalogue.json)', () => {
  const catalogue = JSON.parse(
    readFileSync(join(__dirname, '../../../contracts/api-catalogue.json'), 'utf8'),
  ) as { errors: { code: string; status: number }[] };
  const codes = new Map(catalogue.errors.map((e) => [e.code, e.status]));

  it('every generic code exists in the catalogue and has an English and a Turkish message', () => {
    for (const code of MAPPED_ERROR_CODES) {
      expect(codes.has(code), code).toBe(true);
      const key = errorMessageKey({ code, status: codes.get(code) });
      expect(key).toBe(`errors.codes.${code}`);
    }
    expect(GENERIC_ERROR_CODES.length + STATE_ERROR_CODES.length).toBe(MAPPED_ERROR_CODES.length);
    expect(Object.keys(en.errors.codes).sort()).toEqual([...MAPPED_ERROR_CODES].sort());
    expect(Object.keys(tr.errors.codes).sort()).toEqual([...MAPPED_ERROR_CODES].sort());
    // state codes do not fall back to the generic 4xx text
    for (const code of STATE_ERROR_CODES) {
      expect(en.errors.codes[code]).not.toBe(en.errors.status['4xx']);
      expect(tr.errors.codes[code]).not.toBe(tr.errors.status['4xx']);
    }
  });

  it('every other catalogue code resolves to its status-class message, never throws', async () => {
    const i = createI18n('en');
    for (const [code, status] of codes) {
      const key = errorMessageKey({ code, status });
      const text = i.t(key);
      expect(text, code).not.toBe(key);
      if (!MAPPED_ERROR_CODES.includes(code)) {
        expect(key, code).toBe(status >= 500 ? 'errors.status.5xx' : 'errors.status.4xx');
      }
    }
  });

  it('an unknown code falls back by HTTP status class; client conditions have their own message', () => {
    expect(errorMessageKey({ code: 'SOME_FUTURE_CODE', status: 409 })).toBe('errors.status.4xx');
    expect(errorMessageKey({ code: 'SOME_FUTURE_CODE', status: 503 })).toBe('errors.status.5xx');
    expect(errorMessageKey({ status: 0 })).toBe('errors.status.other');
    expect(errorMessageKey({})).toBe('errors.status.other');
    expect(errorMessageKey({ code: 'DAEMON_UNAVAILABLE', status: 503 })).toBe(
      'errors.daemonUnavailable',
    );
    expect(errorMessageKey({ code: 'ABORTED', status: 0 })).toBe('errors.aborted');
  });

  it('messages differ between languages', async () => {
    const i = createI18n('en');
    const enText = i.t(errorMessageKey({ code: 'CONFLICT', status: 409 }));
    await i.changeLanguage('tr');
    expect(i.t(errorMessageKey({ code: 'CONFLICT', status: 409 }))).not.toBe(enText);
  });
});

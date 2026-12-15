import { describe, expect, it } from 'vitest';
import { SOURCE_LOCALE, SUPPORTED_LOCALES } from '../src';

describe('locales', () => {
  it('English is the source and Turkish is supported', () => {
    expect(SOURCE_LOCALE).toBe('en');
    expect(SUPPORTED_LOCALES).toContain('tr');
  });
});

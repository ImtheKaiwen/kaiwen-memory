export { en } from './catalogs/en';
export { tr } from './catalogs/tr';
export type { DeepString } from './catalogs/types';
export { SUPPORTED_LOCALES, SOURCE_LOCALE, isLocale, resolveLocale, type Locale } from './locales';
export { createI18n, resources } from './instance';
export {
  formatDate,
  formatDateTime,
  formatNumber,
  formatRelativeTime,
  type DateInput,
} from './format';
export {
  errorMessageKey,
  GENERIC_ERROR_CODES,
  STATE_ERROR_CODES,
  MAPPED_ERROR_CODES,
  type ErrorLike,
  type ErrorMessageKey,
} from './errors';
export { I18nextProvider, useTranslation, Trans } from 'react-i18next';
export type { i18n as I18nInstance, ParseKeys, TFunction } from 'i18next';

import type { ParseKeys as Keys, TFunction as TFn } from 'i18next';

/**
 * Translates a key that is only known as a value of the catalogue's key type (command labels, route titles).
 * `t` itself stays strictly typed for literal keys; this helper avoids the overload explosion of a 240-key union.
 */
export function tKey(t: TFn, key: Keys): string {
  return (t as unknown as (k: string) => string)(key);
}

import i18next, { type i18n } from 'i18next';
import { initReactI18next } from 'react-i18next';
import './augment';
import { en } from './catalogs/en';
import { tr } from './catalogs/tr';
import { SOURCE_LOCALE, type Locale } from './locales';

export const resources = {
  en: { translation: en },
  tr: { translation: tr },
} as const;

/**
 * Creates an isolated i18next instance (catalogues are bundled; no HTTP backend, no browser language detector,
 * nothing is read from or written to storage here).
 */
export function createI18n(locale: Locale = SOURCE_LOCALE): i18n {
  const instance = i18next.createInstance();
  void instance.use(initReactI18next).init({
    resources,
    lng: locale,
    fallbackLng: SOURCE_LOCALE,
    supportedLngs: ['en', 'tr'],
    defaultNS: 'translation',
    interpolation: { escapeValue: false },
    initAsync: false,
    returnNull: false,
  });
  return instance;
}

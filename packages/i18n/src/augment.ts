import type { en } from './catalogs/en';

// Typed translation keys: `t('wrong.key')` fails type-checking (missing-key detection at compile time).
declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'translation';
    resources: { translation: typeof en };
    returnNull: false;
  }
}

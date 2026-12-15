import type { en } from './catalogs/en';
import type { previewEn } from './catalogs/preview-en';

// Typed translation keys: `t('wrong.key')` fails type-checking (missing-key detection at compile time).
declare module 'i18next' {
  interface CustomTypeOptions {
    defaultNS: 'translation';
    // the preview strings are typed here but only bundled with the preview (see preview.ts)
    resources: { translation: typeof en & { preview: typeof previewEn } };
    returnNull: false;
  }
}

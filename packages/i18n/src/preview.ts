import type { i18n } from 'i18next';
import { previewEn } from './catalogs/preview-en';
import { previewTr } from './catalogs/preview-tr';

export { previewEn, previewTr };

/**
 * Registers the component-preview strings under the `preview` key of an i18n instance. Only the preview page
 * imports this module (through the `@kaiwen-technologies/i18n/preview` entry point), so these strings are absent
 * from production bundles that exclude the preview. Idempotent.
 */
export function registerPreviewCatalogs(instance: i18n): void {
  instance.addResourceBundle('en', 'translation', { preview: previewEn }, true, true);
  instance.addResourceBundle('tr', 'translation', { preview: previewTr }, true, true);
}

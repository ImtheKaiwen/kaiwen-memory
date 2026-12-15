import { useTranslation } from '@kaiwen-technologies/i18n';
import * as React from 'react';

/** Minimal page frame: skip link, one main landmark, one h1. Not a product shell. */
export function PageShell({ title, children }: { title: string; children: React.ReactNode }) {
  const { t } = useTranslation();
  React.useEffect(() => {
    document.title = `${title} · ${t('app.name')}`;
  }, [title, t]);
  return (
    <>
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-80 focus:rounded-md focus:bg-background focus:px-3 focus:py-2"
      >
        {t('app.skipToContent')}
      </a>
      <main id="main" className="mx-auto w-full max-w-3xl p-6">
        <h1 className="mb-4 text-2xl font-semibold">{title}</h1>
        {children}
      </main>
    </>
  );
}

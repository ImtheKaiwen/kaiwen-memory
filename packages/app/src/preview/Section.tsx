import { tKey, useTranslation, type ParseKeys } from '@kaiwen-technologies/i18n';
import { Badge, cn } from '@kaiwen-technologies/ui';
import * as React from 'react';
import { docsUrl } from './catalogue';
import type { SectionId } from './data';

export function SyntheticBadge() {
  const { t } = useTranslation();
  return <Badge variant="outline">{t('common.syntheticData')}</Badge>;
}

export function Section({
  id,
  synthetic = true,
  frame = true,
  children,
}: {
  id: SectionId;
  /** Wrap the content in one neutral card. Gallery sections pass `false`: every `Example` is its own card. */
  frame?: boolean;
  /** Sections that show synthetic data carry the "synthetic preview data" label. */
  synthetic?: boolean;
  children: React.ReactNode;
}) {
  const { t } = useTranslation();
  const headingId = `section-${id}-title`;
  return (
    <section id={id} aria-labelledby={headingId} className="min-w-0 scroll-mt-24">
      <div className="mb-4 flex flex-wrap items-center gap-2">
        <h2
          id={headingId}
          tabIndex={-1}
          data-section-heading=""
          className="text-xl font-semibold outline-none"
        >
          {tKey(t, `preview.sections.${id}` as ParseKeys)}
        </h2>
        {synthetic ? <SyntheticBadge /> : null}
      </div>
      {/* neutral preview frame (the official docs render every example on a plain card) */}
      <div
        data-slot={frame ? 'preview-frame' : undefined}
        className={
          frame
            ? 'grid min-w-0 grid-cols-1 gap-4 rounded-xl border bg-card p-4 text-card-foreground sm:p-6'
            : 'grid min-w-0 grid-cols-1 gap-6'
        }
      >
        {children}
      </div>
    </section>
  );
}

/**
 * One official-pattern example: a neutral card headed by the official component name and a link to its docs page.
 * The English component names and URLs are the upstream identifiers and are not translated.
 */
export function Example({
  slug,
  name,
  children,
  className,
}: {
  slug: string;
  name: string;
  children: React.ReactNode;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <div data-slot="example" data-example={slug} className="grid min-w-0 gap-2">
      <div className="flex flex-wrap items-baseline gap-x-3 px-1">
        <h3 className="text-sm font-semibold">{name}</h3>
        <a
          href={docsUrl(slug)}
          target="_blank"
          rel="noopener noreferrer"
          className="text-xs text-muted-foreground underline underline-offset-4 hover:text-foreground"
        >
          {t('preview.gallery.docs')}
          <span className="sr-only"> {name}</span>
        </a>
      </div>
      <div
        data-slot="example-content"
        className={cn(
          'flex min-w-0 flex-col items-start gap-4 rounded-xl border bg-card p-4 text-card-foreground sm:p-6 *:[div:not([class*="w-"])]:w-full',
          className,
        )}
      >
        {children}
      </div>
    </div>
  );
}

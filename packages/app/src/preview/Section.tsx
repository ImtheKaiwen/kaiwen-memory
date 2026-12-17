import { tKey, useTranslation, type ParseKeys } from '@kaiwen-technologies/i18n';
import { Badge, cn } from '@kaiwen-technologies/ui';
import * as React from 'react';
import { docsUrl } from './catalogue';
import type { SectionId } from './data';

export function SyntheticBadge() {
  const { t } = useTranslation();
  return <Badge variant="outline">{t('common.syntheticData')}</Badge>;
}

function useReady(id: string, deferred: boolean, host: HTMLElement | null): boolean {
  const [seen, setSeen] = React.useState(false);
  const [hashed, setHashed] = React.useState(() => window.location.hash === `#${id}`);
  React.useEffect(() => {
    const onHash = () => setHashed(window.location.hash === `#${id}`);
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, [id]);
  React.useEffect(() => {
    if (!deferred || !host || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setSeen(true);
          observer.disconnect();
        }
      },
      { rootMargin: '800px 0px' },
    );
    observer.observe(host);
    return () => observer.disconnect();
  }, [deferred, host]);
  return !deferred || seen || hashed || typeof IntersectionObserver === 'undefined';
}

export function Section({
  id,
  synthetic = true,
  frame = true,
  deferred = false,
  children,
}: {
  id: SectionId;
  /**
   * Render the content only when the section is near the viewport (or targeted by the URL hash). The heading and the
   * section element exist from the start, so navigation links and shortcuts keep working. Used by the heavy gallery
   * sections so that the page does not mount every example at once.
   */
  deferred?: boolean;
  /** Wrap the content in one neutral card. Gallery sections pass `false`: every `Example` is its own card. */
  frame?: boolean;
  /** Sections that show synthetic data carry the "synthetic preview data" label. */
  synthetic?: boolean;
  children: React.ReactNode;
}) {
  const { t } = useTranslation();
  const headingId = `section-${id}-title`;
  const [host, setHost] = React.useState<HTMLElement | null>(null);
  const ready = useReady(id, deferred, host);
  return (
    <section ref={setHost} id={id} aria-labelledby={headingId} className="min-w-0 scroll-mt-24">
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
        {ready ? children : <div aria-hidden="true" className="min-h-48" />}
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

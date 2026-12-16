import { tKey, useTranslation, type ParseKeys } from '@kaiwen-technologies/i18n';
import { Badge } from '@kaiwen-technologies/ui';
import * as React from 'react';
import type { SectionId } from './data';

export function SyntheticBadge() {
  const { t } = useTranslation();
  return <Badge variant="outline">{t('common.syntheticData')}</Badge>;
}

export function Section({
  id,
  synthetic = true,
  children,
}: {
  id: SectionId;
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
        data-slot="preview-frame"
        className="grid min-w-0 grid-cols-1 gap-4 rounded-xl border bg-card p-4 text-card-foreground sm:p-6"
      >
        {children}
      </div>
    </section>
  );
}

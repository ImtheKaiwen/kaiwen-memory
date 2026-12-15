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
    <section id={id} aria-labelledby={headingId} className="min-w-0 scroll-mt-24 border-b pb-8">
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
      <div className="grid min-w-0 grid-cols-1 gap-4">{children}</div>
    </section>
  );
}

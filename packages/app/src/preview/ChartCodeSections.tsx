import { useTranslation } from '@kaiwen-technologies/i18n';
import { Spinner } from '@kaiwen-technologies/ui';
import * as React from 'react';
import { Section } from './Section';

// Recharts and the Shiki core are only fetched when these sections come near the viewport (Section `deferred`)
// and then as separate chunks, so the rest of the preview does not load them.
const ChartExamples = React.lazy(() => import('./ChartExamples'));
const CodeExamples = React.lazy(() => import('./CodeExamples'));

function Loading() {
  const { t } = useTranslation();
  return (
    <div className="flex items-center gap-2 text-sm text-muted-foreground">
      <Spinner aria-label={t('preview.gallery.loading')} />
    </div>
  );
}

export function ChartsSection({ deferred = false }: { deferred?: boolean }) {
  return (
    <Section id="charts" frame={false} deferred={deferred}>
      <React.Suspense fallback={<Loading />}>
        <ChartExamples />
      </React.Suspense>
    </Section>
  );
}

export function CodeSection({ deferred = false }: { deferred?: boolean }) {
  return (
    <Section id="code" frame={false} deferred={deferred}>
      <React.Suspense fallback={<Loading />}>
        <CodeExamples />
      </React.Suspense>
    </Section>
  );
}

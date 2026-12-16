import { tKey, useTranslation, type ParseKeys } from '@kaiwen-technologies/i18n';
import { Alert, AlertDescription, AlertTitle, Badge } from '@kaiwen-technologies/ui';
import { CATALOGUE, docsUrl, type EntryStatus } from './catalogue';
import { Section } from './Section';

const STATUS_VARIANT: Record<EntryStatus, 'default' | 'secondary' | 'outline' | 'destructive'> = {
  existing: 'secondary',
  adopted: 'default',
  composition: 'default',
  pattern: 'outline',
  blockedCompat: 'destructive',
};

/** Documented compatibility exceptions (Founder decision 2026-12-17: no Radix or cmdk; the Base UI Toast is kept). */
const BLOCKED = ['command', 'sonner'] as const;

export function CatalogueSection() {
  const { t } = useTranslation();
  const counts = new Map<EntryStatus, number>();
  for (const e of CATALOGUE) counts.set(e.status, (counts.get(e.status) ?? 0) + 1);
  return (
    <Section id="catalogue" synthetic={false} frame={false}>
      <p className="max-w-prose text-sm text-muted-foreground">
        {t('preview.gallery.catalogue.intro', { count: CATALOGUE.length })}
      </p>
      <ul
        aria-label={t('preview.gallery.catalogue.summary')}
        className="flex flex-wrap gap-2 text-sm"
      >
        {[...counts.entries()].map(([status, n]) => (
          <li key={status}>
            <Badge variant={STATUS_VARIANT[status]}>
              {t(`preview.gallery.status.${status}`)}: {n}
            </Badge>
          </li>
        ))}
      </ul>
      <ul
        aria-label={t('preview.gallery.catalogue.list')}
        className="grid min-w-0 grid-cols-1 gap-2 sm:grid-cols-2 xl:grid-cols-3"
      >
        {CATALOGUE.map((e) => (
          <li
            key={e.name}
            className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 rounded-lg border bg-card p-3 text-sm"
          >
            <a
              href={docsUrl(e.name)}
              target="_blank"
              rel="noopener noreferrer"
              className="font-medium underline-offset-4 hover:underline"
            >
              {e.officialName}
            </a>
            <Badge variant={STATUS_VARIANT[e.status]}>
              {t(`preview.gallery.status.${e.status}`)}
            </Badge>
            {e.section ? (
              <a
                href={`#${e.section}`}
                className="ms-auto text-xs text-muted-foreground underline underline-offset-4 hover:text-foreground"
              >
                {t('preview.gallery.catalogue.example')}
                <span className="sr-only"> {e.officialName}</span>
              </a>
            ) : (
              <span className="ms-auto text-xs text-muted-foreground">
                {t('preview.gallery.catalogue.listedOnly')}
              </span>
            )}
          </li>
        ))}
      </ul>
    </Section>
  );
}

export function BlockedSection() {
  const { t } = useTranslation();
  return (
    <Section id="blocked" synthetic={false} frame={false}>
      <p className="max-w-prose text-sm text-muted-foreground">
        {t('preview.gallery.blocked.intro')}
      </p>
      <div className="grid min-w-0 gap-3 md:grid-cols-2">
        {BLOCKED.map((name) => (
          <Alert key={name}>
            <AlertTitle>
              <a
                href={docsUrl(name)}
                target="_blank"
                rel="noopener noreferrer"
                className="underline underline-offset-4"
              >
                {CATALOGUE.find((e) => e.name === name)?.officialName ?? name}
              </a>
            </AlertTitle>
            <AlertDescription>
              {tKey(t, `preview.gallery.blocked.${name}.reason` as ParseKeys)}
            </AlertDescription>
          </Alert>
        ))}
      </div>
    </Section>
  );
}

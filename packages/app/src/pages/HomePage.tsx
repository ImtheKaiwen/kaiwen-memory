import { useTranslation } from '@kaiwen-technologies/i18n';
import { Link } from 'react-router';
import { PageShell } from './PageShell';

/** Neutral placeholder: there is no product navigation yet. */
export function HomePage() {
  const { t } = useTranslation();
  return (
    <PageShell title={t('home.title')}>
      <p className="max-w-prose text-muted-foreground">{t('home.body')}</p>
      {/* the preview route does not exist in production builds; the link is shown only when it does */}
      {import.meta.env.DEV || import.meta.env.VITE_KAIWEN_PREVIEW === '1' ? (
        <Link className="mt-4 inline-block underline underline-offset-4" to="/preview">
          {t('home.previewLink')}
        </Link>
      ) : null}
    </PageShell>
  );
}

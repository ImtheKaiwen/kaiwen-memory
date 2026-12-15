import { useTranslation } from '@kaiwen-technologies/i18n';
import { Link } from 'react-router';
import { PageShell } from './PageShell';

export function NotFoundPage() {
  const { t } = useTranslation();
  return (
    <PageShell title={t('notFound.title')}>
      <p className="max-w-prose text-muted-foreground">{t('notFound.body')}</p>
      <Link className="mt-4 inline-block underline underline-offset-4" to="/">
        {t('notFound.back')}
      </Link>
    </PageShell>
  );
}

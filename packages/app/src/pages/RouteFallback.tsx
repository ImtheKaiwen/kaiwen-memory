import { useTranslation } from '@kaiwen-technologies/i18n';
import { LoadingState } from '@kaiwen-technologies/ui';

export function RouteFallback() {
  const { t } = useTranslation();
  return (
    <div className="mx-auto max-w-3xl p-6">
      <LoadingState label={t('common.loading')} />
    </div>
  );
}

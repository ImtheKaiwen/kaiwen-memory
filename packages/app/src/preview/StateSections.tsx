import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  DisconnectedState,
  EmptyState,
  ErrorState,
  LoadingState,
  PermissionDeniedState,
  ReadOnlyState,
  StatusIndicator,
  type Status,
} from '@kaiwen-technologies/ui';
import { Section } from './Section';

export function StatesSection() {
  const { t } = useTranslation();
  return (
    <Section id="states" synthetic={false}>
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
        <EmptyState
          headingLevel={3}
          title={t('preview.states.emptyTitle')}
          description={t('preview.states.emptyBody')}
        />
        <LoadingState label={t('preview.states.loading')} />
        <ErrorState
          headingLevel={3}
          title={t('preview.states.errorTitle')}
          description={t('preview.states.errorBody')}
          code="TIMEOUT"
          retryLabel={t('common.retry')}
          onRetry={() => {}}
        />
        <PermissionDeniedState
          headingLevel={3}
          title={t('preview.states.deniedTitle')}
          description={t('preview.states.deniedBody')}
        />
        <DisconnectedState
          headingLevel={3}
          title={t('preview.states.disconnectedTitle')}
          description={t('preview.states.disconnectedBody')}
          retryLabel={t('common.retry')}
          onRetry={() => {}}
        />
        <ReadOnlyState
          headingLevel={3}
          title={t('preview.states.readOnlyTitle')}
          description={t('preview.states.readOnlyBody')}
        />
      </div>
    </Section>
  );
}

const STATUSES: {
  status: Status;
  key: 'healthy' | 'degraded' | 'failed' | 'pending' | 'unknown';
}[] = [
  { status: 'success', key: 'healthy' },
  { status: 'warning', key: 'degraded' },
  { status: 'danger', key: 'failed' },
  { status: 'info', key: 'pending' },
  { status: 'neutral', key: 'unknown' },
];

export function StatusSection() {
  const { t } = useTranslation();
  return (
    <Section id="status" synthetic={false}>
      <div className="flex flex-wrap gap-2">
        {STATUSES.map((s) => (
          <StatusIndicator key={s.key} status={s.status} label={t(`status.${s.key}`)} />
        ))}
      </div>
    </Section>
  );
}

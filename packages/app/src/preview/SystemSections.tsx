import {
  GENERIC_ERROR_CODES,
  errorMessageKey,
  formatDate,
  formatDateTime,
  formatNumber,
  formatRelativeTime,
  tKey,
  useTranslation,
} from '@kaiwen-technologies/i18n';
import { queryKeys, type DiscardReason } from '@kaiwen-technologies/api-client';
import {
  EXPECTED_CONTRACT_VERSION,
  MockPlatformAdapter,
  SYNTHETIC_IDENTITY,
} from '@kaiwen-technologies/platform';
import {
  Button,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '@kaiwen-technologies/ui';
import { useQueryClient } from '@tanstack/react-query';
import * as React from 'react';
import { useLocale } from '../state/appearance';
import { useCommandPalette } from '../state/command-provider';
import { useInvalidation } from '../state/invalidation-provider';
import { useDaemonConnection, usePlatform } from '../state/platform';
import { useRegisteredShortcuts } from '../state/shortcut-provider';
import { Section } from './Section';

export function PaletteSection() {
  const { t } = useTranslation();
  const { setOpen } = useCommandPalette();
  const shortcuts = useRegisteredShortcuts();
  return (
    <Section id="palette" synthetic={false}>
      <div className="flex flex-wrap items-center gap-3">
        <Button variant="outline" onClick={() => setOpen(true)}>
          {t('preview.palette.open')}
        </Button>
        <span className="text-sm text-muted-foreground">{t('preview.palette.hint')}</span>
      </div>
      <h3 className="text-sm font-medium">{t('preview.palette.registered')}</h3>
      <ul className="grid gap-1 text-sm">
        {shortcuts.map((s) => (
          <li key={s.id} className="flex items-center gap-2">
            <kbd className="rounded border px-1.5 py-0.5 font-mono text-xs">
              {s.combo.replace('Mod', 'Ctrl/Cmd')}
            </kbd>
            <span>{tKey(t, s.descriptionKey)}</span>
          </li>
        ))}
      </ul>
    </Section>
  );
}

const SAMPLE_ERRORS: { code: string; status: number }[] = [
  ...GENERIC_ERROR_CODES.slice(0, 4).map((code) => ({
    code,
    status: code === 'NOT_FOUND' ? 404 : 400,
  })),
  { code: 'CONFLICT', status: 409 },
  { code: 'TIMEOUT', status: 504 },
  { code: 'MEMORY_REDACTED', status: 409 },
  { code: 'SOME_FUTURE_CODE', status: 503 },
];

export function FormatSection() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  // a fixed instant so the preview is deterministic
  const instant = new Date(Date.UTC(2026, 11, 14, 15, 30));
  const now = new Date(Date.UTC(2026, 11, 15, 12, 0));
  return (
    <Section id="format">
      <dl className="grid grid-cols-1 gap-2 text-sm break-words sm:grid-cols-[10rem_minmax(0,1fr)]">
        <dt className="font-medium">{t('preview.format.date')}</dt>
        <dd>
          {formatDate(locale, instant, { dateStyle: 'full', timeZone: 'UTC' })} ·{' '}
          {formatDateTime(locale, instant, 'UTC')}
        </dd>
        <dt className="font-medium">{t('preview.format.number')}</dt>
        <dd>{formatNumber(locale, 1234567.891, { maximumFractionDigits: 2 })}</dd>
        <dt className="font-medium">{t('preview.format.relative')}</dt>
        <dd>
          {formatRelativeTime(locale, instant, now)} ·{' '}
          {formatRelativeTime(locale, new Date(Date.UTC(2026, 11, 17)), now)}
        </dd>
      </dl>
      <p className="text-sm text-muted-foreground">{t('preview.format.unknownCode')}</p>
      <div className="overflow-x-auto rounded-lg border">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead scope="col">{t('preview.format.errorCode')}</TableHead>
              <TableHead scope="col">{t('preview.format.errorStatus')}</TableHead>
              <TableHead scope="col">{t('preview.format.errorMessage')}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {SAMPLE_ERRORS.map((e) => (
              <TableRow key={e.code}>
                <TableCell className="font-mono text-xs">{e.code}</TableCell>
                <TableCell>{e.status}</TableCell>
                <TableCell>{t(errorMessageKey(e))}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </div>
    </Section>
  );
}

export function KeyboardSection() {
  const { t } = useTranslation();
  return (
    <Section id="keyboard" synthetic={false}>
      <ul className="grid list-disc gap-1 pl-5 text-sm">
        <li>{t('preview.keyboard.one')}</li>
        <li>{t('preview.keyboard.two')}</li>
        <li>{t('preview.keyboard.three')}</li>
        <li>{t('preview.keyboard.four')}</li>
        <li>{t('preview.keyboard.five')}</li>
      </ul>
    </Section>
  );
}

export function LayoutSection() {
  const { t } = useTranslation();
  return (
    <Section id="layout" synthetic={false}>
      <p className="text-sm">{t('preview.layout.body')}</p>
    </Section>
  );
}

const REASONS: DiscardReason[] = [
  'authorization_changed',
  'credential_changed',
  'workspace_changed',
  'redaction',
  'session_purge',
  'vault_replaced',
];

function useCachedQueryCount(): number {
  const queryClient = useQueryClient();
  const cache = queryClient.getQueryCache();
  return React.useSyncExternalStore(
    (cb) => cache.subscribe(cb),
    () => cache.getAll().length,
    () => 0,
  );
}

export function CacheSection() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { controller } = useInvalidation();
  const platform = usePlatform();
  const connection = useDaemonConnection();
  const count = useCachedQueryCount();

  function seed() {
    queryClient.setQueryData(queryKeys.workspace('synthetic-ws').memory('syn-00001'), {
      synthetic: true,
    });
    queryClient.setQueryData(queryKeys.workspace('synthetic-ws').search({ q: 'synthetic' }), {
      synthetic: true,
    });
    queryClient.setQueryData(queryKeys.workspace('other-ws').memory('syn-00002'), {
      synthetic: true,
    });
    queryClient.setQueryData(queryKeys.daemon.health(), { synthetic: true });
  }

  const mock = platform instanceof MockPlatformAdapter ? platform : null;
  return (
    <Section id="cache">
      <p className="text-sm">{t('preview.cache.body')}</p>
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="outline" onClick={seed}>
          {t('preview.cache.seed')}
        </Button>
        <output className="text-sm text-muted-foreground" aria-live="polite">
          {t('preview.cache.cached', { count })}
        </output>
      </div>
      <div className="flex flex-wrap gap-2">
        {REASONS.map((reason) => (
          <Button
            key={reason}
            variant="secondary"
            size="sm"
            onClick={() => void controller.discard(reason, 'synthetic-ws')}
          >
            {t('preview.cache.discard', { reason: t(`preview.cache.reasons.${reason}`) })}
          </Button>
        ))}
      </div>
      {mock ? (
        <div
          className="flex flex-wrap items-center gap-2"
          role="group"
          aria-label={t('preview.cache.connection')}
        >
          <Button
            variant="outline"
            size="sm"
            onClick={() => mock.setConnection({ state: 'unavailable', reason: 'not_running' })}
          >
            {t('preview.cache.simulateDown')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              mock.setConnection({
                state: 'connected',
                apiVersion: 'v1',
                expectedContractVersion: EXPECTED_CONTRACT_VERSION,
                identity: SYNTHETIC_IDENTITY,
              })
            }
          >
            {t('preview.cache.simulateUp')}
          </Button>
          <Button
            variant="outline"
            size="sm"
            onClick={() =>
              mock.setConnection({
                state: 'connected',
                apiVersion: 'v1',
                expectedContractVersion: EXPECTED_CONTRACT_VERSION,
                identity: { ...SYNTHETIC_IDENTITY, instanceId: `synthetic-instance-${Date.now()}` },
              })
            }
          >
            {t('preview.cache.simulateOtherVault')}
          </Button>
          <span className="text-sm text-muted-foreground">
            {t(
              connection.state === 'connected'
                ? 'daemon.connected'
                : connection.state === 'connecting'
                  ? 'daemon.connecting'
                  : 'daemon.unavailable',
            )}
          </span>
        </div>
      ) : null}
    </Section>
  );
}

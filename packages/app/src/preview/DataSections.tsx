import { formatDate, formatNumber, useTranslation } from '@kaiwen-technologies/i18n';
import { DataTable, VirtualList, type ColumnDef } from '@kaiwen-technologies/ui';
import * as React from 'react';
import { useLocale } from '../state/appearance';
import { SYNTHETIC_ROW_COUNT, syntheticPage, syntheticRow, type SyntheticRow } from './data';
import { Section } from './Section';

const PAGE_SIZE = 5;

export function TableSection() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  const [pageIndex, setPageIndex] = React.useState(0);
  const pageCount = Math.ceil(SYNTHETIC_ROW_COUNT / PAGE_SIZE);
  const rows = React.useMemo(() => syntheticPage(pageIndex, PAGE_SIZE), [pageIndex]);
  const columns = React.useMemo<ColumnDef<SyntheticRow, unknown>[]>(
    () => [
      { accessorKey: 'title', header: t('preview.table.title') },
      {
        accessorKey: 'kind',
        header: t('preview.table.kind'),
        cell: ({ row }) =>
          t(
            row.original.kind === 'fact'
              ? 'preview.forms.kindFact'
              : row.original.kind === 'decision'
                ? 'preview.forms.kindDecision'
                : 'preview.forms.kindPreference',
          ),
      },
      {
        accessorKey: 'updated',
        header: t('preview.table.updated'),
        cell: ({ row }) =>
          formatDate(locale, row.original.updated, { dateStyle: 'medium', timeZone: 'UTC' }),
      },
    ],
    [t, locale],
  );
  return (
    <Section id="table">
      <DataTable
        columns={columns}
        data={rows}
        getRowId={(r) => r.id}
        labels={{
          caption: t('preview.table.caption'),
          previous: t('common.previous'),
          next: t('common.next'),
          pageSummary: t('preview.table.summary', {
            page: formatNumber(locale, pageIndex + 1),
            total: formatNumber(locale, pageCount),
          }),
          loading: t('preview.table.loading'),
          empty: t('preview.table.empty'),
          paginationLabel: t('preview.table.pages'),
        }}
        pagination={{ pageIndex, pageSize: PAGE_SIZE, pageCount, onPageChange: setPageIndex }}
      />
    </Section>
  );
}

export function VirtualSection() {
  const { t } = useTranslation();
  const { locale } = useLocale();
  return (
    <Section id="virtual">
      <p className="text-sm text-muted-foreground">{t('preview.virtual.note')}</p>
      <VirtualList
        label={t('preview.virtual.label', { rows: formatNumber(locale, SYNTHETIC_ROW_COUNT) })}
        count={SYNTHETIC_ROW_COUNT}
        estimateSize={40}
        height={320}
        renderItem={(i) => {
          const row = syntheticRow(i);
          return (
            <div className="flex h-full items-center gap-3 border-b px-3 text-sm">
              <span className="font-mono text-xs text-muted-foreground">{row.id}</span>
              <span className="truncate">
                {t('preview.virtual.row', { index: formatNumber(locale, i + 1) })}
              </span>
            </div>
          );
        }}
      />
    </Section>
  );
}

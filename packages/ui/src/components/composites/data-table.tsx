import { flexRender, getCoreRowModel, useReactTable, type ColumnDef } from '@tanstack/react-table';
import * as React from 'react';
import { Button } from '../ui/button';
import {
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from '../ui/table';
import { LoadingState } from './states';

/** Server-side pagination state: the table never slices data itself. */
export interface DataTablePagination {
  /** Zero-based page index. */
  pageIndex: number;
  pageSize: number;
  /** Total number of pages when known (omit for cursor pagination with an unknown total). */
  pageCount?: number;
  /** Whether a next page exists (required for cursor pagination). */
  hasNextPage?: boolean;
  onPageChange: (pageIndex: number) => void;
}

export interface DataTableLabels {
  /** Visible caption, also the table's accessible name. */
  caption: string;
  previous: string;
  next: string;
  /** "Page 2 of 5" style summary (translated by the caller). */
  pageSummary: string;
  loading: string;
  /** Shown instead of rows when `data` is empty and not loading. */
  empty: React.ReactNode;
  paginationLabel: string;
}

export interface DataTableProps<TData> {
  columns: ColumnDef<TData, unknown>[];
  data: TData[];
  getRowId: (row: TData) => string;
  labels: DataTableLabels;
  pagination?: DataTablePagination;
  loading?: boolean;
}

export function DataTable<TData>({
  columns,
  data,
  getRowId,
  labels,
  pagination,
  loading = false,
}: DataTableProps<TData>) {
  // eslint-disable-next-line react-hooks/incompatible-library -- TanStack hooks are fine without the React Compiler (not used)
  const table = useReactTable({
    data,
    columns,
    getRowId,
    getCoreRowModel: getCoreRowModel(),
    manualPagination: true,
    ...(pagination?.pageCount !== undefined ? { pageCount: pagination.pageCount } : {}),
    state: {
      pagination: {
        pageIndex: pagination?.pageIndex ?? 0,
        pageSize: pagination?.pageSize ?? data.length,
      },
    },
  });
  const rows = table.getRowModel().rows;
  const canPrev = (pagination?.pageIndex ?? 0) > 0;
  const canNext =
    pagination?.hasNextPage ??
    (pagination?.pageCount !== undefined ? pagination.pageIndex + 1 < pagination.pageCount : false);
  return (
    <div data-slot="data-table" className="grid gap-3">
      <div className="overflow-x-auto rounded-lg border">
        <Table aria-busy={loading}>
          <TableCaption className="sr-only">{labels.caption}</TableCaption>
          <TableHeader>
            {table.getHeaderGroups().map((group) => (
              <TableRow key={group.id}>
                {group.headers.map((header) => (
                  <TableHead key={header.id} scope="col">
                    {header.isPlaceholder
                      ? null
                      : flexRender(header.column.columnDef.header, header.getContext())}
                  </TableHead>
                ))}
              </TableRow>
            ))}
          </TableHeader>
          <TableBody>
            {rows.map((row) => (
              <TableRow key={row.id}>
                {row.getVisibleCells().map((cell) => (
                  <TableCell key={cell.id}>
                    {flexRender(cell.column.columnDef.cell, cell.getContext())}
                  </TableCell>
                ))}
              </TableRow>
            ))}
            {!loading && rows.length === 0 ? (
              <TableRow>
                <TableCell
                  colSpan={columns.length}
                  className="h-24 text-center text-muted-foreground"
                >
                  {labels.empty}
                </TableCell>
              </TableRow>
            ) : null}
          </TableBody>
        </Table>
      </div>
      {loading ? <LoadingState label={labels.loading} rows={1} /> : null}
      {pagination ? (
        <nav
          aria-label={labels.paginationLabel}
          className="flex items-center justify-between gap-2"
        >
          <span className="text-sm text-muted-foreground" aria-live="polite">
            {labels.pageSummary}
          </span>
          <div className="flex gap-2">
            <Button
              variant="outline"
              size="sm"
              disabled={!canPrev || loading}
              onClick={() => pagination.onPageChange(pagination.pageIndex - 1)}
            >
              {labels.previous}
            </Button>
            <Button
              variant="outline"
              size="sm"
              disabled={!canNext || loading}
              onClick={() => pagination.onPageChange(pagination.pageIndex + 1)}
            >
              {labels.next}
            </Button>
          </div>
        </nav>
      ) : null}
    </div>
  );
}

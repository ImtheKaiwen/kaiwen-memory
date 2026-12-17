import type { Locale } from './locales';

export type DateInput = Date | number | string;
const toDate = (v: DateInput) => (v instanceof Date ? v : new Date(v));

export function formatDate(
  locale: Locale,
  value: DateInput,
  options?: Intl.DateTimeFormatOptions,
): string {
  return new Intl.DateTimeFormat(locale, options ?? { dateStyle: 'medium' }).format(toDate(value));
}

export function formatDateTime(locale: Locale, value: DateInput, timeZone?: string): string {
  return new Intl.DateTimeFormat(locale, {
    dateStyle: 'medium',
    timeStyle: 'short',
    ...(timeZone ? { timeZone } : {}),
  }).format(toDate(value));
}

export function formatNumber(
  locale: Locale,
  value: number,
  options?: Intl.NumberFormatOptions,
): string {
  return new Intl.NumberFormat(locale, options).format(value);
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ['year', 365 * 24 * 3600],
  ['month', 30 * 24 * 3600],
  ['week', 7 * 24 * 3600],
  ['day', 24 * 3600],
  ['hour', 3600],
  ['minute', 60],
  ['second', 1],
];

/** "3 hours ago" / "3 saat önce": picks the largest sensible unit; `now` is injectable for tests. */
export function formatRelativeTime(
  locale: Locale,
  value: DateInput,
  now: DateInput = Date.now(),
): string {
  const diffSeconds = Math.round((toDate(value).getTime() - toDate(now).getTime()) / 1000);
  const rtf = new Intl.RelativeTimeFormat(locale, { numeric: 'auto' });
  const abs = Math.abs(diffSeconds);
  for (const [unit, size] of UNITS) {
    if (abs >= size || unit === 'second') {
      return rtf.format(Math.round(diffSeconds / size), unit);
    }
  }
  return rtf.format(0, 'second');
}

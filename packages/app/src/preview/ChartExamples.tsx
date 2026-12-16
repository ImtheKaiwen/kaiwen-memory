import { formatDate, formatNumber, useTranslation, type Locale } from '@kaiwen-technologies/i18n';
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
  ChartContainer,
  ChartLegend,
  ChartLegendContent,
  ChartTooltip,
  ChartTooltipContent,
  type ChartConfig,
} from '@kaiwen-technologies/ui';
import { TrendingUpIcon } from 'lucide-react';
import * as React from 'react';
import {
  Area,
  AreaChart,
  Bar,
  BarChart,
  CartesianGrid,
  Label,
  Line,
  LineChart,
  Pie,
  PieChart,
  PolarAngleAxis,
  PolarGrid,
  PolarRadiusAxis,
  Radar,
  RadarChart,
  RadialBar,
  RadialBarChart,
  XAxis,
} from 'recharts';
import { Example } from './Section';

/*
 * The six chart types of the official base-vega `chart-example` (Area, Bar, Line, Pie, Radar, Radial), with the
 * official props, classes and colour tokens. Only the data and the strings differ: synthetic counts of synthetic
 * memories instead of browser visitors, translated labels, months and numbers formatted for the active locale.
 * This module is loaded lazily (React.lazy) only when the "charts" section is near the viewport.
 * One class addition: the square charts (Pie, Radar, Radial) add `w-full max-w-[…]` next to the official
 * `mx-auto aspect-square max-h-[…]`, because the base-vega CardContent is a flex column, where `mx-auto` alone
 * shrinks the chart container to zero width (verified in a real browser on 2026-12-17).
 */

/** Month index (0-based) of each synthetic data point, January to June 2026. */
const MONTHS = [0, 1, 2, 3, 4, 5] as const;
const FACTS = [186, 305, 237, 73, 209, 214] as const;
const DECISIONS = [80, 200, 120, 190, 130, 140] as const;

function useChartLocale(): Locale {
  const { i18n } = useTranslation();
  return i18n.language.startsWith('tr') ? 'tr' : 'en';
}

function monthLabel(locale: Locale, month: number, style: 'short' | 'long') {
  return formatDate(locale, Date.UTC(2026, month, 15), { month: style, timeZone: 'UTC' });
}

function useSeriesConfig() {
  const { t } = useTranslation();
  return React.useMemo(
    () =>
      ({
        facts: { label: t('preview.gallery.charts.facts'), color: 'var(--chart-1)' },
        decisions: { label: t('preview.gallery.charts.decisions'), color: 'var(--chart-2)' },
      }) satisfies ChartConfig,
    [t],
  );
}

function useMonthlyData() {
  return React.useMemo(
    () => MONTHS.map((month, i) => ({ month, facts: FACTS[i] ?? 0, decisions: DECISIONS[i] ?? 0 })),
    [],
  );
}

function Trend() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  return (
    <div className="flex items-center gap-2 leading-none font-medium">
      {t('preview.gallery.charts.trend', {
        value: formatNumber(locale, 0.052, { style: 'percent', maximumFractionDigits: 1 }),
      })}
      <TrendingUpIcon aria-hidden="true" className="size-4" />
    </div>
  );
}

function Range() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  return (
    <>
      {t('preview.gallery.charts.range', {
        from: monthLabel(locale, 0, 'long'),
        to: monthLabel(locale, 5, 'long'),
        year: 2026,
      })}
    </>
  );
}

function AreaExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const config = useSeriesConfig();
  const data = useMonthlyData();
  return (
    <Example slug="chart" name="Chart · Area">
      <Card className="w-full">
        <CardHeader>
          <CardTitle>{t('preview.gallery.charts.areaTitle')}</CardTitle>
          <CardDescription>{t('preview.gallery.charts.description')}</CardDescription>
        </CardHeader>
        <CardContent>
          <ChartContainer config={config}>
            <AreaChart accessibilityLayer data={data} margin={{ left: 12, right: 12 }}>
              <CartesianGrid vertical={false} />
              <XAxis
                dataKey="month"
                tickLine={false}
                axisLine={false}
                tickMargin={8}
                tickFormatter={(value: number) => monthLabel(locale, value, 'short')}
              />
              <ChartTooltip
                cursor={false}
                content={
                  <ChartTooltipContent
                    indicator="line"
                    labelFormatter={(_, payload) =>
                      monthLabel(locale, Number(payload[0]?.payload?.month ?? 0), 'long')
                    }
                  />
                }
              />
              <Area
                dataKey="facts"
                type="natural"
                fill="var(--color-facts)"
                fillOpacity={0.4}
                stroke="var(--color-facts)"
              />
            </AreaChart>
          </ChartContainer>
        </CardContent>
        <CardFooter>
          <div className="grid gap-2">
            <Trend />
            <div className="leading-none text-muted-foreground">
              <Range />
            </div>
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

function BarExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const config = useSeriesConfig();
  const data = useMonthlyData();
  return (
    <Example slug="chart" name="Chart · Bar">
      <Card className="w-full">
        <CardHeader>
          <CardTitle>{t('preview.gallery.charts.barTitle')}</CardTitle>
          <CardDescription>
            <Range />
          </CardDescription>
        </CardHeader>
        <CardContent>
          <ChartContainer config={config}>
            <BarChart accessibilityLayer data={data}>
              <CartesianGrid vertical={false} />
              <XAxis
                dataKey="month"
                tickLine={false}
                tickMargin={10}
                axisLine={false}
                tickFormatter={(value: number) => monthLabel(locale, value, 'short')}
              />
              <ChartTooltip
                cursor={false}
                content={
                  <ChartTooltipContent
                    indicator="dashed"
                    labelFormatter={(_, payload) =>
                      monthLabel(locale, Number(payload[0]?.payload?.month ?? 0), 'long')
                    }
                  />
                }
              />
              <ChartLegend content={<ChartLegendContent />} />
              <Bar dataKey="facts" fill="var(--color-facts)" radius={4} />
              <Bar dataKey="decisions" fill="var(--color-decisions)" radius={4} />
            </BarChart>
          </ChartContainer>
        </CardContent>
        <CardFooter className="flex-col items-start gap-2">
          <Trend />
          <div className="leading-none text-muted-foreground">
            {t('preview.gallery.charts.description')}
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

function LineExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const config = useSeriesConfig();
  const data = useMonthlyData();
  return (
    <Example slug="chart" name="Chart · Line">
      <Card className="w-full">
        <CardHeader>
          <CardTitle>{t('preview.gallery.charts.lineTitle')}</CardTitle>
          <CardDescription>
            <Range />
          </CardDescription>
        </CardHeader>
        <CardContent>
          <ChartContainer config={config}>
            <LineChart accessibilityLayer data={data} margin={{ left: 12, right: 12 }}>
              <CartesianGrid vertical={false} />
              <XAxis
                dataKey="month"
                tickLine={false}
                axisLine={false}
                tickMargin={8}
                tickFormatter={(value: number) => monthLabel(locale, value, 'short')}
              />
              <ChartTooltip
                cursor={false}
                content={
                  <ChartTooltipContent
                    labelFormatter={(_, payload) =>
                      monthLabel(locale, Number(payload[0]?.payload?.month ?? 0), 'long')
                    }
                  />
                }
              />
              <Line
                dataKey="facts"
                type="monotone"
                stroke="var(--color-facts)"
                strokeWidth={2}
                dot={false}
              />
              <Line
                dataKey="decisions"
                type="monotone"
                stroke="var(--color-decisions)"
                strokeWidth={2}
                dot={false}
              />
            </LineChart>
          </ChartContainer>
        </CardContent>
        <CardFooter>
          <div className="grid gap-2">
            <Trend />
            <div className="leading-none text-muted-foreground">
              {t('preview.gallery.charts.description')}
            </div>
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

const KIND_VALUES = [
  { kind: 'fact', count: 275 },
  { kind: 'decision', count: 200 },
  { kind: 'preference', count: 287 },
  { kind: 'procedure', count: 173 },
  { kind: 'other', count: 190 },
] as const;

function PieExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const config = React.useMemo(
    () =>
      ({
        count: { label: t('preview.gallery.charts.memories') },
        fact: { label: t('preview.gallery.charts.kinds.fact'), color: 'var(--chart-1)' },
        decision: { label: t('preview.gallery.charts.kinds.decision'), color: 'var(--chart-2)' },
        preference: {
          label: t('preview.gallery.charts.kinds.preference'),
          color: 'var(--chart-3)',
        },
        procedure: { label: t('preview.gallery.charts.kinds.procedure'), color: 'var(--chart-4)' },
        other: { label: t('preview.gallery.charts.kinds.other'), color: 'var(--chart-5)' },
      }) satisfies ChartConfig,
    [t],
  );
  const data = React.useMemo(
    () => KIND_VALUES.map((d) => ({ ...d, fill: `var(--color-${d.kind})` })),
    [],
  );
  const total = KIND_VALUES.reduce((sum, d) => sum + d.count, 0);
  return (
    <Example slug="chart" name="Chart · Pie">
      <Card className="w-full">
        <CardHeader className="items-center pb-0">
          <CardTitle>{t('preview.gallery.charts.pieTitle')}</CardTitle>
          <CardDescription>
            <Range />
          </CardDescription>
        </CardHeader>
        <CardContent className="flex-1 pb-0">
          <ChartContainer
            config={config}
            className="mx-auto aspect-square w-full max-w-[250px] max-h-[250px]"
          >
            <PieChart>
              <ChartTooltip cursor={false} content={<ChartTooltipContent hideLabel />} />
              <Pie data={data} dataKey="count" nameKey="kind" innerRadius={60} strokeWidth={5}>
                <Label
                  content={({ viewBox }) => {
                    if (viewBox && 'cx' in viewBox && 'cy' in viewBox) {
                      return (
                        <text
                          x={viewBox.cx}
                          y={viewBox.cy}
                          textAnchor="middle"
                          dominantBaseline="middle"
                        >
                          <tspan
                            x={viewBox.cx}
                            y={viewBox.cy}
                            className="fill-foreground text-3xl font-bold"
                          >
                            {formatNumber(locale, total)}
                          </tspan>
                          <tspan
                            x={viewBox.cx}
                            y={(viewBox.cy || 0) + 24}
                            className="fill-muted-foreground"
                          >
                            {t('preview.gallery.charts.memories')}
                          </tspan>
                        </text>
                      );
                    }
                    return null;
                  }}
                />
              </Pie>
            </PieChart>
          </ChartContainer>
        </CardContent>
        <CardFooter className="flex-col gap-2">
          <Trend />
          <div className="leading-none text-muted-foreground">
            {t('preview.gallery.charts.description')}
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

function RadarExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const config = useSeriesConfig();
  const data = useMonthlyData();
  return (
    <Example slug="chart" name="Chart · Radar">
      <Card className="w-full">
        <CardHeader className="items-center pb-4">
          <CardTitle>{t('preview.gallery.charts.radarTitle')}</CardTitle>
          <CardDescription>{t('preview.gallery.charts.description')}</CardDescription>
        </CardHeader>
        <CardContent className="pb-0">
          <ChartContainer
            config={config}
            className="mx-auto aspect-square w-full max-w-[250px] max-h-[250px]"
          >
            <RadarChart data={data}>
              <ChartTooltip
                cursor={false}
                content={
                  <ChartTooltipContent
                    indicator="line"
                    labelFormatter={(_, payload) =>
                      monthLabel(locale, Number(payload[0]?.payload?.month ?? 0), 'long')
                    }
                  />
                }
              />
              <PolarAngleAxis
                dataKey="month"
                tickFormatter={(value: number) => monthLabel(locale, value, 'short')}
              />
              <PolarGrid />
              <Radar dataKey="facts" fill="var(--color-facts)" fillOpacity={0.6} />
              <Radar dataKey="decisions" fill="var(--color-decisions)" />
            </RadarChart>
          </ChartContainer>
        </CardContent>
        <CardFooter className="flex-col gap-2">
          <Trend />
          <div className="leading-none text-muted-foreground">
            <Range />
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

function RadialExample() {
  const { t } = useTranslation();
  const locale = useChartLocale();
  const value = 826;
  const config = React.useMemo(
    () =>
      ({
        count: { label: t('preview.gallery.charts.memories') },
        reviewed: { label: t('preview.gallery.charts.reviewed'), color: 'var(--chart-2)' },
      }) satisfies ChartConfig,
    [t],
  );
  const data = React.useMemo(
    () => [{ status: 'reviewed', count: value, fill: 'var(--color-reviewed)' }],
    [],
  );
  return (
    <Example slug="chart" name="Chart · Radial">
      <Card className="w-full">
        <CardHeader>
          <CardTitle>{t('preview.gallery.charts.radialTitle')}</CardTitle>
          <CardDescription>
            <Range />
          </CardDescription>
        </CardHeader>
        <CardContent className="flex-1 pb-0">
          <ChartContainer
            config={config}
            className="mx-auto aspect-square w-full max-w-[210px] max-h-[210px]"
          >
            <RadialBarChart data={data} endAngle={100} innerRadius={64} outerRadius={94}>
              <PolarGrid
                gridType="circle"
                radialLines={false}
                stroke="none"
                className="first:fill-muted last:fill-background"
                polarRadius={[86, 74]}
              />
              <RadialBar dataKey="count" background />
              <PolarRadiusAxis tick={false} tickLine={false} axisLine={false}>
                <Label
                  content={({ viewBox }) => {
                    if (viewBox && 'cx' in viewBox && 'cy' in viewBox) {
                      return (
                        <text
                          x={viewBox.cx}
                          y={viewBox.cy}
                          textAnchor="middle"
                          dominantBaseline="middle"
                        >
                          <tspan
                            x={viewBox.cx}
                            y={viewBox.cy}
                            className="fill-foreground text-4xl font-bold"
                          >
                            {formatNumber(locale, value)}
                          </tspan>
                          <tspan
                            x={viewBox.cx}
                            y={(viewBox.cy || 0) + 24}
                            className="fill-muted-foreground"
                          >
                            {t('preview.gallery.charts.reviewed')}
                          </tspan>
                        </text>
                      );
                    }
                    return null;
                  }}
                />
              </PolarRadiusAxis>
            </RadialBarChart>
          </ChartContainer>
        </CardContent>
        <CardFooter className="flex-col gap-2">
          <Trend />
          <div className="leading-none text-muted-foreground">
            {t('preview.gallery.charts.description')}
          </div>
        </CardFooter>
      </Card>
    </Example>
  );
}

export default function ChartExamples() {
  return (
    <div className="grid min-w-0 gap-6 md:grid-cols-2">
      <AreaExample />
      <BarExample />
      <LineExample />
      <PieExample />
      <RadarExample />
      <RadialExample />
    </div>
  );
}

import { render, screen, waitFor } from '@testing-library/react';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { Bar, BarChart, CartesianGrid, XAxis } from 'recharts';
import {
  ChartContainer,
  ChartLegend,
  ChartLegendContent,
  ChartStyle,
  ChartTooltip,
  ChartTooltipContent,
  type ChartConfig,
} from '../src';
import { expectNoA11yViolations } from './axe';

// jsdom has no layout: recharts' ResponsiveContainer renders its children only after the ResizeObserver reports a
// size. This local shim (not a global one) reports a fixed 400x300 box once per observed element.
class SizedResizeObserver {
  constructor(private readonly callback: ResizeObserverCallback) {}
  observe(target: Element) {
    const entry = {
      target,
      contentRect: {
        width: 400,
        height: 300,
        x: 0,
        y: 0,
        top: 0,
        left: 0,
        right: 400,
        bottom: 300,
      },
    } as ResizeObserverEntry;
    queueMicrotask(() => this.callback([entry], this as unknown as ResizeObserver));
  }
  unobserve() {}
  disconnect() {}
}
const originalResizeObserver = window.ResizeObserver;
beforeAll(() => {
  window.ResizeObserver = SizedResizeObserver as unknown as typeof ResizeObserver;
});
afterAll(() => {
  window.ResizeObserver = originalResizeObserver;
});

const config = {
  events: { label: 'Events', color: 'var(--chart-1)' },
  errors: { label: 'Errors', theme: { light: '#111111', dark: '#eeeeee' } },
} satisfies ChartConfig;

const data = [
  { day: 'Mon', events: 12, errors: 1 },
  { day: 'Tue', events: 30, errors: 4 },
];

describe('Chart (official shadcn, recharts)', () => {
  it('ChartContainer renders its slot, a unique data-chart id and the chart SVG', async () => {
    const { container } = render(
      <ChartContainer config={config} id="t1" aria-label="Events per day" role="img">
        <BarChart data={data}>
          <CartesianGrid vertical={false} />
          <XAxis dataKey="day" />
          <Bar dataKey="events" fill="var(--color-events)" />
        </BarChart>
      </ChartContainer>,
    );
    const root = container.querySelector('[data-slot="chart"]');
    expect(root).toHaveAttribute('data-chart', 'chart-t1');
    await waitFor(() => expect(container.querySelector('svg.recharts-surface')).not.toBeNull());
  });

  it('ChartStyle emits per-theme CSS variables from color and theme config', () => {
    const { container } = render(<ChartStyle id="chart-x" config={config} />);
    const css = container.querySelector('style')?.innerHTML ?? '';
    expect(css).toContain('[data-chart=chart-x]');
    expect(css).toContain('--color-events: var(--chart-1);');
    expect(css).toContain('--color-errors: #111111;');
    expect(css).toContain('.dark [data-chart=chart-x]');
    expect(css).toContain('--color-errors: #eeeeee;');
  });

  it('ChartStyle renders nothing without colour config', () => {
    const { container } = render(<ChartStyle id="chart-y" config={{ a: { label: 'A' } }} />);
    expect(container.querySelector('style')).toBeNull();
  });

  it('ChartTooltipContent renders configured labels, formatted values and the heading', async () => {
    render(
      <ChartContainer config={config}>
        <ChartTooltipContent
          active
          label="events"
          payload={[
            {
              dataKey: 'events',
              name: 'events',
              value: 1234,
              graphicalItemId: 'events',
              color: '#000',
              payload: {},
            },
            {
              dataKey: 'errors',
              name: 'errors',
              value: 7,
              graphicalItemId: 'errors',
              color: '#000',
              payload: {},
            },
          ]}
        />
      </ChartContainer>,
    );
    expect((await screen.findAllByText('Events')).length).toBeGreaterThan(0);
    expect(screen.getByText('Errors')).toBeInTheDocument();
    expect(screen.getByText((1234).toLocaleString())).toBeInTheDocument();
    expect(screen.getByText('7')).toBeInTheDocument();
  });

  it('ChartTooltipContent uses a custom formatter and hides itself when inactive', async () => {
    const payload = [
      { dataKey: 'events', name: 'events', value: 5, graphicalItemId: 'events', payload: {} },
    ];
    const { container, rerender } = render(
      <ChartContainer config={config}>
        <ChartTooltipContent
          active
          payload={payload}
          hideLabel
          formatter={(value, name) => (
            <span data-testid="fmt">
              {String(name)}={String(value)} units
            </span>
          )}
        />
      </ChartContainer>,
    );
    expect(await screen.findByTestId('fmt')).toHaveTextContent('events=5 units');
    rerender(
      <ChartContainer config={config}>
        <ChartTooltipContent active={false} payload={payload} />
      </ChartContainer>,
    );
    expect(container.querySelector('.recharts-wrapper')).toBeNull();
    expect(screen.queryByTestId('fmt')).toBeNull();
  });

  it('ChartLegendContent renders the configured label of every series', async () => {
    render(
      <ChartContainer config={config}>
        <ChartLegendContent
          payload={[
            { value: 'events', dataKey: 'events', type: 'rect', color: '#111' },
            { value: 'errors', dataKey: 'errors', type: 'rect', color: '#222' },
            { value: 'hidden', dataKey: 'hidden', type: 'none', color: '#333' },
          ]}
        />
      </ChartContainer>,
    );
    expect(await screen.findByText('Events')).toBeInTheDocument();
    expect(screen.getByText('Errors')).toBeInTheDocument();
    expect(screen.queryByText('hidden')).toBeNull();
  });

  it('chart sub-components throw a clear error outside ChartContainer', () => {
    const spy = console.error;
    console.error = () => {};
    try {
      expect(() => render(<ChartLegendContent payload={[]} />)).toThrow(/ChartContainer/);
    } finally {
      console.error = spy;
    }
  });

  it('a full chart with tooltip and legend has no axe violations', async () => {
    const { container } = render(
      <main>
        <ChartContainer config={config} role="img" aria-label="Events and errors per day">
          <BarChart data={data} accessibilityLayer>
            <XAxis dataKey="day" />
            <ChartTooltip content={<ChartTooltipContent />} />
            <ChartLegend content={<ChartLegendContent />} />
            <Bar dataKey="events" fill="var(--color-events)" />
            <Bar dataKey="errors" fill="var(--color-errors)" />
          </BarChart>
        </ChartContainer>
      </main>,
    );
    await waitFor(() => expect(container.querySelector('svg.recharts-surface')).not.toBeNull());
    await expectNoA11yViolations(container);
  });
});

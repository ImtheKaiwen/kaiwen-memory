import { MockPlatformAdapter, type MockPlatformOptions } from '@kaiwen-technologies/platform';
import { render } from '@testing-library/react';
import axe from 'axe-core';
import * as React from 'react';
import { MemoryRouter, useRoutes } from 'react-router';
import { expect, vi } from 'vitest';
import { AppProviders } from '../src/AppProviders';
import { createRoutes } from '../src/routes';

function Routes({ previewEnabled }: { previewEnabled: boolean }) {
  return useRoutes(createRoutes({ previewEnabled }));
}

export function renderApp(
  options: {
    path?: string;
    previewEnabled?: boolean;
    platform?: MockPlatformAdapter;
    adapterOptions?: MockPlatformOptions;
  } = {},
) {
  const platform = options.platform ?? new MockPlatformAdapter(options.adapterOptions);
  const view = render(
    <AppProviders platform={platform}>
      <MemoryRouter initialEntries={[options.path ?? '/']}>
        <Routes previewEnabled={options.previewEnabled ?? true} />
      </MemoryRouter>
    </AppProviders>,
  );
  return { platform, ...view };
}

export async function expectNoA11yViolations(root: Element = document.body) {
  const result = await axe.run(root, {
    rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
  });
  expect(
    result.violations.map(
      (v) => `${v.id}: ${v.help} (${v.nodes.map((n) => n.target.join(' ')).join(' | ')})`,
    ),
  ).toEqual([]);
}

/** jsdom has no layout: give scroll containers a size so the virtualizer renders a window. */
export function mockLayout() {
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(320);
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(600);
}

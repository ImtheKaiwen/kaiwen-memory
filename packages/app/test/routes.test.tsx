import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ROUTE_REGISTRY, createRoutes, isPreviewEnabled, routeMeta } from '../src/routes';
import { renderApp } from './helpers';

describe('route registry', () => {
  it('has metadata for every route and marks the preview internal', () => {
    expect(ROUTE_REGISTRY.map((r) => r.id)).toEqual(['home', 'preview', 'not-found']);
    expect(routeMeta('preview')).toMatchObject({ path: '/preview', internal: true });
    expect(routeMeta('home').internal).toBe(false);
  });

  it('the preview is enabled in development or with VITE_KAIWEN_PREVIEW=1 only', () => {
    expect(isPreviewEnabled({ DEV: true })).toBe(true);
    expect(isPreviewEnabled({ DEV: false, VITE_KAIWEN_PREVIEW: '1' })).toBe(true);
    expect(isPreviewEnabled({ DEV: false })).toBe(false);
    expect(isPreviewEnabled({ DEV: false, VITE_KAIWEN_PREVIEW: '0' })).toBe(false);
    expect(isPreviewEnabled({})).toBe(false);
  });

  it('the production route table has no preview route', () => {
    expect(createRoutes({ previewEnabled: false }).map((r) => r.path)).toEqual(['/', '*']);
    expect(createRoutes({ previewEnabled: true }).map((r) => r.path)).toEqual([
      '/',
      '/preview',
      '*',
    ]);
  });
});

describe('routing', () => {
  it('renders the neutral home page with one h1 and a skip link', () => {
    renderApp({ path: '/' });
    expect(screen.getByRole('heading', { level: 1, name: 'Kaiwen Memory' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Skip to content' })).toHaveAttribute('href', '#main');
    expect(screen.getByRole('main')).toBeInTheDocument();
  });

  it('shows the generic not-found page for an unknown address', () => {
    renderApp({ path: '/nope/at/all' });
    expect(screen.getByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Go to the start page' })).toHaveAttribute('href', '/');
  });

  it('does not serve /preview when the preview is disabled', () => {
    renderApp({ path: '/preview', previewEnabled: false });
    expect(screen.getByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
  });

  it('lazy-loads /preview when enabled', async () => {
    renderApp({ path: '/preview' });
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Component preview' }),
    ).toBeInTheDocument();
  });
});

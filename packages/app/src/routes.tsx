import type { ParseKeys } from '@kaiwen-technologies/i18n';
import * as React from 'react';
import type { RouteObject } from 'react-router';
import { HomePage } from './pages/HomePage';
import { NotFoundPage } from './pages/NotFoundPage';
import { RouteFallback } from './pages/RouteFallback';

/** Metadata of every route (shared by every runtime; the product navigation is NOT designed here). */
export interface RouteMeta {
  id: 'home' | 'preview' | 'not-found';
  path: string;
  titleKey: ParseKeys;
  /** Internal routes are excluded from production builds unless explicitly enabled. */
  internal: boolean;
}

export const ROUTE_REGISTRY: readonly RouteMeta[] = [
  { id: 'home', path: '/', titleKey: 'routes.home', internal: false },
  { id: 'preview', path: '/preview', titleKey: 'routes.preview', internal: true },
  { id: 'not-found', path: '*', titleKey: 'routes.notFound', internal: false },
];

/** Pure rule behind the preview switch (tested); the build-time constant below inlines the same condition. */
export function isPreviewEnabled(env: { DEV?: boolean; VITE_KAIWEN_PREVIEW?: string }): boolean {
  return env.DEV === true || env.VITE_KAIWEN_PREVIEW === '1';
}

/**
 * The preview page is code-split and only referenced when the condition below holds. The condition is written
 * inline on `import.meta.env` so the bundler can replace it with a literal and drop the dynamic import (and with
 * it the preview chunk) from production builds.
 */
const PreviewPage =
  import.meta.env.DEV || import.meta.env.VITE_KAIWEN_PREVIEW === '1'
    ? React.lazy(() => import('./preview/PreviewPage'))
    : null;

export function routeMeta(id: RouteMeta['id']): RouteMeta {
  const meta = ROUTE_REGISTRY.find((r) => r.id === id);
  if (!meta) throw new Error(`Unknown route ${id}`);
  return meta;
}

export function createRoutes(options: { previewEnabled: boolean }): RouteObject[] {
  const routes: RouteObject[] = [{ path: routeMeta('home').path, element: <HomePage /> }];
  if (options.previewEnabled && PreviewPage) {
    routes.push({
      path: routeMeta('preview').path,
      element: (
        <React.Suspense fallback={<RouteFallback />}>
          <PreviewPage />
        </React.Suspense>
      ),
    });
  }
  routes.push({ path: routeMeta('not-found').path, element: <NotFoundPage /> });
  return routes;
}

/** Routes for the current build: the preview route exists in development or with VITE_KAIWEN_PREVIEW=1. */
export const defaultRoutes = (): RouteObject[] =>
  createRoutes({ previewEnabled: PreviewPage !== null });

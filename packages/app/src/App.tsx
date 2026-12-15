import type { PlatformAdapter } from '@kaiwen-technologies/platform';
import { BrowserRouter, useRoutes } from 'react-router';
import { AppProviders } from './AppProviders';
import { defaultRoutes } from './routes';

function AppRoutes() {
  return useRoutes(defaultRoutes());
}

/** The shared application: providers + routes. The host (web or desktop) supplies the platform adapter. */
export function App({ platform }: { platform: PlatformAdapter }) {
  return (
    <AppProviders platform={platform}>
      <BrowserRouter>
        <AppRoutes />
      </BrowserRouter>
    </AppProviders>
  );
}

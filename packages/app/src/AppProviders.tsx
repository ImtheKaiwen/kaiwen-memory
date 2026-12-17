import { createQueryClient } from '@kaiwen-technologies/api-client';
import { useTranslation } from '@kaiwen-technologies/i18n';
import type { PlatformAdapter } from '@kaiwen-technologies/platform';
import { Toaster, TooltipProvider } from '@kaiwen-technologies/ui';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import * as React from 'react';
import { AppearanceProvider, useLocale, useTheme } from './state/appearance';
import { CommandProvider, useCommands } from './state/command-provider';
import { InvalidationProvider } from './state/invalidation-provider';
import { PlatformProvider } from './state/platform';
import { ShortcutProvider } from './state/shortcut-provider';
import type { CommandDefinition } from './state/commands';

export interface AppProvidersProps {
  platform: PlatformAdapter;
  /** Inject a client in tests; the default is the shared configuration. */
  queryClient?: QueryClient;
  children: React.ReactNode;
}

/**
 * Provider composition: query client, platform, appearance (theme + i18n), shortcuts, command palette,
 * cache invalidation, tooltips and toasts. Routing is composed by the caller (a router wraps this).
 */
export function AppProviders({ platform, queryClient, children }: AppProvidersProps) {
  const [client] = React.useState(() => queryClient ?? createQueryClient());
  return (
    <QueryClientProvider client={client}>
      <PlatformProvider adapter={platform}>
        <AppearanceProvider>
          <ShortcutProvider>
            <CommandProvider>
              <InvalidationProvider>
                <TooltipProvider>
                  <GlobalCommands />
                  {children}
                  <LocalizedToaster />
                </TooltipProvider>
              </InvalidationProvider>
            </CommandProvider>
          </ShortcutProvider>
        </AppearanceProvider>
      </PlatformProvider>
    </QueryClientProvider>
  );
}

function LocalizedToaster() {
  const { t } = useTranslation();
  return (
    <Toaster
      closeLabel={t('common.dismissNotification')}
      viewportLabel={t('common.notifications')}
    />
  );
}

/** Harmless application-wide commands: toggle theme, switch language. */
function GlobalCommands() {
  const { resolvedTheme, setTheme } = useTheme();
  const { locale, setLocale } = useLocale();
  const commands = React.useMemo<CommandDefinition[]>(
    () => [
      {
        id: 'appearance.toggleTheme',
        labelKey: 'theme.toggle',
        groupKey: 'palette.groupAppearance',
        run: () => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark'),
      },
      {
        id: 'appearance.toggleLocale',
        labelKey: 'locale.toggle',
        groupKey: 'palette.groupAppearance',
        run: () => setLocale(locale === 'en' ? 'tr' : 'en'),
      },
    ],
    [resolvedTheme, setTheme, locale, setLocale],
  );
  useCommands(commands);
  return null;
}

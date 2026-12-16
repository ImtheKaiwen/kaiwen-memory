import { tKey, useTranslation, type ParseKeys } from '@kaiwen-technologies/i18n';
import { registerPreviewCatalogs } from '@kaiwen-technologies/i18n/preview';
import {
  Button,
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
  StatusIndicator,
} from '@kaiwen-technologies/ui';
import { CommandIcon } from 'lucide-react';
import * as React from 'react';
import { useLocale, useTheme } from '../state/appearance';
import { useCommandPalette, useCommands } from '../state/command-provider';
import type { CommandDefinition } from '../state/commands';
import { useDaemonConnection } from '../state/platform';
import { isThemePreference } from '../state/preferences';
import { SECTION_IDS, type SectionId } from './data';
import { DataSectionsTable, DataSectionsVirtual } from './sections';
import { ButtonsSection, FormsSection, ValidationSection } from './FormSections';
import { AiSection } from './AiSections';
import { ChartsSection, CodeSection } from './ChartCodeSections';
import { BlockedSection, CatalogueSection } from './CatalogueSections';
import { DisplaySection } from './DisplaySections';
import { InputsSection } from './InputsSections';
import { NavigationSection, PanelsSection } from './NavigationSections';
import { PrimitivesSection } from './PrimitivesSection';
import { FeedbackSection, MenusSection, OverlaysSection } from './OverlaySections';
import { SyntheticBadge } from './Section';
import { StatesSection, StatusSection } from './StateSections';
import {
  CacheSection,
  FormatSection,
  KeyboardSection,
  LayoutSection,
  PaletteSection,
} from './SystemSections';

function goToSection(id: SectionId) {
  const section = document.getElementById(id);
  if (!section) return;
  section.scrollIntoView();
  section.querySelector<HTMLElement>('[data-section-heading]')?.focus();
}

function DaemonIndicator() {
  const { t } = useTranslation();
  const c = useDaemonConnection();
  if (c.state === 'connected')
    return <StatusIndicator status="success" label={t('daemon.connected')} />;
  if (c.state === 'connecting')
    return <StatusIndicator status="info" label={t('daemon.connecting')} />;
  return <StatusIndicator status="danger" label={t('daemon.unavailable')} />;
}

function Controls() {
  const { t } = useTranslation();
  const { theme, setTheme } = useTheme();
  const { locale, setLocale } = useLocale();
  const { setOpen } = useCommandPalette();
  const themes = [
    { value: 'light', label: t('theme.light') },
    { value: 'dark', label: t('theme.dark') },
    { value: 'system', label: t('theme.system') },
  ];
  const locales = [
    { value: 'en', label: t('locale.en') },
    { value: 'tr', label: t('locale.tr') },
  ];
  return (
    <div
      role="group"
      aria-label={t('preview.controls')}
      className="flex flex-wrap items-center gap-2"
    >
      <Select
        items={themes}
        value={theme}
        onValueChange={(v) => {
          if (isThemePreference(v)) setTheme(v);
        }}
      >
        <SelectTrigger aria-label={t('theme.label')} size="sm">
          <SelectValue />
        </SelectTrigger>
        <SelectContent alignItemWithTrigger={false}>
          {themes.map((i) => (
            <SelectItem key={i.value} value={i.value}>
              {i.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <Select
        items={locales}
        value={locale}
        onValueChange={(v) => {
          if (v === 'en' || v === 'tr') setLocale(v);
        }}
      >
        <SelectTrigger aria-label={t('locale.label')} size="sm">
          <SelectValue />
        </SelectTrigger>
        <SelectContent alignItemWithTrigger={false}>
          {locales.map((i) => (
            <SelectItem key={i.value} value={i.value}>
              {i.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
      <Button variant="outline" size="sm" onClick={() => setOpen(true)}>
        <CommandIcon aria-hidden="true" />
        {t('preview.palette.open')}
      </Button>
    </div>
  );
}

/** Marker string used by `pnpm run fe:check-bundle` to prove the showcase is absent from production. */
export const SHOWCASE_SENTINEL = 'kaiwen-showcase-sentinel';

/**
 * Internal component showcase. Not a product page: synthetic data only, no daemon calls, excluded from
 * production builds unless VITE_KAIWEN_PREVIEW=1.
 */
export default function PreviewPage() {
  const { t, i18n } = useTranslation();
  // The preview strings are not part of the main catalogues (they must not reach production bundles): register
  // them before anything on this page is translated. Idempotent.
  if (!i18n.exists('preview.title')) registerPreviewCatalogs(i18n);
  React.useEffect(() => {
    document.title = `${t('preview.title')} · ${t('app.name')}`;
  }, [t]);

  const commands = React.useMemo<CommandDefinition[]>(
    () =>
      SECTION_IDS.map((id) => ({
        id: `preview.go.${id}`,
        labelKey: `preview.sections.${id}` as ParseKeys,
        groupKey: 'palette.groupNavigate',
        run: () => goToSection(id),
      })),
    [],
  );
  useCommands(commands);

  return (
    <div className="min-h-screen" data-showcase={SHOWCASE_SENTINEL}>
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-80 focus:rounded-md focus:bg-background focus:px-3 focus:py-2"
      >
        {t('app.skipToContent')}
      </a>
      <header className="sticky top-0 z-20 border-b bg-background/95 backdrop-blur">
        <div className="mx-auto flex max-w-6xl flex-wrap items-center gap-x-4 gap-y-2 p-3">
          <h1 className="mr-auto text-lg font-semibold">{t('preview.title')}</h1>
          <DaemonIndicator />
          <Controls />
        </div>
      </header>
      <div className="mx-auto grid max-w-6xl grid-cols-1 gap-6 p-3 sm:p-6 lg:grid-cols-[14rem_minmax(0,1fr)]">
        <nav aria-label={t('preview.nav')} className="min-w-0 lg:sticky lg:top-24 lg:self-start">
          <ul className="flex gap-2 overflow-x-auto pb-2 lg:flex-col lg:gap-1 lg:overflow-visible">
            {SECTION_IDS.map((id) => (
              <li key={id} className="shrink-0">
                <a
                  href={`#${id}`}
                  className="block rounded-md px-2 py-1 text-sm text-muted-foreground underline-offset-4 hover:bg-muted hover:text-foreground hover:underline"
                >
                  {tKey(t, `preview.sections.${id}` as ParseKeys)}
                </a>
              </li>
            ))}
          </ul>
        </nav>
        <main id="main" className="grid min-w-0 grid-cols-1 gap-8">
          <div className="grid gap-2">
            <p className="max-w-prose text-muted-foreground">{t('preview.subtitle')}</p>
            <div className="flex flex-wrap items-center gap-2 text-sm">
              <SyntheticBadge />
              <span>{t('preview.syntheticNotice')}</span>
            </div>
          </div>
          <CatalogueSection />
          <ButtonsSection />
          <FormsSection />
          <PrimitivesSection />
          <ValidationSection />
          <OverlaysSection />
          <MenusSection />
          <DisplaySection deferred />
          <InputsSection deferred />
          <NavigationSection deferred />
          <PanelsSection deferred />
          <AiSection deferred />
          <ChartsSection deferred />
          <CodeSection deferred />
          <FeedbackSection />
          <StatesSection />
          <StatusSection />
          <DataSectionsTable />
          <DataSectionsVirtual />
          <BlockedSection />
          <PaletteSection />
          <FormatSection />
          <KeyboardSection />
          <LayoutSection />
          <CacheSection />
        </main>
      </div>
    </div>
  );
}

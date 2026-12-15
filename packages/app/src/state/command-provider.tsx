import { CommandPalette, type CommandItemData } from '@kaiwen-technologies/ui';
import { tKey, useTranslation } from '@kaiwen-technologies/i18n';
import * as React from 'react';
import { CommandRegistry, type CommandDefinition } from './commands';
import { useShortcut } from './shortcut-provider';

interface CommandContextValue {
  registry: CommandRegistry;
  open: boolean;
  setOpen: (open: boolean) => void;
}

const CommandContext = React.createContext<CommandContextValue | null>(null);

/** Owns the command registry and the palette; Ctrl/Cmd+K opens it from anywhere. */
export function CommandProvider({ children }: { children: React.ReactNode }) {
  const [registry] = React.useState(() => new CommandRegistry());
  const [open, setOpen] = React.useState(false);
  const value = React.useMemo(() => ({ registry, open, setOpen }), [registry, open]);

  useShortcut({
    id: 'palette.open',
    combo: 'Mod+K',
    descriptionKey: 'shortcuts.openPalette',
    allowInEditable: true,
    handler: () => setOpen((o) => !o),
  });

  return (
    <CommandContext.Provider value={value}>
      {children}
      <CommandPaletteHost />
    </CommandContext.Provider>
  );
}

function useCommandContext(): CommandContextValue {
  const v = React.useContext(CommandContext);
  if (!v) throw new Error('Command hooks must be used inside <CommandProvider>');
  return v;
}

export function useCommandPalette() {
  const { open, setOpen } = useCommandContext();
  return { open, setOpen };
}

/** Registers commands for the lifetime of the component. Pass a stable (memoized) array. */
export function useCommands(commands: readonly CommandDefinition[]): void {
  const { registry } = useCommandContext();
  React.useEffect(() => {
    const offs = commands.map((c) => registry.register(c));
    return () => offs.forEach((off) => off());
  }, [registry, commands]);
}

function CommandPaletteHost() {
  const { registry, open, setOpen } = useCommandContext();
  const { t } = useTranslation();
  const defs = React.useSyncExternalStore(
    registry.subscribe,
    registry.getSnapshot,
    registry.getSnapshot,
  );
  const mounted = React.useRef(true);
  const timers = React.useRef(new Set<number>());
  React.useEffect(() => {
    mounted.current = true;
    const pending = timers.current;
    return () => {
      mounted.current = false;
      pending.forEach((id) => window.clearTimeout(id));
      pending.clear();
    };
  }, []);
  const items = React.useMemo<CommandItemData[]>(
    () =>
      defs.map((d) => ({
        id: d.id,
        label: tKey(t, d.labelKey),
        ...(d.groupKey ? { group: tKey(t, d.groupKey) } : {}),
        ...(d.keywords ? { keywords: d.keywords } : {}),
        ...(d.shortcutHint ? { shortcut: d.shortcutHint } : {}),
      })),
    [defs, t],
  );
  return (
    <CommandPalette
      open={open}
      onOpenChange={setOpen}
      items={items}
      onSelect={(item) => {
        const def = defs.find((d) => d.id === item.id);
        // run after the dialog has closed and returned focus, so a command may move focus itself
        if (!def) return;
        const id = window.setTimeout(() => {
          timers.current.delete(id);
          if (mounted.current) def.run();
        }, 0);
        timers.current.add(id);
      }}
      title={t('palette.title')}
      description={t('palette.description')}
      searchLabel={t('palette.searchLabel')}
      searchPlaceholder={t('palette.placeholder')}
      emptyText={t('palette.empty')}
      resultsText={(count) => t('palette.results', { count })}
    />
  );
}

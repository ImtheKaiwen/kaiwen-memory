import * as React from 'react';
import { ShortcutRegistry, type ShortcutDefinition } from './shortcuts';

const ShortcutContext = React.createContext<ShortcutRegistry | null>(null);

/** Owns the registry and the single document-level keydown listener (removed on unmount). */
export function ShortcutProvider({ children }: { children: React.ReactNode }) {
  const [registry] = React.useState(() => new ShortcutRegistry());
  React.useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => void registry.handleKeyDown(e);
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [registry]);
  return <ShortcutContext.Provider value={registry}>{children}</ShortcutContext.Provider>;
}

export function useShortcutRegistry(): ShortcutRegistry {
  const r = React.useContext(ShortcutContext);
  if (!r) throw new Error('Shortcut hooks must be used inside <ShortcutProvider>');
  return r;
}

/** Registers a shortcut for the lifetime of the component (unregistered on unmount). */
export function useShortcut(def: ShortcutDefinition): void {
  const registry = useShortcutRegistry();
  const handlerRef = React.useRef(def.handler);
  React.useEffect(() => {
    handlerRef.current = def.handler;
  });
  const { id, combo, descriptionKey, scope, allowInEditable } = def;
  React.useEffect(() => {
    try {
      return registry.register({
        id,
        combo,
        descriptionKey,
        ...(scope !== undefined ? { scope } : {}),
        ...(allowInEditable !== undefined ? { allowInEditable } : {}),
        handler: (e) => handlerRef.current(e),
      });
    } catch (error) {
      // A duplicate must not crash the tree: report it (development) and leave this shortcut unregistered.
      if (import.meta.env.DEV) console.error(error);
      return undefined;
    }
  }, [registry, id, combo, descriptionKey, scope, allowInEditable]);
}

/** Activates a shortcut scope while the component is mounted. */
export function useShortcutScope(scope: string): void {
  const registry = useShortcutRegistry();
  React.useEffect(() => registry.pushScope(scope), [registry, scope]);
}

export function useRegisteredShortcuts(): readonly ShortcutDefinition[] {
  const registry = useShortcutRegistry();
  return React.useSyncExternalStore(registry.subscribe, registry.getSnapshot, registry.getSnapshot);
}

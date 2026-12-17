import type { ParseKeys } from '@kaiwen-technologies/i18n';

export interface ShortcutDefinition {
  /** Unique id, e.g. "palette.open". */
  id: string;
  /** "Mod+K": Mod is Ctrl or Cmd; other modifiers: Shift, Alt. */
  combo: string;
  /** Translation key of the description (listed in the preview, usable by a future help dialog). */
  descriptionKey: ParseKeys;
  /** "global" is active everywhere; any other scope is active only while the scope is activated. */
  scope?: string;
  /** Allow the shortcut while an input, textarea or select has focus (default: only combos using Mod). */
  allowInEditable?: boolean;
  handler: (event: KeyboardEvent) => void;
}

export class DuplicateShortcutError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'DuplicateShortcutError';
  }
}

export const GLOBAL_SCOPE = 'global';

interface ParsedCombo {
  key: string;
  mod: boolean;
  shift: boolean;
  alt: boolean;
}

export function parseCombo(combo: string): ParsedCombo {
  const parts = combo.split('+').map((p) => p.trim());
  const key = parts.pop()?.toLowerCase();
  if (!key) throw new Error(`Invalid shortcut combo: "${combo}"`);
  const mods = new Set(parts.map((p) => p.toLowerCase()));
  for (const m of mods) {
    if (!['mod', 'shift', 'alt'].includes(m))
      throw new Error(`Unknown modifier "${m}" in "${combo}"`);
  }
  return { key, mod: mods.has('mod'), shift: mods.has('shift'), alt: mods.has('alt') };
}

const normalize = (combo: string) => {
  const p = parseCombo(combo);
  return `${p.mod ? 'mod+' : ''}${p.shift ? 'shift+' : ''}${p.alt ? 'alt+' : ''}${p.key}`;
};

function matchesEvent(p: ParsedCombo, e: KeyboardEvent): boolean {
  const mod = e.ctrlKey || e.metaKey;
  return (
    e.key.toLowerCase() === p.key && mod === p.mod && e.shiftKey === p.shift && e.altKey === p.alt
  );
}

function isEditable(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
}

/**
 * Central keyboard-shortcut registry: register/unregister, duplicate detection, scoped availability.
 * One registry per application; one DOM listener (see ShortcutProvider) dispatches into it.
 */
export class ShortcutRegistry {
  private readonly defs = new Map<string, ShortcutDefinition>();
  private readonly scopeStack: { token: symbol; scope: string }[] = [];
  private readonly listeners = new Set<() => void>();
  private snapshot: readonly ShortcutDefinition[] = [];

  /**
   * Registers a shortcut and returns its unregister function. Throws DuplicateShortcutError for a reused id, or
   * for the same combo in the same scope (or between "global" and any scope, since both could be active at once).
   */
  register(def: ShortcutDefinition): () => void {
    const scope = def.scope ?? GLOBAL_SCOPE;
    parseCombo(def.combo);
    if (this.defs.has(def.id))
      throw new DuplicateShortcutError(`Shortcut id already registered: ${def.id}`);
    const combo = normalize(def.combo);
    for (const other of this.defs.values()) {
      const otherScope = other.scope ?? GLOBAL_SCOPE;
      const overlap = otherScope === scope || otherScope === GLOBAL_SCOPE || scope === GLOBAL_SCOPE;
      if (overlap && normalize(other.combo) === combo) {
        throw new DuplicateShortcutError(
          `Shortcut ${def.combo} (${def.id}) conflicts with ${other.id} (scope ${otherScope})`,
        );
      }
    }
    this.defs.set(def.id, def);
    this.changed();
    return () => {
      // only remove this exact registration (safe under React StrictMode double effects)
      if (this.defs.get(def.id) === def) {
        this.defs.delete(def.id);
        this.changed();
      }
    };
  }

  unregister(id: string): void {
    if (this.defs.delete(id)) this.changed();
  }

  list(): readonly ShortcutDefinition[] {
    return this.snapshot;
  }

  /**
   * Activates a scope until the returned function is called. Scopes nest: leaving an inner scope restores
   * exactly the scopes that were active before it ("global" is always active).
   */
  pushScope(scope: string): () => void {
    const entry = { token: Symbol(scope), scope };
    this.scopeStack.push(entry);
    return () => {
      const i = this.scopeStack.indexOf(entry);
      if (i >= 0) this.scopeStack.splice(i, 1);
    };
  }

  private isScopeActive(scope: string): boolean {
    return scope === GLOBAL_SCOPE || this.scopeStack.some((e) => e.scope === scope);
  }

  /** Returns true when a shortcut handled the event (and prevented its default). */
  handleKeyDown(event: KeyboardEvent): boolean {
    if (event.defaultPrevented || event.isComposing) return false;
    for (const def of this.defs.values()) {
      const scope = def.scope ?? GLOBAL_SCOPE;
      if (!this.isScopeActive(scope)) continue;
      const parsed = parseCombo(def.combo);
      if (!matchesEvent(parsed, event)) continue;
      if (isEditable(event.target) && !(def.allowInEditable ?? parsed.mod)) continue;
      event.preventDefault();
      def.handler(event);
      return true;
    }
    return false;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = (): readonly ShortcutDefinition[] => this.snapshot;

  private changed(): void {
    this.snapshot = [...this.defs.values()];
    for (const l of [...this.listeners]) l();
  }
}

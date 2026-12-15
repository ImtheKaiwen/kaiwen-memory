import type { ParseKeys } from '@kaiwen-technologies/i18n';

/** Only harmless commands are registered in this foundation (navigation inside the preview, theme, language). */
export interface CommandDefinition {
  id: string;
  labelKey: ParseKeys;
  groupKey?: ParseKeys;
  /** Extra search terms (already translated or language-neutral). */
  keywords?: readonly string[];
  /** Display-only hint. */
  shortcutHint?: string;
  run: () => void;
}

export class DuplicateCommandError extends Error {
  constructor(id: string) {
    super(`Command id already registered: ${id}`);
    this.name = 'DuplicateCommandError';
  }
}

export class CommandRegistry {
  private readonly defs = new Map<string, CommandDefinition>();
  private readonly listeners = new Set<() => void>();
  private snapshot: readonly CommandDefinition[] = [];

  register(def: CommandDefinition): () => void {
    if (this.defs.has(def.id)) throw new DuplicateCommandError(def.id);
    this.defs.set(def.id, def);
    this.changed();
    return () => {
      if (this.defs.get(def.id) === def) {
        this.defs.delete(def.id);
        this.changed();
      }
    };
  }

  list(): readonly CommandDefinition[] {
    return this.snapshot;
  }

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getSnapshot = (): readonly CommandDefinition[] => this.snapshot;

  private changed(): void {
    this.snapshot = [...this.defs.values()];
    for (const l of [...this.listeners]) l();
  }
}

import { SearchIcon } from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';
import { InputGroup, InputGroupAddon, InputGroupInput } from '../ui/input-group';
import { Kbd } from '../ui/kbd';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '../ui/dialog';

/*
 * Justified custom (docs/ui/COMPONENT-COVERAGE.md, decision CP-1). The official shadcn base-vega "command" item
 * depends on `cmdk` (which pulls Radix packages), so it is not adopted. This palette composes the official
 * Dialog, InputGroup and Kbd around an ARIA 1.2 combobox/listbox written in-house.
 */

export interface CommandItemData {
  id: string;
  label: string;
  /** Group heading; items with the same group are listed together. */
  group?: string;
  /** Extra search terms. */
  keywords?: readonly string[];
  /** Shortcut hint shown at the end of the row (display only). */
  shortcut?: string;
  icon?: React.ReactNode;
  disabled?: boolean;
}

export interface CommandPaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  items: readonly CommandItemData[];
  onSelect: (item: CommandItemData) => void;
  title: string;
  description: string;
  /** Accessible name and placeholder of the search field. */
  searchLabel: string;
  searchPlaceholder?: string;
  emptyText: string;
  /** Live-region text for the number of matches, e.g. (n) => `${n} results`. */
  resultsText: (count: number) => string;
}

export function matches(item: CommandItemData, query: string): boolean {
  const q = query.trim().toLocaleLowerCase();
  if (q === '') return true;
  const hay = [item.label, item.group ?? '', ...(item.keywords ?? [])]
    .join(' ')
    .toLocaleLowerCase();
  return q.split(/\s+/).every((part) => hay.includes(part));
}

export function CommandPalette(props: CommandPaletteProps) {
  const { open, onOpenChange, title, description } = props;
  // Base UI keeps the content mounted during the close transition. Reopening inside that window (Ctrl+K again
  // right after choosing a command) would otherwise keep the previous query and active row, so each opening
  // gets its own body instance: it starts empty, with the first row active and the field focused.
  const [wasOpen, setWasOpen] = React.useState(open);
  const [opening, setOpening] = React.useState(0);
  if (open !== wasOpen) {
    setWasOpen(open);
    if (open) setOpening((n) => n + 1);
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="top-1/3 translate-y-0 gap-0 overflow-hidden p-0 sm:max-w-lg">
        <DialogHeader className="sr-only">
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{description}</DialogDescription>
        </DialogHeader>
        {/* a fresh body per opening: the query and the active row reset every time */}
        <CommandPaletteBody key={opening} {...props} />
      </DialogContent>
    </Dialog>
  );
}

function CommandPaletteBody({
  onOpenChange,
  items,
  onSelect,
  title,
  searchLabel,
  searchPlaceholder,
  emptyText,
  resultsText,
}: CommandPaletteProps) {
  const [query, setQuery] = React.useState('');
  const [active, setActive] = React.useState(0);
  const uid = React.useId();
  const listId = `${uid}-list`;
  // Focus the field the moment it mounts. Base UI's own initial focus runs in an animation frame, so a key pressed
  // right after opening (Ctrl+K then typing, or an arrow) would otherwise go to the page behind the dialog and be
  // lost. Stable identity: runs once per opening (the body is mounted only while open).
  const focusOnMount = React.useCallback((el: HTMLInputElement | null) => {
    el?.focus({ preventScroll: true });
  }, []);

  const results = React.useMemo(() => items.filter((i) => matches(i, query)), [items, query]);
  const enabled = results.filter((r) => !r.disabled);
  const activeItem = enabled[Math.min(active, Math.max(enabled.length - 1, 0))];
  const optionId = (id: string) => `${uid}-opt-${id}`;

  const groups = React.useMemo(() => {
    const map = new Map<string, CommandItemData[]>();
    for (const r of results) {
      const g = r.group ?? '';
      map.set(g, [...(map.get(g) ?? []), r]);
    }
    return [...map.entries()];
  }, [results]);

  const activeId = activeItem?.id;
  React.useEffect(() => {
    if (activeId === undefined) return;
    document.getElementById(`${uid}-opt-${activeId}`)?.scrollIntoView?.({ block: 'nearest' });
  }, [uid, activeId]);

  function move(delta: number) {
    if (enabled.length === 0) return;
    setActive((a) => (Math.min(a, enabled.length - 1) + delta + enabled.length) % enabled.length);
  }

  function choose(item: CommandItemData | undefined) {
    if (!item || item.disabled) return;
    onOpenChange(false);
    onSelect(item);
  }

  function onKeyDown(e: React.KeyboardEvent<HTMLInputElement>) {
    // an input-method composition (e.g. CJK) uses Enter and the arrows itself
    if (e.nativeEvent.isComposing) return;
    switch (e.key) {
      case 'ArrowDown':
        e.preventDefault();
        move(1);
        break;
      case 'ArrowUp':
        e.preventDefault();
        move(-1);
        break;
      case 'Home':
        e.preventDefault();
        setActive(0);
        break;
      case 'End':
        e.preventDefault();
        setActive(Math.max(enabled.length - 1, 0));
        break;
      case 'Enter':
        e.preventDefault();
        choose(activeItem);
        break;
    }
  }

  return (
    <>
      <InputGroup className="h-11 rounded-none border-0 border-b shadow-none">
        <InputGroupAddon>
          <SearchIcon aria-hidden="true" />
        </InputGroupAddon>
        <InputGroupInput
          ref={focusOnMount}
          role="combobox"
          aria-expanded="true"
          aria-controls={listId}
          aria-autocomplete="list"
          aria-label={searchLabel}
          aria-activedescendant={activeItem ? optionId(activeItem.id) : undefined}
          placeholder={searchPlaceholder}
          value={query}
          autoComplete="off"
          spellCheck={false}
          onChange={(e) => {
            setQuery(e.currentTarget.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
        />
      </InputGroup>
      <div role="status" aria-live="polite" className="sr-only">
        {resultsText(results.length)}
      </div>
      <div id={listId} role="listbox" aria-label={title} className="max-h-72 overflow-y-auto p-1">
        {results.length === 0 ? (
          <p className="py-6 text-center text-sm text-muted-foreground">{emptyText}</p>
        ) : (
          groups.map(([group, groupItems], groupIndex) => {
            const headingId = `${uid}-g-${groupIndex}`;
            return (
              <div key={group} role="group" aria-labelledby={group ? headingId : undefined}>
                {group ? (
                  <div
                    id={headingId}
                    className="px-2 py-1.5 text-xs font-medium text-muted-foreground"
                  >
                    {group}
                  </div>
                ) : null}
                {groupItems.map((item) => {
                  const isActive = item === activeItem;
                  return (
                    <div
                      key={item.id}
                      id={optionId(item.id)}
                      role="option"
                      aria-selected={isActive}
                      aria-disabled={item.disabled || undefined}
                      data-active={isActive || undefined}
                      onPointerMove={() => {
                        const i = enabled.indexOf(item);
                        if (i >= 0) setActive(i);
                      }}
                      onClick={() => choose(item)}
                      className={cn(
                        'flex cursor-default items-center gap-2 rounded-md px-2 py-1.5 text-sm select-none',
                        isActive && 'bg-accent text-accent-foreground',
                        item.disabled && 'opacity-50',
                      )}
                    >
                      {item.icon ? (
                        <span aria-hidden="true" className="[&_svg]:size-4">
                          {item.icon}
                        </span>
                      ) : null}
                      <span className="flex-1 truncate">{item.label}</span>
                      {item.shortcut ? <Kbd>{item.shortcut}</Kbd> : null}
                    </div>
                  );
                })}
              </div>
            );
          })
        )}
      </div>
    </>
  );
}

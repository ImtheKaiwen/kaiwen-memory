import { SearchIcon } from 'lucide-react';
import * as React from 'react';
import { cn } from '../../lib/utils';
import { InputGroup, InputGroupAddon, InputGroupInput } from '../ui/input-group';
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '../ui/dialog';

/*
 * Justified custom orchestration (docs/ui/COMPONENT-COVERAGE.md, decision CP-1, re-evaluated 2026-12-16). The official
 * shadcn base-vega "command" item (https://ui.shadcn.com/r/styles/base-vega/command.json) still depends on `cmdk`
 * (which pulls Radix packages), so it is not adopted. This palette composes the official Dialog and InputGroup around an
 * ARIA 1.2 combobox/listbox written in-house, and carries the class strings of the official command parts
 * (Command, CommandDialog, CommandInput, CommandList, CommandEmpty, CommandGroup, CommandItem, CommandShortcut) so
 * that it looks like the official command: a quiet input row, a list that scrolls without a native scrollbar
 * (`no-scrollbar`, as in the official CommandList), official group headings, rows and shortcut text.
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
      <DialogContent className="top-1/3 translate-y-0 gap-0 overflow-hidden rounded-xl! p-0 sm:max-w-lg">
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
    <div
      data-slot="command"
      className="flex size-full flex-col overflow-hidden rounded-xl! bg-popover p-1 text-popover-foreground"
    >
      <div data-slot="command-input-wrapper" className="p-1 pb-0">
        <InputGroup className="h-8! rounded-lg! border-input/30 bg-input/30 shadow-none! *:data-[slot=input-group-addon]:pl-2!">
          <InputGroupInput
            ref={focusOnMount}
            data-slot="command-input"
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
            className="w-full text-sm outline-hidden disabled:cursor-not-allowed disabled:opacity-50"
            onChange={(e) => {
              setQuery(e.currentTarget.value);
              setActive(0);
            }}
            onKeyDown={onKeyDown}
          />
          <InputGroupAddon>
            <SearchIcon aria-hidden="true" className="size-4 shrink-0 opacity-50" />
          </InputGroupAddon>
        </InputGroup>
      </div>
      <div role="status" aria-live="polite" className="sr-only">
        {resultsText(results.length)}
      </div>
      <div
        id={listId}
        data-slot="command-list"
        role="listbox"
        aria-label={title}
        className="no-scrollbar max-h-72 scroll-py-1 overflow-x-hidden overflow-y-auto outline-none"
      >
        {results.length === 0 ? (
          <p data-slot="command-empty" className="py-6 text-center text-sm">
            {emptyText}
          </p>
        ) : (
          groups.map(([group, groupItems], groupIndex) => {
            const headingId = `${uid}-g-${groupIndex}`;
            return (
              <div
                key={group}
                role="group"
                data-slot="command-group"
                aria-labelledby={group ? headingId : undefined}
                className="overflow-hidden p-1 text-foreground"
              >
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
                      data-slot="command-item"
                      role="option"
                      aria-selected={isActive}
                      aria-disabled={item.disabled || undefined}
                      data-selected={isActive ? 'true' : undefined}
                      data-disabled={item.disabled ? 'true' : undefined}
                      onPointerMove={() => {
                        const i = enabled.indexOf(item);
                        if (i >= 0) setActive(i);
                      }}
                      onClick={() => choose(item)}
                      className={cn(
                        "group/command-item relative flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm outline-hidden select-none in-data-[slot=dialog-content]:rounded-lg! data-[disabled=true]:pointer-events-none data-[disabled=true]:opacity-50 data-selected:bg-muted data-selected:text-foreground [&_svg]:pointer-events-none [&_svg]:shrink-0 [&_svg:not([class*='size-'])]:size-4 data-selected:**:[svg]:text-foreground",
                      )}
                    >
                      {item.icon ? (
                        <span aria-hidden="true" className="contents">
                          {item.icon}
                        </span>
                      ) : null}
                      <span className="flex-1 truncate">{item.label}</span>
                      {item.shortcut ? (
                        <span
                          data-slot="command-shortcut"
                          className="ml-auto text-xs tracking-widest text-muted-foreground group-data-selected/command-item:text-foreground"
                        >
                          {item.shortcut}
                        </span>
                      ) : null}
                    </div>
                  );
                })}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}

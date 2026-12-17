import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ColumnDef } from '@tanstack/react-table';
import * as React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  CommandPalette,
  ConfirmationDialog,
  DataTable,
  DisconnectedState,
  EmptyState,
  ErrorState,
  FilterBar,
  FormField,
  Input,
  LoadingState,
  PermissionDeniedState,
  ReadOnlyState,
  SearchInput,
  StatusIndicator,
  VirtualList,
  type CommandItemData,
} from '../src';
import { matches } from '../src/components/composites/command-palette';

describe('FormField', () => {
  it('wires label, description and error to the control', () => {
    render(
      <FormField
        label="Title"
        description="Short title"
        error="Required"
        required
        requiredLabel="required"
      >
        {(c) => <Input {...c} />}
      </FormField>,
    );
    const input = screen.getByRole('textbox', { name: /Title/ });
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(input).toHaveAttribute('aria-required', 'true');
    expect(input).toHaveAccessibleDescription('Short title Required');
    expect(screen.getByRole('alert')).toHaveTextContent('Required');
  });

  it('has no invalid marker without an error', () => {
    render(<FormField label="Title">{(c) => <Input {...c} />}</FormField>);
    expect(screen.getByRole('textbox', { name: 'Title' })).not.toHaveAttribute('aria-invalid');
  });
});

describe('SearchInput', () => {
  function Demo() {
    const [v, setV] = React.useState('');
    return <SearchInput label="Search" clearLabel="Clear search" value={v} onValueChange={setV} />;
  }
  it('is a labelled search, clears with the button and with Escape', async () => {
    const user = userEvent.setup();
    render(<Demo />);
    const box = screen.getByRole('searchbox', { name: 'Search' });
    await user.type(box, 'abc');
    expect(box).toHaveValue('abc');
    await user.click(screen.getByRole('button', { name: 'Clear search' }));
    expect(box).toHaveValue('');
    await user.type(box, 'xyz{Escape}');
    expect(box).toHaveValue('');
    expect(screen.queryByRole('button', { name: 'Clear search' })).not.toBeInTheDocument();
  });
});

describe('FilterBar', () => {
  it('is a named group and shows reset only while filters are active', async () => {
    const user = userEvent.setup();
    const onReset = vi.fn();
    const { rerender } = render(
      <FilterBar label="Filters" resetLabel="Reset" onReset={onReset} activeCount={0}>
        <span>control</span>
      </FilterBar>,
    );
    expect(screen.getByRole('group', { name: 'Filters' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Reset' })).not.toBeInTheDocument();
    rerender(
      <FilterBar label="Filters" resetLabel="Reset" onReset={onReset} activeCount={2}>
        <span>control</span>
      </FilterBar>,
    );
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(onReset).toHaveBeenCalledOnce();
  });
});

describe('standard states', () => {
  it('daemon unavailable is announced as an alert and is not the empty state', () => {
    render(
      <>
        <DisconnectedState title="Daemon unavailable" description="Not running" />
        <EmptyState title="Nothing here" />
      </>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Daemon unavailable');
    expect(screen.getByText('Nothing here').closest('[data-state]')).toHaveAttribute(
      'data-state',
      'empty',
    );
    expect(screen.getByText('Daemon unavailable').closest('[data-state]')).toHaveAttribute(
      'data-state',
      'disconnected',
    );
  });

  it('loading is a polite busy status with an accessible label', () => {
    render(<LoadingState label="Loading memories" />);
    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(status).toHaveTextContent('Loading memories');
  });

  it('error state offers retry and shows the stable code', async () => {
    const user = userEvent.setup();
    const onRetry = vi.fn();
    render(
      <ErrorState
        title="Failed"
        description="Try again"
        code="TIMEOUT"
        retryLabel="Retry"
        onRetry={onRetry}
      />,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('TIMEOUT');
    await user.click(screen.getByRole('button', { name: 'Retry' }));
    expect(onRetry).toHaveBeenCalledOnce();
  });

  it('permission denied and read-only render their titles and distinct state markers', () => {
    render(
      <>
        <PermissionDeniedState title="No access" />
        <ReadOnlyState title="Read only" />
      </>,
    );
    expect(screen.getByText('No access').closest('[data-state]')).toHaveAttribute(
      'data-state',
      'permission-denied',
    );
    expect(screen.getByText('Read only').closest('[data-state]')).toHaveAttribute(
      'data-state',
      'read-only',
    );
  });
});

describe('StatusIndicator', () => {
  it.each(['success', 'warning', 'info', 'danger', 'neutral'] as const)(
    '%s pairs an icon with text (never colour only)',
    (status) => {
      render(<StatusIndicator status={status} label={`Label ${status}`} />);
      const el = screen.getByText(`Label ${status}`);
      expect(el.querySelector('svg')).not.toBeNull();
      expect(el.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
    },
  );
});

describe('ConfirmationDialog', () => {
  function Demo({ typed }: { typed?: boolean }) {
    const [open, setOpen] = React.useState(false);
    const [done, setDone] = React.useState(false);
    return (
      <>
        <button onClick={() => setOpen(true)}>Start</button>
        <output>{done ? 'confirmed' : 'pending'}</output>
        <ConfirmationDialog
          open={open}
          onOpenChange={setOpen}
          title="Redact memory"
          description="Irreversible."
          confirmLabel="Redact"
          cancelLabel="Cancel"
          destructive
          onConfirm={() => setDone(true)}
          {...(typed
            ? { typedConfirmation: { phrase: 'REDACT', label: 'Type REDACT to confirm' } }
            : {})}
        />
      </>
    );
  }

  it('typed confirmation keeps the action disabled until the phrase matches exactly', async () => {
    const user = userEvent.setup();
    render(<Demo typed />);
    await user.click(screen.getByRole('button', { name: 'Start' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Redact memory' });
    const confirm = within(dialog).getByRole('button', { name: 'Redact' });
    expect(confirm).toBeDisabled();
    const field = within(dialog).getByLabelText('Type REDACT to confirm');
    await user.type(field, 'redact');
    expect(confirm).toBeDisabled();
    await user.clear(field);
    await user.type(field, 'REDACT');
    expect(confirm).toBeEnabled();
    await user.click(confirm);
    expect(screen.getByRole('status')).toHaveTextContent('confirmed');
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
  });

  it('cancel does not confirm and the typed text is reset on the next opening', async () => {
    const user = userEvent.setup();
    render(<Demo typed />);
    await user.click(screen.getByRole('button', { name: 'Start' }));
    await user.type(await screen.findByLabelText('Type REDACT to confirm'), 'REDACT');
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(screen.getByRole('status')).toHaveTextContent('pending');
    await user.click(screen.getByRole('button', { name: 'Start' }));
    expect(await screen.findByLabelText('Type REDACT to confirm')).toHaveValue('');
  });

  it('a plain confirmation needs no phrase', async () => {
    const user = userEvent.setup();
    render(<Demo />);
    await user.click(screen.getByRole('button', { name: 'Start' }));
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: 'Redact' }));
    expect(screen.getByRole('status')).toHaveTextContent('confirmed');
  });
});

interface Row {
  id: string;
  name: string;
}
const columns: ColumnDef<Row, unknown>[] = [
  { accessorKey: 'name', header: 'Name' },
  { accessorKey: 'id', header: 'Id' },
];
const labels = (summary: string) => ({
  caption: 'Synthetic rows',
  previous: 'Previous',
  next: 'Next',
  pageSummary: summary,
  loading: 'Loading rows',
  empty: 'No rows',
  paginationLabel: 'Table pages',
});

describe('DataTable', () => {
  it('renders rows with server-side pagination controls and reports page changes', async () => {
    const user = userEvent.setup();
    const onPageChange = vi.fn();
    const data = [
      { id: 'r1', name: 'Alpha' },
      { id: 'r2', name: 'Beta' },
    ];
    render(
      <DataTable
        columns={columns}
        data={data}
        getRowId={(r) => r.id}
        labels={labels('Page 2 of 3')}
        pagination={{ pageIndex: 1, pageSize: 2, pageCount: 3, onPageChange }}
      />,
    );
    expect(screen.getByRole('table', { name: 'Synthetic rows' })).toBeInTheDocument();
    expect(screen.getAllByRole('row')).toHaveLength(3);
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(onPageChange).toHaveBeenLastCalledWith(2);
    await user.click(screen.getByRole('button', { name: 'Previous' }));
    expect(onPageChange).toHaveBeenLastCalledWith(0);
  });

  it('disables previous on the first page and next on the last', () => {
    const p = (pageIndex: number) => (
      <DataTable
        columns={columns}
        data={[{ id: 'r1', name: 'Alpha' }]}
        getRowId={(r) => r.id}
        labels={labels('x')}
        pagination={{ pageIndex, pageSize: 1, pageCount: 2, onPageChange: () => {} }}
      />
    );
    const { rerender } = render(p(0));
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Next' })).toBeEnabled();
    rerender(p(1));
    expect(screen.getByRole('button', { name: 'Next' })).toBeDisabled();
  });

  it('cursor pagination uses hasNextPage', () => {
    render(
      <DataTable
        columns={columns}
        data={[{ id: 'r1', name: 'Alpha' }]}
        getRowId={(r) => r.id}
        labels={labels('x')}
        pagination={{ pageIndex: 0, pageSize: 1, hasNextPage: true, onPageChange: () => {} }}
      />,
    );
    expect(screen.getByRole('button', { name: 'Next' })).toBeEnabled();
  });

  it('shows the empty text, and a loading status instead of the empty text while loading', () => {
    const { rerender } = render(
      <DataTable columns={columns} data={[]} getRowId={(r) => r.id} labels={labels('x')} />,
    );
    expect(screen.getByText('No rows')).toBeInTheDocument();
    rerender(
      <DataTable columns={columns} data={[]} getRowId={(r) => r.id} labels={labels('x')} loading />,
    );
    expect(screen.queryByText('No rows')).not.toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent('Loading rows');
  });
});

describe('VirtualList', () => {
  // jsdom has no layout: give the scroll container a viewport size so the virtualizer can window.
  beforeEach(() => {
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(400);
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(300);
  });

  it('renders only a window of 10 000 rows with position semantics', () => {
    render(
      <VirtualList
        label="Synthetic list"
        count={10_000}
        estimateSize={40}
        height={400}
        renderItem={(i) => <span>Row {i}</span>}
      />,
    );
    const list = screen.getByRole('list', { name: 'Synthetic list' });
    const items = within(list).getAllByRole('listitem');
    expect(items.length).toBeGreaterThan(5);
    expect(items.length).toBeLessThan(60);
    expect(items[0]).toHaveAttribute('aria-posinset', '1');
    expect(items[0]).toHaveAttribute('aria-setsize', '10000');
    expect(list.style.height).toBe(`${10_000 * 40}px`);
  });

  it('the scroll container is keyboard focusable', async () => {
    const user = userEvent.setup();
    render(
      <VirtualList
        label="L"
        count={100}
        estimateSize={20}
        height={100}
        renderItem={(i) => <i>{i}</i>}
      />,
    );
    await user.tab();
    expect(document.querySelector('[data-slot="virtual-list"]')).toHaveFocus();
  });
});

describe('CommandPalette', () => {
  const items: CommandItemData[] = [
    { id: 'a', label: 'Go to buttons', group: 'Navigate', keywords: ['primitive'] },
    { id: 'b', label: 'Go to tables', group: 'Navigate' },
    { id: 'c', label: 'Toggle theme', group: 'Appearance', shortcut: 'T' },
    { id: 'd', label: 'Disabled action', disabled: true },
  ];
  function Demo({ onSelect }: { onSelect: (i: CommandItemData) => void }) {
    const [open, setOpen] = React.useState(true);
    return (
      <>
        <button onClick={() => setOpen(true)}>Open palette</button>
        <CommandPalette
          open={open}
          onOpenChange={setOpen}
          items={items}
          onSelect={onSelect}
          title="Command palette"
          description="Search commands"
          searchLabel="Search commands"
          emptyText="No results"
          resultsText={(n) => `${n} results`}
        />
      </>
    );
  }

  it('matching is case-insensitive over label, group and keywords, all terms required', () => {
    expect(matches(items[0]!, 'BUTTONS')).toBe(true);
    expect(matches(items[0]!, 'primitive')).toBe(true);
    expect(matches(items[0]!, 'navigate go')).toBe(true);
    expect(matches(items[0]!, 'tables')).toBe(false);
  });

  it('is an accessible combobox with a labelled listbox, focused on open', async () => {
    render(<Demo onSelect={() => {}} />);
    const input = await screen.findByRole('combobox', { name: 'Search commands' });
    await waitFor(() => expect(input).toHaveFocus());
    expect(screen.getByRole('listbox', { name: 'Command palette' })).toBeInTheDocument();
    expect(screen.getAllByRole('option')).toHaveLength(4);
    expect(screen.getByRole('status')).toHaveTextContent('4 results');
  });

  it('filters while typing, announces the count and shows the empty text', async () => {
    const user = userEvent.setup();
    render(<Demo onSelect={() => {}} />);
    const input = await screen.findByRole('combobox');
    await user.type(input, 'theme');
    expect(screen.getAllByRole('option')).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('1 results');
    await user.clear(input);
    await user.type(input, 'zzz');
    expect(screen.queryAllByRole('option')).toHaveLength(0);
    expect(screen.getByText('No results')).toBeInTheDocument();
  });

  it('the search field has focus as soon as the palette is open, before any animation frame (no lost first key)', async () => {
    // Base UI focuses the dialog content in an animation frame; hold every frame back to prove we do not rely on it
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 0);
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<Demo onSelect={onSelect} />);
    const input = await screen.findByRole('combobox');
    expect(input, `active element: ${document.activeElement?.tagName}`).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(screen.getAllByRole('option')[1]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{Enter}');
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ id: 'b' }));
  });

  it('reopening during the close transition starts a fresh search (no stale query, field focused)', async () => {
    // hold animation frames back so the dialog is still mounted, closing, when it is reopened
    const frames: FrameRequestCallback[] = [];
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => frames.push(cb));
    const user = userEvent.setup();
    render(<Demo onSelect={() => {}} />);
    const input = await screen.findByRole('combobox');
    await user.type(input, 'tables');
    await user.keyboard('{Escape}');
    await user.click(screen.getByRole('button', { name: 'Open palette', hidden: true }));
    const again = await screen.findByRole('combobox');
    expect(again).toHaveValue('');
    expect(again, `active element: ${document.activeElement?.tagName}`).toHaveFocus();
    expect(screen.getAllByRole('option')).toHaveLength(4);
  });

  it('arrow keys move the active option (aria-activedescendant), Enter selects and closes', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<Demo onSelect={onSelect} />);
    const input = await screen.findByRole('combobox');
    await waitFor(() => expect(input).toHaveFocus());
    const options = () => screen.getAllByRole('option');
    expect(options()[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowDown}');
    expect(options()[1]).toHaveAttribute('aria-selected', 'true');
    expect(input).toHaveAttribute('aria-activedescendant', options()[1]!.id);
    await user.keyboard('{ArrowDown}{ArrowDown}');
    // the disabled row is skipped; wraps to the first
    expect(options()[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{End}{Enter}');
    expect(onSelect).toHaveBeenCalledWith(expect.objectContaining({ id: 'c' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('never selects a disabled option and Escape closes', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<Demo onSelect={onSelect} />);
    await user.click(await screen.findByRole('option', { name: 'Disabled action' }));
    expect(onSelect).not.toHaveBeenCalled();
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('resets the query when reopened', async () => {
    const user = userEvent.setup();
    render(<Demo onSelect={() => {}} />);
    await user.type(await screen.findByRole('combobox'), 'tables');
    await user.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await user.click(screen.getByRole('button', { name: 'Open palette' }));
    expect(await screen.findByRole('combobox')).toHaveValue('');
  });
});

describe('CommandPalette details', () => {
  const grouped: CommandItemData[] = [
    { id: 'a', label: 'Alpha', group: 'Group with spaces & <odd> "chars"' },
    { id: 'b', label: 'Beta', group: 'Second' },
  ];
  function Open({ onSelect }: { onSelect?: (i: CommandItemData) => void }) {
    return (
      <CommandPalette
        open
        onOpenChange={() => {}}
        items={grouped}
        onSelect={onSelect ?? (() => {})}
        title="Palette"
        description="d"
        searchLabel="Search"
        emptyText="none"
        resultsText={(n) => `${n}`}
      />
    );
  }

  it('group heading ids come from the group index, not from the translated text', async () => {
    render(<Open />);
    await screen.findByRole('combobox');
    // the search field is an official InputGroup (also role=group, no label reference): only result groups count
    const groups = screen.getAllByRole('group').filter((g) => g.hasAttribute('aria-labelledby'));
    expect(groups).toHaveLength(2);
    for (const group of groups) {
      const id = group.getAttribute('aria-labelledby')!;
      expect(id).toMatch(/-g-\d+$/);
      expect(document.getElementById(id)).not.toBeNull();
      expect(id).not.toMatch(/\s|[<>"&]/);
    }
  });

  it('scrolls the active option into view when the selection moves', async () => {
    const user = userEvent.setup();
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    render(<Open />);
    await waitFor(() => expect(screen.getByRole('combobox')).toHaveFocus());
    scroll.mockClear();
    await user.keyboard('{ArrowDown}');
    expect(scroll).toHaveBeenCalledWith({ block: 'nearest' });
  });

  it('ignores Enter while an input-method composition is active', async () => {
    const onSelect = vi.fn();
    render(<Open onSelect={onSelect} />);
    const input = await screen.findByRole('combobox');
    const composing = new KeyboardEvent('keydown', {
      key: 'Enter',
      bubbles: true,
      cancelable: true,
      isComposing: true,
    });
    input.dispatchEvent(composing);
    expect(onSelect).not.toHaveBeenCalled();
    const normal = new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true });
    input.dispatchEvent(normal);
    expect(onSelect).toHaveBeenCalledOnce();
  });
});

describe('official primitives used by the composites', () => {
  it('LoadingState spinner variant announces the label once and hides the spinner', () => {
    render(<LoadingState label="Fetching" variant="spinner" />);
    expect(screen.getAllByRole('status')).toHaveLength(1);
    expect(screen.getByRole('status')).toHaveTextContent('Fetching');
  });

  it('FormField error uses the official FieldError alert and marks the control invalid', () => {
    render(
      <FormField label="Name" error="Required">
        {(c) => <Input {...c} />}
      </FormField>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Required');
    expect(screen.getByRole('textbox', { name: 'Name' })).toHaveAttribute('aria-invalid', 'true');
  });

  it('StatePanel title is a heading with the requested level', () => {
    render(<EmptyState title="Nothing" headingLevel={3} />);
    expect(screen.getByRole('heading', { level: 3, name: 'Nothing' })).toBeInTheDocument();
  });
});

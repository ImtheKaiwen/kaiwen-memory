import { useCommands } from '../src/state/command-provider';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MockPlatformAdapter } from '@kaiwen-technologies/platform';
import * as React from 'react';
import { describe, expect, it, vi } from 'vitest';
import { AppProviders } from '../src/AppProviders';
import { CommandRegistry, DuplicateCommandError } from '../src/state/commands';
import {
  useRegisteredShortcuts,
  useShortcut,
  useShortcutScope,
} from '../src/state/shortcut-provider';
import { DuplicateShortcutError, ShortcutRegistry, parseCombo } from '../src/state/shortcuts';

const def = (over: Partial<Parameters<ShortcutRegistry['register']>[0]> = {}) => ({
  id: 'a',
  combo: 'Mod+J',
  descriptionKey: 'shortcuts.openPalette' as const,
  handler: () => {},
  ...over,
});

function key(init: KeyboardEventInit & { target?: Element }) {
  const e = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init });
  return e;
}

describe('ShortcutRegistry', () => {
  it('parses combos and rejects invalid ones', () => {
    expect(parseCombo('Mod+Shift+K')).toEqual({ key: 'k', mod: true, shift: true, alt: false });
    expect(() => parseCombo('Hyper+K')).toThrow();
    expect(() => parseCombo('')).toThrow();
  });

  it('detects duplicate ids and duplicate combos (same scope or global overlap)', () => {
    const r = new ShortcutRegistry();
    r.register(def());
    expect(() => r.register(def())).toThrow(DuplicateShortcutError);
    expect(() => r.register(def({ id: 'b', combo: 'Ctrl+J'.replace('Ctrl', 'Mod') }))).toThrow(
      DuplicateShortcutError,
    );
    expect(() => r.register(def({ id: 'c', scope: 'preview' }))).toThrow(DuplicateShortcutError);
    r.register(def({ id: 'd', combo: 'Mod+L', scope: 'preview' }));
    expect(() => r.register(def({ id: 'e', combo: 'Mod+L', scope: 'other' }))).not.toThrow();
    expect(() => r.register(def({ id: 'f', combo: 'Mod+L', scope: 'preview' }))).toThrow(
      DuplicateShortcutError,
    );
  });

  it('dispatches by combo, treats Ctrl and Cmd as Mod and requires exact modifiers', () => {
    const r = new ShortcutRegistry();
    const handler = vi.fn();
    r.register(def({ handler }));
    expect(r.handleKeyDown(key({ key: 'j', ctrlKey: true }))).toBe(true);
    expect(r.handleKeyDown(key({ key: 'J', metaKey: true }))).toBe(true);
    expect(r.handleKeyDown(key({ key: 'j' }))).toBe(false);
    expect(r.handleKeyDown(key({ key: 'j', ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(handler).toHaveBeenCalledTimes(2);
  });

  it('scoped shortcuts are available only while their scope is active', () => {
    const r = new ShortcutRegistry();
    const handler = vi.fn();
    r.register(def({ scope: 'preview', handler }));
    expect(r.handleKeyDown(key({ key: 'j', ctrlKey: true }))).toBe(false);
    const leave = r.pushScope('preview');
    expect(r.handleKeyDown(key({ key: 'j', ctrlKey: true }))).toBe(true);
    leave();
    expect(r.handleKeyDown(key({ key: 'j', ctrlKey: true }))).toBe(false);
    expect(handler).toHaveBeenCalledOnce();
  });

  it('nested scopes restore the previous scope stack when an inner scope ends', () => {
    const r = new ShortcutRegistry();
    const outer = vi.fn();
    const inner = vi.fn();
    r.register(def({ id: 'o', combo: 'Mod+O', scope: 'outer', handler: outer }));
    r.register(def({ id: 'i', combo: 'Mod+I', scope: 'inner', handler: inner }));
    const leaveOuter = r.pushScope('outer');
    const leaveInner = r.pushScope('inner');
    expect(r.handleKeyDown(key({ key: 'o', ctrlKey: true }))).toBe(true);
    expect(r.handleKeyDown(key({ key: 'i', ctrlKey: true }))).toBe(true);
    leaveInner();
    expect(r.handleKeyDown(key({ key: 'i', ctrlKey: true }))).toBe(false);
    expect(r.handleKeyDown(key({ key: 'o', ctrlKey: true }))).toBe(true); // outer is still active
    leaveInner(); // leaving twice is harmless
    leaveOuter();
    expect(r.handleKeyDown(key({ key: 'o', ctrlKey: true }))).toBe(false);
    expect(outer).toHaveBeenCalledTimes(2);
    expect(inner).toHaveBeenCalledTimes(1);
  });

  it('plain-key shortcuts are ignored while typing, Mod shortcuts are not', () => {
    const r = new ShortcutRegistry();
    const plain = vi.fn();
    const mod = vi.fn();
    r.register(def({ id: 'p', combo: '?', handler: plain }));
    r.register(def({ id: 'm', combo: 'Mod+J', handler: mod }));
    const input = document.createElement('input');
    document.body.append(input);
    const typing = (init: KeyboardEventInit) => {
      const e = key(init);
      Object.defineProperty(e, 'target', { value: input });
      return e;
    };
    expect(r.handleKeyDown(typing({ key: '?' }))).toBe(false);
    expect(r.handleKeyDown(typing({ key: 'j', ctrlKey: true }))).toBe(true);
    input.remove();
    expect(plain).not.toHaveBeenCalled();
    expect(mod).toHaveBeenCalledOnce();
  });

  it('unregister removes only its own registration and notifies subscribers', () => {
    const r = new ShortcutRegistry();
    const seen: number[] = [];
    r.subscribe(() => seen.push(r.list().length));
    const off = r.register(def());
    off();
    off();
    expect(r.list()).toHaveLength(0);
    expect(seen).toEqual([1, 0]);
    r.register(def({ id: 'x', combo: 'Mod+X' }));
    r.unregister('x');
    expect(r.list()).toHaveLength(0);
  });
});

describe('CommandRegistry', () => {
  it('rejects duplicate ids and cleans up', () => {
    const r = new CommandRegistry();
    const c = { id: 'c', labelKey: 'common.more' as const, run: () => {} };
    const off = r.register(c);
    expect(() => r.register(c)).toThrow(DuplicateCommandError);
    off();
    expect(r.list()).toHaveLength(0);
  });
});

function Probe({ scope }: { scope?: string }) {
  const [count, setCount] = React.useState(0);
  useShortcut({
    id: 'probe',
    combo: 'Mod+Shift+U',
    descriptionKey: 'shortcuts.openPalette',
    ...(scope ? { scope } : {}),
    handler: () => setCount((c) => c + 1),
  });
  const list = useRegisteredShortcuts();
  return (
    <>
      <output aria-label="count">{count}</output>
      <output aria-label="ids">{list.map((s) => s.id).join(',')}</output>
    </>
  );
}

function Scoped() {
  useShortcutScope('probe-scope');
  return null;
}

describe('shortcut hooks and provider', () => {
  const platform = () => new MockPlatformAdapter();

  it('registers on mount, runs the latest handler, and unregisters on unmount (listener removed too)', () => {
    function Host({ show }: { show: boolean }) {
      return <AppProviders platform={platform()}>{show ? <Probe /> : <Ids />}</AppProviders>;
    }
    function Ids() {
      return (
        <output aria-label="ids">
          {useRegisteredShortcuts()
            .map((s) => s.id)
            .join(',')}
        </output>
      );
    }
    const { rerender } = render(<Host show />);
    expect(screen.getByLabelText('ids').textContent).toContain('probe');
    fireEvent.keyDown(document, { key: 'u', ctrlKey: true, shiftKey: true });
    expect(screen.getByLabelText('count')).toHaveTextContent('1');
    rerender(<Host show={false} />);
    expect(screen.getByLabelText('ids').textContent).not.toContain('probe');
  });

  it('removes the document listener when the provider unmounts', () => {
    const add = vi.spyOn(document, 'addEventListener');
    const remove = vi.spyOn(document, 'removeEventListener');
    const view = render(
      <AppProviders platform={platform()}>
        <span />
      </AppProviders>,
    );
    const added = add.mock.calls.filter((c) => c[0] === 'keydown').length;
    view.unmount();
    const removed = remove.mock.calls.filter((c) => c[0] === 'keydown').length;
    expect(added).toBeGreaterThan(0);
    expect(removed).toBe(added);
  });

  it('a scoped shortcut works only inside its active scope', () => {
    render(
      <AppProviders platform={platform()}>
        <Probe scope="probe-scope" />
        <ScopeToggle />
      </AppProviders>,
    );
    fireEvent.keyDown(document, { key: 'u', ctrlKey: true, shiftKey: true });
    expect(screen.getByLabelText('count')).toHaveTextContent('0');
    act(() => screen.getByRole('button', { name: 'enable' }).click());
    fireEvent.keyDown(document, { key: 'u', ctrlKey: true, shiftKey: true });
    expect(screen.getByLabelText('count')).toHaveTextContent('1');
  });

  it('Ctrl+K and Cmd+K open and close the command palette, also from inside an input', async () => {
    const user = userEvent.setup();
    render(
      <AppProviders platform={platform()}>
        <input aria-label="field" />
      </AppProviders>,
    );
    await user.click(screen.getByLabelText('field'));
    await user.keyboard('{Control>}k{/Control}');
    expect(await screen.findByRole('combobox', { name: 'Search commands' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await vi.waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    await user.keyboard('{Meta>}k{/Meta}');
    expect(await screen.findByRole('combobox')).toBeInTheDocument();
  });
});

function ScopeToggle() {
  const [on, setOn] = React.useState(false);
  return (
    <>
      <button onClick={() => setOn(true)}>enable</button>
      {on ? <Scoped /> : null}
    </>
  );
}

describe('hooks: nesting and duplicates', () => {
  function Nested() {
    useShortcutScope('outer');
    const [inner, setInner] = React.useState(true);
    useShortcut({
      id: 'outer-only',
      combo: 'Mod+Shift+O',
      scope: 'outer',
      descriptionKey: 'shortcuts.openPalette',
      handler: () => setHits((h) => h + 1),
    });
    const [hits, setHits] = React.useState(0);
    return (
      <>
        {inner ? <Inner /> : null}
        <button onClick={() => setInner(false)}>leave inner</button>
        <output aria-label="hits">{hits}</output>
      </>
    );
  }
  function Inner() {
    useShortcutScope('inner');
    return null;
  }

  it('leaving an inner useShortcutScope keeps the outer scope active', () => {
    render(
      <AppProviders platform={new MockPlatformAdapter()}>
        <Nested />
      </AppProviders>,
    );
    fireEvent.keyDown(document, { key: 'o', ctrlKey: true, shiftKey: true });
    expect(screen.getByLabelText('hits')).toHaveTextContent('1');
    act(() => screen.getByRole('button', { name: 'leave inner' }).click());
    fireEvent.keyDown(document, { key: 'o', ctrlKey: true, shiftKey: true });
    expect(screen.getByLabelText('hits')).toHaveTextContent('2');
  });

  it('a duplicate registration is reported and does not crash the tree', () => {
    const error = vi.spyOn(console, 'error').mockImplementation(() => {});
    function Dup({ id }: { id: string }) {
      useShortcut({
        id,
        combo: 'Mod+K',
        descriptionKey: 'shortcuts.openPalette',
        handler: () => {},
      });
      return <span>{id}</span>;
    }
    render(
      <AppProviders platform={new MockPlatformAdapter()}>
        <Dup id="second-k" />
      </AppProviders>,
    );
    expect(screen.getByText('second-k')).toBeInTheDocument();
    expect(error).toHaveBeenCalled();
    expect(String(error.mock.calls[0]?.[0])).toMatch(/Mod\+K.*conflicts with/);
  });
});

describe('command run guard', () => {
  it('a command selected from the palette does not run if the app unmounts first', async () => {
    const run = vi.fn();
    function Cmd() {
      const commands = React.useMemo(
        () => [{ id: 'x.run', labelKey: 'common.more' as const, run }],
        [],
      );
      useCommands(commands);
      return null;
    }
    const view = render(
      <AppProviders platform={new MockPlatformAdapter()}>
        <Cmd />
      </AppProviders>,
    );
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true });
    const input = await screen.findByRole('combobox');
    fireEvent.change(input, { target: { value: 'more' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    view.unmount();
    await new Promise((r) => setTimeout(r, 20));
    expect(run).not.toHaveBeenCalled();
  });

  it('runs normally when still mounted', async () => {
    const run = vi.fn();
    function Cmd() {
      const commands = React.useMemo(
        () => [{ id: 'x.run', labelKey: 'common.more' as const, run }],
        [],
      );
      useCommands(commands);
      return null;
    }
    render(
      <AppProviders platform={new MockPlatformAdapter()}>
        <Cmd />
      </AppProviders>,
    );
    fireEvent.keyDown(document, { key: 'k', ctrlKey: true });
    const input = await screen.findByRole('combobox');
    fireEvent.change(input, { target: { value: 'more' } });
    fireEvent.keyDown(input, { key: 'Enter' });
    await vi.waitFor(() => expect(run).toHaveBeenCalledOnce());
  });
});

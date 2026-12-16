import { queryKeys } from '@kaiwen-technologies/api-client';
import { act, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { en } from '@kaiwen-technologies/i18n';
import { previewEn } from '@kaiwen-technologies/i18n/preview';
import { SECTION_IDS, SYNTHETIC_ROW_COUNT } from '../src/preview/data';
import { expectNoA11yViolations, mockLayout, renderApp } from './helpers';

beforeEach(() => mockLayout());

async function openPreview(adapterOptions = {}) {
  const view = renderApp({ path: '/preview', adapterOptions });
  await screen.findByRole('heading', { level: 1, name: /Component preview|Bileşen önizlemesi/ });
  return view;
}

describe('preview showcase', () => {
  it('renders every section with its heading and navigation link', async () => {
    await openPreview();
    const nav = screen.getByRole('navigation', { name: 'Preview sections' });
    for (const id of SECTION_IDS) {
      const title = previewEn.sections[id];
      expect(screen.getByRole('heading', { level: 2, name: title })).toBeInTheDocument();
      expect(within(nav).getByRole('link', { name: title })).toHaveAttribute('href', `#${id}`);
    }
    expect(SECTION_IDS).toHaveLength(25);
  });

  it('labels synthetic data sections with "Synthetic preview data"', async () => {
    await openPreview();
    for (const id of ['validation', 'table', 'virtual', 'format', 'cache'] as const) {
      const section = document.getElementById(id)!;
      expect(within(section).getByText('Synthetic preview data')).toBeInTheDocument();
    }
    expect(screen.getAllByText('Synthetic preview data').length).toBeGreaterThanOrEqual(6);
  });

  it('data table paginates server-side style through 10 000 synthetic rows', async () => {
    const user = userEvent.setup();
    await openPreview();
    const table = screen.getByRole('table', { name: 'Synthetic items' });
    expect(within(table).getByText('Synthetic memory 1')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous' })).toBeDisabled();
    expect(screen.getByText('Page 1 of 2,000')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Next' }));
    expect(within(table).getByText('Synthetic memory 6')).toBeInTheDocument();
    expect(within(table).queryByText('Synthetic memory 1')).not.toBeInTheDocument();
  });

  it('the virtual list holds 10 000 rows but renders only a window of them', async () => {
    await openPreview();
    const list = screen.getByRole('list', { name: 'Synthetic list of 10,000 rows' });
    const rendered = within(list).getAllByRole('listitem').length;
    expect(SYNTHETIC_ROW_COUNT).toBe(10_000);
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(40);
    expect(within(list).getAllByRole('listitem')[0]).toHaveAttribute('aria-setsize', '10000');
  });

  it('the language switcher translates the page into Turkish', async () => {
    const user = userEvent.setup();
    await openPreview();
    await user.click(screen.getByRole('combobox', { name: 'Language' }));
    await user.click(await screen.findByRole('option', { name: 'Türkçe' }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Bileşen önizlemesi' }),
    ).toBeInTheDocument();
    expect(screen.getAllByText('Sentetik önizleme verisi').length).toBeGreaterThan(0);
    expect(screen.getByRole('heading', { level: 2, name: 'Veri tablosu' })).toBeInTheDocument();
    expect(document.documentElement.lang).toBe('tr');
    expect(screen.getByText('Sayfa 1 / 2.000')).toBeInTheDocument();
  });

  it('the theme switcher applies light, dark and system', async () => {
    const user = userEvent.setup();
    const { platform } = await openPreview({ systemTheme: 'light' });
    const pick = async (name: string) => {
      await user.click(screen.getByRole('combobox', { name: 'Theme' }));
      await user.click(await screen.findByRole('option', { name }));
    };
    await pick('Dark');
    expect(document.documentElement).toHaveClass('dark');
    await pick('Light');
    expect(document.documentElement).not.toHaveClass('dark');
    await pick('System');
    act(() => platform.setSystemTheme('dark'));
    expect(document.documentElement).toHaveClass('dark');
  });

  it('shows a daemon-unavailable status that is not an empty state', async () => {
    const { platform } = await openPreview();
    const header = within(screen.getByRole('banner'));
    expect(header.getByText('Daemon connected')).toBeInTheDocument();
    act(() => platform.setConnection({ state: 'unavailable', reason: 'not_running' }));
    expect(await header.findByText('Daemon unavailable')).toBeInTheDocument();
  });

  it('validation form shows accessible errors, then succeeds with a toast', async () => {
    const user = userEvent.setup();
    await openPreview();
    const form = screen.getByRole('form', { name: 'Form with validation' });
    await user.click(within(form).getByRole('button', { name: 'Create synthetic item' }));
    const title = within(form).getByRole('textbox', { name: /Title/ });
    expect(title).toHaveAttribute('aria-invalid', 'true');
    expect(title).toHaveFocus();
    expect(within(form).getByText('The title is required.')).toBeInTheDocument();
    await user.type(title, 'ab');
    await user.click(within(form).getByRole('button', { name: 'Create synthetic item' }));
    expect(
      within(form).getByText('The title needs at least three characters.'),
    ).toBeInTheDocument();
    await user.type(title, 'c');
    await user.click(within(form).getByRole('combobox', { name: /Kind/ }));
    await user.click(await screen.findByRole('option', { name: 'Decision' }));
    await user.click(within(form).getByRole('button', { name: 'Create synthetic item' }));
    expect(await screen.findByText('Synthetic item created')).toBeInTheDocument();
    expect(title).toHaveValue('');
  });

  it('typed confirmation of a destructive action works from the preview', async () => {
    const user = userEvent.setup();
    await openPreview();
    await user.click(screen.getByRole('button', { name: 'Purge item…' }));
    const dialog = await screen.findByRole('alertdialog', { name: 'Purge this synthetic item?' });
    const confirm = within(dialog).getByRole('button', { name: 'Purge' });
    expect(confirm).toBeDisabled();
    await user.type(within(dialog).getByLabelText('Type PURGE to confirm'), 'PURGE');
    await user.click(confirm);
    expect(await screen.findByText('Action confirmed (nothing was changed).')).toBeInTheDocument();
  });

  it('the command palette navigates to a section and toggles the theme and language', async () => {
    const user = userEvent.setup();
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    await openPreview();
    await user.keyboard('{Control>}k{/Control}');
    const input = await screen.findByRole('combobox', { name: 'Search commands' });
    await user.type(input, 'virtual');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(scroll).toHaveBeenCalled());
    await waitFor(() =>
      expect(
        document.getElementById('virtual')!.querySelector('[data-section-heading]'),
      ).toHaveFocus(),
    );

    await user.keyboard('{Control>}k{/Control}');
    await user.type(await screen.findByRole('combobox'), 'toggle theme');
    await user.keyboard('{Enter}');
    await waitFor(() => expect(document.documentElement).toHaveClass('dark'));

    await user.keyboard('{Control>}k{/Control}');
    await user.type(await screen.findByRole('combobox'), 'switch language');
    await user.keyboard('{Enter}');
    expect(
      await screen.findByRole('heading', { level: 1, name: 'Bileşen önizlemesi' }),
    ).toBeInTheDocument();
  });

  it('the cache section seeds synthetic queries and discards them per reason', async () => {
    const user = userEvent.setup();
    await openPreview();
    const section = document.getElementById('cache')!;
    await user.click(within(section).getByRole('button', { name: 'Seed synthetic cache' }));
    expect(await within(section).findByText('4 cached queries')).toBeInTheDocument();
    await user.click(within(section).getByRole('button', { name: 'Discard on: redaction' }));
    await waitFor(() => expect(within(section).getByText('2 cached queries')).toBeInTheDocument());
    await user.click(
      within(section).getByRole('button', { name: 'Discard on: credential change' }),
    );
    await waitFor(() => expect(within(section).getByText('0 cached queries')).toBeInTheDocument());
    void queryKeys;
  });

  it('keeps the grid children shrinkable so nothing widens the page at 375 px', async () => {
    await openPreview();
    const nav = screen.getByRole('navigation', { name: 'Preview sections' });
    const main = screen.getByRole('main');
    const grid = main.parentElement!;
    expect(grid).toBe(nav.parentElement);
    expect(grid.className).toMatch(/\bgrid-cols-1\b/);
    expect(nav).toHaveClass('min-w-0');
    expect(main).toHaveClass('min-w-0');
    expect(main).toHaveClass('grid-cols-1');
    // the section list scrolls inside the nav instead of widening the track
    expect(nav.querySelector('ul')).toHaveClass('overflow-x-auto');
    for (const id of SECTION_IDS) {
      const section = document.getElementById(id)!;
      expect(section, id).toHaveClass('min-w-0');
      expect(section.lastElementChild, id).toHaveClass('min-w-0');
      expect(section.lastElementChild, id).toHaveClass('grid-cols-1');
    }
    // wide content scrolls inside its own container
    const tableWrapper = document.querySelector('[data-slot="data-table"]')!.firstElementChild!;
    expect(tableWrapper).toHaveClass('overflow-x-auto');
    const formatTable = document.getElementById('format')!.querySelector('table')!;
    expect(formatTable.parentElement).toHaveClass('overflow-x-auto');
    expect(document.querySelector('[data-slot="virtual-list"]')).toHaveClass('overflow-auto');
  });

  it('is the only page with the 375px-friendly layout hooks (no fixed widths wider than the viewport)', async () => {
    await openPreview();
    const src = readFileSync(join(__dirname, '../src/preview/PreviewPage.tsx'), 'utf8');
    expect(src).toMatch(/overflow-x-auto/);
    expect(src).toMatch(/lg:grid-cols-/);
    expect(src).not.toMatch(/min-w-\[(?:[4-9]\d\d|\d{4,})px\]/);
  });
});

describe('automated accessibility of the preview (axe)', () => {
  it.each([
    ['light', 'en'],
    ['dark', 'en'],
    ['light', 'tr'],
    ['dark', 'tr'],
  ] as const)('has no violations (%s theme, %s)', async (theme, locale) => {
    window.localStorage.setItem(
      'kaiwen-ui-appearance-preferences',
      JSON.stringify({ theme, locale }),
    );
    await openPreview();
    await expectNoA11yViolations();
  });

  it('has no violations with the palette open', async () => {
    const user = userEvent.setup();
    await openPreview();
    await user.keyboard('{Control>}k{/Control}');
    await screen.findByRole('combobox');
    await expectNoA11yViolations();
  });
});

describe('catalogue usage', () => {
  function files(dir: string): string[] {
    return readdirSync(dir).flatMap((f) => {
      const p = join(dir, f);
      return statSync(p).isDirectory() ? files(p) : /\.tsx?$/.test(p) ? [p] : [];
    });
  }
  const has = (path: string) =>
    path.split('.').reduce<unknown>((o, k) => (o as Record<string, unknown> | undefined)?.[k], {
      ...en,
      preview: previewEn,
    }) !== undefined;

  it('every literal translation key used in the application exists in the English catalogue', () => {
    const missing: string[] = [];
    for (const f of files(join(__dirname, '../src'))) {
      const src = readFileSync(f, 'utf8');
      for (const m of src.matchAll(/\bt\(\s*'([\w.]+)'/g)) {
        const key = m[1]!;
        const plural = has(`${key}_other`);
        if (!has(key) && !plural) missing.push(`${f}: ${key}`);
      }
      for (const m of src.matchAll(
        /(?:labelKey|groupKey|descriptionKey|titleKey):\s*'([\w.]+)'/g,
      )) {
        if (!has(m[1]!)) missing.push(`${f}: ${m[1]}`);
      }
    }
    expect(missing).toEqual([]);
  });

  it('application sources contain no hard-coded user-facing JSX text', () => {
    const offenders: string[] = [];
    for (const f of files(join(__dirname, '../src')).filter((p) => p.endsWith('.tsx'))) {
      const src = readFileSync(f, 'utf8')
        .replace(/\/\*[\s\S]*?\*\//g, '')
        .replace(/^\s*\/\/.*$/gm, '');
      for (const m of src.matchAll(/>\s*([A-Za-z][A-Za-z' ,.!?-]{2,}[A-Za-z.!?])\s*</g))
        offenders.push(`${f}: ${m[1]}`);
      for (const m of src.matchAll(/\b(aria-label|placeholder|title|alt)="([^"{}]+)"/g))
        offenders.push(`${f}: ${m[0]}`);
    }
    expect(offenders).toEqual([]);
  });
});

describe('component gallery (deferred sections)', () => {
  const deferred = ['display', 'inputs', 'navigation', 'panels', 'ai', 'charts', 'code'] as const;

  it('keeps the heavy sections unmounted until they are near the viewport, but navigable', async () => {
    window.location.hash = '';
    await openPreview();
    for (const id of deferred) {
      const section = document.getElementById(id)!;
      expect(within(section).getByRole('heading', { level: 2 })).toBeInTheDocument();
      expect(section.querySelector('[data-slot=example]')).toBeNull();
    }
  });

  it.each(deferred)(
    'the %s section renders its examples with docs links and no axe violations',
    async (id) => {
      window.location.hash = `#${id}`;
      try {
        await openPreview();
        const section = document.getElementById(id)!;
        await waitFor(() =>
          expect(section.querySelectorAll('[data-slot=example]').length).toBeGreaterThan(0),
        );
        for (const link of within(section).getAllByRole('link', { name: /Official docs/ })) {
          expect(link.getAttribute('href')).toMatch(
            /^https:\/\/ui\.shadcn\.com\/docs\/components\/base\//,
          );
          expect(link).toHaveAttribute('rel', 'noopener noreferrer');
        }
        await expectNoA11yViolations(section);
      } finally {
        window.location.hash = '';
      }
    },
  );

  it('the catalogue lists all 68 entries and the two compatibility exceptions have a reason', async () => {
    await openPreview();
    const section = document.getElementById('catalogue')!;
    expect(within(section).getByRole('list', { name: 'Catalogue entries' }).children).toHaveLength(
      68,
    );
    const blocked = document.getElementById('blocked')!;
    expect(
      within(blocked)
        .getAllByRole('link')
        .map((l) => l.textContent),
    ).toEqual(['Command', 'Sonner']);
    const list = within(section).getByRole('list', { name: 'Catalogue entries' });
    expect(within(list).queryByText('Blocked: dependency approval')).toBeNull();
    expect(within(list).getAllByText('Compatibility exception (documented)')).toHaveLength(2);
  });

  it('the combobox shows the localized label (not the raw value) after keyboard selection, in EN and TR', async () => {
    const user = userEvent.setup();
    window.location.hash = '#inputs';
    try {
      await openPreview();
      const pick = async (name: string, typed: string, label: string) => {
        const input = await screen.findByRole('combobox', { name });
        await user.click(input);
        await user.clear(input);
        await user.type(input, typed);
        await screen.findByRole('listbox');
        await user.keyboard('{ArrowDown}{Enter}');
        await waitFor(() => expect(input).toHaveValue(label));
        expect(input).not.toHaveValue('banana');
      };
      await pick('Synthetic fruit', 'ban', 'Banana');
      await user.click(screen.getByRole('combobox', { name: 'Language' }));
      await user.click(await screen.findByRole('option', { name: 'Türkçe' }));
      await pick('Sentetik meyve', 'muz', 'Muz');
    } finally {
      window.location.hash = '';
    }
  });

  it('the code section renders untrusted snippets as text, never as markup, with translated copy labels', async () => {
    const user = userEvent.setup();
    window.location.hash = '#code';
    try {
      await openPreview();
      const section = document.getElementById('code')!;
      const markdown = await waitFor(() => {
        const block = section.querySelector<HTMLElement>('[data-language=markdown]');
        expect(block).not.toBeNull();
        return block!;
      });
      await waitFor(() => expect(markdown.textContent).toContain('<script>alert(1)</script>'));
      expect(section.querySelector('script, img')).toBeNull();
      expect(section.querySelectorAll('[data-language]').length).toBe(11);
      expect(within(section).getAllByRole('button', { name: 'Copy' }).length).toBeGreaterThan(0);
      await user.click(screen.getByRole('combobox', { name: 'Language' }));
      await user.click(await screen.findByRole('option', { name: 'Türkçe' }));
      await waitFor(() =>
        expect(within(section).getAllByRole('button', { name: 'Kopyala' }).length).toBeGreaterThan(
          0,
        ),
      );
    } finally {
      window.location.hash = '';
    }
  });

  it('the charts section renders the six official chart types with locale-formatted labels', async () => {
    window.location.hash = '#charts';
    try {
      await openPreview();
      const section = document.getElementById('charts')!;
      await waitFor(() => expect(section.querySelectorAll('[data-slot=chart]').length).toBe(6));
      for (const name of ['Area', 'Bar', 'Line', 'Pie', 'Radar', 'Radial']) {
        expect(
          within(section).getByRole('heading', { level: 3, name: `Chart · ${name}` }),
        ).toBeInTheDocument();
      }
      expect(within(section).getAllByText('January to June 2026').length).toBeGreaterThan(0);
      const user = userEvent.setup();
      await user.click(screen.getByRole('combobox', { name: 'Language' }));
      await user.click(await screen.findByRole('option', { name: 'Türkçe' }));
      await waitFor(() =>
        expect(within(section).getAllByText('Ocak – Haziran 2026').length).toBeGreaterThan(0),
      );
      expect(within(section).getAllByText('Bu ay %5,2 artış (sentetik)').length).toBe(6);
      expect(
        within(section).getByRole('heading', { level: 3, name: 'Chart · Pie' }),
      ).toBeInTheDocument();
    } finally {
      window.location.hash = '';
    }
  });
});

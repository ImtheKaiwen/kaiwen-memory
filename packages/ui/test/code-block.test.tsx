import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import * as React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
  CodeBlockHeader,
  CodeBlockLine,
  CodeBlockTitle,
  useHighlightedCode,
} from '../src';
import { getLoadedLanguages, loadHighlighter, supportedLanguages } from '../src/lib/highlighter';
import { expectNoA11yViolations } from './axe';

const BOUNDED = [
  'bash',
  'javascript',
  'json',
  'markdown',
  'powershell',
  'python',
  'rust',
  'sql',
  'toml',
  'typescript',
  'yaml',
];

function Sample({ code, language, title }: { code: string; language: string; title?: string }) {
  const lines = useHighlightedCode(code, language);
  return (
    <CodeBlock>
      <CodeBlockHeader>
        <CodeBlockTitle>{title ?? 'sample'}</CodeBlockTitle>
        <span data-testid="language">{language}</span>
        <CodeBlockActions>
          <CodeBlockCopyButton value={code} label="Copy" copiedLabel="Copied" />
        </CodeBlockActions>
      </CodeBlockHeader>
      <CodeBlockContent aria-label={`${language} code`}>
        {lines.map((line, index) => (
          <CodeBlockLine key={index}>{line}</CodeBlockLine>
        ))}
      </CodeBlockContent>
    </CodeBlock>
  );
}

/** Waits until at least one highlighted token (a span with a Shiki colour variable) is rendered. */
async function highlighted(container: HTMLElement) {
  await waitFor(() => {
    expect(
      container.querySelector('[data-slot="code-block-code"] span[style*="--shiki"]'),
    ).not.toBeNull();
  });
}

/** The displayed text, one entry per rendered line (lines are block elements, so textContent alone has no newlines). */
function codeText(container: HTMLElement) {
  return [...container.querySelectorAll('[data-slot="code-block-line-content"]')]
    .map((l) => l.textContent)
    .join('\n');
}

afterEach(() => {
  vi.useRealTimers();
});

describe('Code Block (official shadcn base-vega, Shiki)', () => {
  it.each([
    ['json', '{"name": "kaiwen", "n": 1}', '"kaiwen"'],
    ['rust', 'fn main() { let x: u32 = 1; }', 'fn'],
    ['powershell', 'Get-ChildItem -Path . | Where-Object { $_.Length -gt 1 }', 'Get-ChildItem'],
  ])('renders highlighted tokens for %s', async (language, code, token) => {
    const { container } = render(<Sample code={code} language={language} />);
    await highlighted(container);
    const tokens = [...container.querySelectorAll('span[style*="--shiki-light"]')];
    expect(tokens.length).toBeGreaterThan(1);
    expect(tokens.some((t) => t.textContent === token)).toBe(true);
    // light and dark variables on every token, joined text equals the source
    expect(tokens.every((t) => (t as HTMLElement).style.cssText.includes('--shiki-dark'))).toBe(
      true,
    );
    expect(container.querySelector('code')?.textContent).toBe(code);
  });

  it('shows the language label and a long line stays a horizontally scrollable region', async () => {
    const long = `{"k": "${'x'.repeat(500)}"}`;
    const { container } = render(<Sample code={long} language="json" />);
    expect(screen.getByTestId('language')).toHaveTextContent('json');
    await highlighted(container);
    const pre = container.querySelector('pre[data-slot="code-block-content"]') as HTMLElement;
    expect(pre.className).toContain('overflow-auto');
    expect(pre.hasAttribute('data-wrap')).toBe(false);
    expect(pre.tabIndex).toBe(0); // keyboard-scrollable
  });

  it('treats inherited object keys as unknown languages instead of failing', async () => {
    for (const name of ['constructor', '__proto__', 'toString', 'hasOwnProperty']) {
      await expect(loadHighlighter(name)).resolves.toBeNull();
    }
  });

  it('falls back to plain escaped text for an unknown language', async () => {
    const code = 'let a = 1 < 2 && "x";';
    const { container } = render(<Sample code={code} language="cobol" />);
    await new Promise((r) => setTimeout(r, 50));
    expect(container.querySelector('span[style*="--shiki"]')).toBeNull();
    expect(container.querySelector('code')?.textContent).toBe(code);
    expect(container.querySelector('code')?.innerHTML).toContain('&lt; 2 &amp;&amp;');
    expect(await loadHighlighter('cobol')).toBeNull();
    expect(await loadHighlighter('css')).toBeNull(); // upstream default languages outside the bounded list
  });

  it('renders a script / img onerror payload as text and creates no element', async () => {
    const payload = '<script>window.__pwned = 1</script>\n<img src=x onerror="window.__pwned = 2">';
    for (const language of ['markdown', 'json', 'bash', 'unknown']) {
      const { container, unmount } = render(<Sample code={payload} language={language} />);
      if (language !== 'unknown') await highlighted(container);
      else await new Promise((r) => setTimeout(r, 20));
      expect(container.querySelector('script')).toBeNull();
      expect(container.querySelector('img')).toBeNull();
      expect(container.querySelector('[onerror]')).toBeNull();
      expect(codeText(container)).toBe(payload);
      expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
      unmount();
    }
  });

  it('copies the code to the clipboard and announces the state accessibly', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    const code = 'SELECT 1;';
    const { container } = render(<Sample code={code} language="sql" />);
    await highlighted(container);
    const button = screen.getByRole('button', { name: 'Copy' });
    fireEvent.click(button);
    expect(writeText).toHaveBeenCalledWith(code);
    await waitFor(() => expect(screen.getByRole('button', { name: 'Copied' })).toBeInTheDocument());
    const live = container.querySelector('[aria-live="polite"]');
    expect(live).toHaveTextContent('Copied');
  });

  it('keeps the Copy state when the clipboard is refused', async () => {
    const writeText = vi.fn().mockRejectedValue(new Error('denied'));
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    render(<Sample code="x" language="json" />);
    fireEvent.click(screen.getByRole('button', { name: 'Copy' }));
    await waitFor(() => expect(writeText).toHaveBeenCalled());
    expect(screen.getByRole('button', { name: 'Copy' })).toBeInTheDocument();
  });

  it('registers only the bounded language list', async () => {
    expect([...supportedLanguages].sort()).toEqual(BOUNDED);
    for (const language of [...BOUNDED, 'ps1', 'pwsh', 'rs', 'sh', 'py', 'ts', 'js', 'yml', 'md']) {
      expect(await loadHighlighter(language)).not.toBeNull();
    }
    // Shiki also lists each grammar's own aliases (js, ps1, md, ...); every loaded name must be a bounded
    // language or one of those aliases, and no grammar outside the list may be registered.
    const loaded = await getLoadedLanguages();
    for (const name of BOUNDED) expect(loaded).toContain(name);
    for (const other of [
      'css',
      'html',
      'jsx',
      'tsx',
      'diff',
      'go',
      'java',
      'c',
      'cpp',
      'php',
      'ruby',
      'xml',
    ])
      expect(loaded).not.toContain(other);
    expect(loaded.length).toBeLessThan(40);
  });

  it('has no accessibility violations', async () => {
    const { container } = render(<Sample code={'{"a": 1}'} language="json" title="config.json" />);
    await highlighted(container);
    await expectNoA11yViolations(container);
  });
});

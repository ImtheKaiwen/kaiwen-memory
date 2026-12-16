// Provenance: shadcn/ui "base-vega" style (Base UI variant), library "highlighter" of the "use-highlighted-code" registry item.
// Upstream: https://ui.shadcn.com/r/styles/base-vega/use-highlighted-code.json (https://github.com/shadcn-ui/ui), MIT licence, Copyright (c) 2023 shadcn (full text in packages/config/THIRD-PARTY.md).
// Retrieved 2026-12-17 from the official registry (registry JSON SHA-256 3d9dce405d31b3ce7cd6517a42f11e3f144681b69b535eee5d7cde859eae8819).
// Deviations from upstream (all documented in docs/ui/COMPONENT-COVERAGE.md, "Code Block"):
//  - the language table is the bounded list approved for Kaiwen Memory (JSON, Python, TypeScript, JavaScript, Rust, Bash, PowerShell, TOML, YAML, SQL, Markdown);
//    the upstream css/diff/html/jsx/tsx entries are removed and rust/powershell/toml (+ aliases rs, ps1, pwsh) are added, using the same upstream pattern;
//  - two read-only helpers (`supportedLanguages`, `getLoadedLanguages`) are exported so tests can prove that only the bounded list is ever registered.
// The upstream engine choice is kept: `shiki/core` + the JavaScript RegExp engine (no WASM, no eval), grammars and themes are fine-grained dynamic imports.
import * as React from 'react';
import { createHighlighterCore, type GrammarState, type HighlighterCore } from 'shiki/core';
import { createJavaScriptRegexEngine } from 'shiki/engine/javascript';

// The bounded language list. Each language loads the first time it is used.
const languages = {
  bash: () => import('shiki/langs/shellscript.mjs'),
  javascript: () => import('shiki/langs/javascript.mjs'),
  json: () => import('shiki/langs/json.mjs'),
  markdown: () => import('shiki/langs/markdown.mjs'),
  powershell: () => import('shiki/langs/powershell.mjs'),
  python: () => import('shiki/langs/python.mjs'),
  rust: () => import('shiki/langs/rust.mjs'),
  sql: () => import('shiki/langs/sql.mjs'),
  toml: () => import('shiki/langs/toml.mjs'),
  typescript: () => import('shiki/langs/typescript.mjs'),
  yaml: () => import('shiki/langs/yaml.mjs'),
};

export const supportedLanguages = Object.keys(languages) as ReadonlyArray<keyof typeof languages>;

const aliases: Record<string, keyof typeof languages> = {
  js: 'javascript',
  md: 'markdown',
  pwsh: 'powershell',
  ps1: 'powershell',
  py: 'python',
  rs: 'rust',
  sh: 'bash',
  shell: 'bash',
  shellscript: 'bash',
  ts: 'typescript',
  yml: 'yaml',
  zsh: 'bash',
};

let highlighter: Promise<HighlighterCore> | undefined;

function getHighlighter() {
  highlighter ??= createHighlighterCore({
    themes: [import('shiki/themes/github-light.mjs'), import('shiki/themes/github-dark.mjs')],
    langs: [],
    engine: createJavaScriptRegexEngine({ forgiving: true }),
  });

  return highlighter;
}

function getLanguage(language: string) {
  const name = language.toLowerCase();

  if (name === 'ansi') {
    return name;
  }

  // Own properties only (deviation from upstream `in` / plain indexing): names such as `constructor` or
  // `__proto__` must fall back to plain text instead of reaching `loadLanguage` with an inherited value.
  if (Object.hasOwn(languages, name)) {
    return name as keyof typeof languages;
  }

  return Object.hasOwn(aliases, name) ? (aliases[name] ?? null) : null;
}

// Loads a language and returns a highlighter for it, or null for a language
// that is not listed.
export async function loadHighlighter(language: string) {
  const lang = getLanguage(language);

  if (!lang) {
    return null;
  }

  const shiki = await getHighlighter();

  if (lang !== 'ansi' && !shiki.getLoadedLanguages().includes(lang)) {
    await shiki.loadLanguage(languages[lang]);
  }

  return {
    // Returns one React node per line, and the grammar state after the last
    // line. Pass that state back to continue where the code left off.
    highlight(code: string, state?: GrammarState) {
      const tokenize = (text: string) =>
        shiki.codeToTokens(text, {
          lang,
          themes: { light: 'github-light', dark: 'github-dark' },
          defaultColor: false,
          grammarState: state,
        }).tokens;

      // ANSI has no grammar state, so each line is tokenized on its own and
      // gets the same colors whether it arrives in one piece or streams.
      const tokens =
        lang === 'ansi' ? code.split('\n').flatMap((line) => tokenize(line)) : tokenize(code);

      return {
        lines: tokens.map((line) =>
          line.map((token, index) => (
            <span
              key={index}
              style={token.htmlStyle as React.CSSProperties}
              className="text-(--shiki-light) dark:text-(--shiki-dark)"
            >
              {token.content}
            </span>
          )),
        ),
        state: shiki.getLastGrammarState(tokens),
      };
    },
  };
}

// Returns one React node per line, or null for a language that is not listed.
export async function highlightCode(code: string, language: string) {
  const highlighter = await loadHighlighter(language);

  return highlighter ? highlighter.highlight(code).lines : null;
}

// The grammars registered so far (empty before the first highlight).
export async function getLoadedLanguages() {
  return highlighter ? (await highlighter).getLoadedLanguages() : [];
}

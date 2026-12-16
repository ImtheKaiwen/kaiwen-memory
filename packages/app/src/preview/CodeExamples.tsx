import { useTranslation } from '@kaiwen-technologies/i18n';
import {
  CodeBlock,
  CodeBlockActions,
  CodeBlockContent,
  CodeBlockCopyButton,
  CodeBlockHeader,
  CodeBlockLine,
  CodeBlockTitle,
  useHighlightedCode,
} from '@kaiwen-technologies/ui';
import { FileCodeIcon } from 'lucide-react';
import { Example } from './Section';

/*
 * Official base-vega `code-block-example` patterns (Syntax Highlighting with header, copy action and line numbers;
 * Languages; long lines that scroll horizontally) with synthetic snippets in the 11 languages registered by
 * `packages/ui/src/lib/highlighter.tsx`. Every snippet is display text only: it is tokenized and rendered as React
 * text nodes, never evaluated. Loaded lazily (React.lazy) when the "code" section is near the viewport; each grammar
 * is its own chunk, fetched from this origin on first use.
 */

const SAMPLES = [
  {
    language: 'json',
    title: 'memory.json',
    code: '{\n  "id": "syn-00001",\n  "kind": "fact",\n  "title": "Synthetic memory 1",\n  "pinned": false\n}\n',
  },
  {
    language: 'python',
    title: 'example.py',
    code: 'from synthetic_client import Client\n\nwith Client.local() as client:\n    for memory in client.memories.list(limit=10):\n        print(memory.title)\n',
  },
  {
    language: 'typescript',
    title: 'example.ts',
    code: "import { createClient } from './synthetic-client';\n\nconst client = createClient({ baseUrl: 'http://127.0.0.1:7437' });\nconst page = await client.memories.list({ limit: 10 });\nconsole.log(page.items.length);\n",
  },
  {
    language: 'javascript',
    title: 'example.js',
    code: "const titles = ['Synthetic memory 1', 'Synthetic memory 2'];\nfor (const title of titles) {\n  console.log(title.toUpperCase());\n}\n",
  },
  {
    language: 'rust',
    title: 'example.rs',
    code: 'fn main() {\n    let kinds = ["fact", "decision", "preference"];\n    for (index, kind) in kinds.iter().enumerate() {\n        println!("{index}: {kind}");\n    }\n}\n',
  },
  {
    language: 'bash',
    title: 'Terminal',
    code: 'kaiwen-memory version\nkaiwen-memory serve --port 7437 # loopback only\n',
  },
  {
    language: 'powershell',
    title: 'PowerShell',
    code: "$items = Get-ChildItem -Path .\\synthetic -Filter '*.json'\n$items | ForEach-Object { Write-Output $_.Name }\n",
  },
  {
    language: 'toml',
    title: 'config.toml',
    code: '[server]\nhost = "127.0.0.1"\nport = 7437\n\n[retention]\ndays = 30\n',
  },
  {
    language: 'yaml',
    title: 'workflow.yml',
    code: 'name: synthetic\non: [push]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo "synthetic"\n',
  },
  {
    language: 'sql',
    title: 'query.sql',
    code: "SELECT id, title\nFROM memories\nWHERE kind = 'fact'\nORDER BY updated_at DESC\nLIMIT 10;\n",
  },
  {
    language: 'markdown',
    title: 'notes.md',
    code: '# Synthetic notes\n\n- **Bold** and `code` are highlighted.\n- Markup stays text: <script>alert(1)</script> <img src=x onerror=alert(2)>\n',
  },
] as const;

const SOURCE = SAMPLES[2].code;

/** File names are upstream-style identifiers, not translated text. */
const LONG_TITLE = 'long.rs';

const LONG_LINE =
  'fn synthetic() -> Vec<&\'static str> { vec!["a very long synthetic line that keeps going so that the code block has to scroll horizontally instead of wrapping", "and a second value"] }\n';

function CopyButton({ value }: { value: string }) {
  const { t } = useTranslation();
  return (
    <CodeBlockCopyButton
      value={value}
      label={t('preview.gallery.code.copy')}
      copiedLabel={t('preview.gallery.code.copied')}
    />
  );
}

function Highlighted({
  code,
  language,
  numbered,
}: {
  code: string;
  language: string;
  numbered?: boolean;
}) {
  const lines = useHighlightedCode(code, language);
  return (
    <CodeBlockContent lineNumbers={numbered}>
      {lines.map((line, index) => (
        <CodeBlockLine key={index}>{line}</CodeBlockLine>
      ))}
    </CodeBlockContent>
  );
}

function SyntaxExample() {
  return (
    <Example slug="code-block" name="Code Block · Syntax Highlighting">
      <CodeBlock>
        <CodeBlockHeader>
          <CodeBlockTitle>
            <FileCodeIcon aria-hidden="true" />
            {SAMPLES[2].title}
          </CodeBlockTitle>
          <CodeBlockActions>
            <CopyButton value={SOURCE} />
          </CodeBlockActions>
        </CodeBlockHeader>
        <Highlighted code={SOURCE} language="typescript" numbered />
      </CodeBlock>
    </Example>
  );
}

function LanguagesExample() {
  const { t } = useTranslation();
  return (
    <Example slug="code-block" name="Code Block · Languages">
      <div className="grid w-full min-w-0 gap-4 lg:grid-cols-2">
        {SAMPLES.map((sample) => (
          <CodeBlock key={sample.language} data-language={sample.language}>
            <CodeBlockHeader>
              <CodeBlockTitle>
                {sample.title}
                <span className="text-muted-foreground">
                  {' · '}
                  {t('preview.gallery.code.language', { language: sample.language })}
                </span>
              </CodeBlockTitle>
              <CodeBlockActions>
                <CopyButton value={sample.code} />
              </CodeBlockActions>
            </CodeBlockHeader>
            <Highlighted code={sample.code} language={sample.language} />
          </CodeBlock>
        ))}
      </div>
    </Example>
  );
}

function LongLineExample() {
  const { t } = useTranslation();
  return (
    <Example slug="code-block" name="Code Block · Long lines">
      <p className="max-w-prose text-sm text-muted-foreground">
        {t('preview.gallery.code.longNote')}
      </p>
      <CodeBlock className="w-full">
        <CodeBlockHeader>
          <CodeBlockTitle>{LONG_TITLE}</CodeBlockTitle>
          <CodeBlockActions>
            <CopyButton value={LONG_LINE} />
          </CodeBlockActions>
        </CodeBlockHeader>
        <Highlighted code={LONG_LINE} language="rust" numbered />
      </CodeBlock>
    </Example>
  );
}

export default function CodeExamples() {
  return (
    <div className="grid min-w-0 gap-6">
      <SyntaxExample />
      <LanguagesExample />
      <LongLineExample />
    </div>
  );
}

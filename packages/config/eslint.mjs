// Shared ESLint flat configuration for the frontend workspace.
// `layer` selects the dependency-direction rule: apps -> app -> (ui, i18n, platform, api-client);
// ui, i18n, platform and api-client never import the application layer or each other
// (api-client may use the platform interface types).
import js from '@eslint/js';
import globals from 'globals';
import reactHooks from 'eslint-plugin-react-hooks';
import tseslint from 'typescript-eslint';

const NS = '@kaiwen-technologies/';
const FORBIDDEN = {
  web: [],
  app: ['web'],
  ui: ['web', 'app', 'i18n', 'platform', 'api-client'],
  i18n: ['web', 'app', 'ui', 'platform', 'api-client'],
  platform: ['web', 'app', 'ui', 'i18n', 'api-client'],
  'api-client': ['web', 'app', 'ui', 'i18n'],
  config: [],
};

/** @param {{ layer: keyof typeof FORBIDDEN, react?: boolean }} options */
export function createConfig({ layer, react = true }) {
  const forbidden = FORBIDDEN[layer] ?? [];
  return tseslint.config(
    { ignores: ['dist/**', 'coverage/**', 'node_modules/**'] },
    js.configs.recommended,
    ...tseslint.configs.recommended,
    {
      languageOptions: { globals: { ...globals.browser, ...globals.node } },
      rules: {
        '@typescript-eslint/consistent-type-imports': 'error',
        '@typescript-eslint/no-unused-vars': ['error', { argsIgnorePattern: '^_' }],
        // the core rule is replaced by the TypeScript one, which understands `allowTypeImports`
        'no-restricted-imports': 'off',
        '@typescript-eslint/no-restricted-imports': [
          'error',
          {
            patterns: [
              {
                group: forbidden.flatMap((n) => [`${NS}${n}`, `${NS}${n}/*`]),
                message: `Layer "${layer}" must not import ${NS}${forbidden.join(', ')} (dependency direction).`,
              },
              {
                group: ['@radix-ui/*', 'radix-ui', 'cmdk'],
                message:
                  'Base UI is the only primitive foundation (no Radix; cmdk depends on Radix).',
              },
              ...(layer === 'config'
                ? []
                : [
                    {
                      group: [`${NS}memory`, `${NS}memory/*`],
                      allowTypeImports: true,
                      message:
                        'The TypeScript SDK runtime is Node-only: browser packages may import its TYPES only (`import type`).',
                    },
                  ]),
            ].filter((p) => p.group.length > 0),
          },
        ],
      },
    },
    ...(react ? [reactHooks.configs.flat.recommended] : []),
  );
}

export default createConfig;

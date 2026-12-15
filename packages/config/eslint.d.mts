import type { Linter } from 'eslint';
export function createConfig(options: {
  layer: 'web' | 'app' | 'ui' | 'i18n' | 'platform' | 'api-client' | 'config';
  react?: boolean;
}): Linter.Config[];
export default createConfig;

export const SHOWCASE_MARKERS: readonly string[];
export const SHOWCASE_FILE_PATTERN: RegExp;
export function findShowcaseLeaks(distDir: string, markers?: readonly string[]): string[];

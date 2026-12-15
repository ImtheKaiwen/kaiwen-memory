/**
 * Query-key factory. Every key starts with `['kaiwen', ...]`. Workspace-bound data lives under
 * `['kaiwen', 'ws', workspaceId, ...]`, so a workspace-level discard is a prefix removal.
 * Keys carry identifiers and a fingerprint of the request parameters, never the parameters themselves: raw search
 * text is not visible in the cache, in devtools or in a cache dump. The fingerprint (FNV-1a over the canonical
 * JSON) is for de-duplication only; it is NOT a security boundary.
 */
export const ROOT = 'kaiwen' as const;

export type QueryKey = readonly unknown[];

function canonical(value: unknown): string {
  if (value === null || typeof value !== 'object') return JSON.stringify(value) ?? 'undefined';
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
  const entries = Object.entries(value as Record<string, unknown>)
    .filter(([, v]) => v !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
  return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${canonical(v)}`).join(',')}}`;
}

/** Stable, non-reversible-by-reading fingerprint of request parameters (see the note above). */
export function fingerprint(params: Readonly<Record<string, unknown>> | undefined): string {
  const text = canonical(params ?? {});
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return `p:${h.toString(16).padStart(8, '0')}`;
}

const ws = (workspaceId: string) => [ROOT, 'ws', workspaceId] as const;

export const queryKeys = {
  all: () => [ROOT] as const,
  daemon: {
    health: () => [ROOT, 'daemon', 'health'] as const,
  },
  workspaces: () => [ROOT, 'workspaces'] as const,
  workspace: (workspaceId: string) => ({
    all: () => ws(workspaceId),
    memories: (params?: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'memories', fingerprint(params)] as const,
    memory: (memoryId: string) => [...ws(workspaceId), 'memory', memoryId] as const,
    history: (memoryId: string) => [...ws(workspaceId), 'memory', memoryId, 'history'] as const,
    search: (params: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'search', fingerprint(params)] as const,
    commits: (params?: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'commits', fingerprint(params)] as const,
    diff: (commitId: string) => [...ws(workspaceId), 'diff', commitId] as const,
    receipts: (params?: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'receipts', fingerprint(params)] as const,
    sessions: () => [...ws(workspaceId), 'sessions'] as const,
  }),
} as const;

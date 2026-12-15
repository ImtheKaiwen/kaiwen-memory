/**
 * Query-key factory. Every key starts with `['kaiwen', ...]`. Workspace-bound data lives under
 * `['kaiwen', 'ws', workspaceId, ...]`, so a workspace-level discard is a prefix removal.
 * Keys carry identifiers only, never record content, tokens or search text of other principals.
 */
export const ROOT = 'kaiwen' as const;

export type QueryKey = readonly unknown[];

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
      [...ws(workspaceId), 'memories', params ?? {}] as const,
    memory: (memoryId: string) => [...ws(workspaceId), 'memory', memoryId] as const,
    history: (memoryId: string) => [...ws(workspaceId), 'memory', memoryId, 'history'] as const,
    search: (params: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'search', params] as const,
    commits: (params?: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'commits', params ?? {}] as const,
    diff: (commitId: string) => [...ws(workspaceId), 'diff', commitId] as const,
    receipts: (params?: Readonly<Record<string, unknown>>) =>
      [...ws(workspaceId), 'receipts', params ?? {}] as const,
    sessions: () => [...ws(workspaceId), 'sessions'] as const,
  }),
} as const;

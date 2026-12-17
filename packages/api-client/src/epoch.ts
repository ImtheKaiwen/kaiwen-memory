import type { QueryClient } from '@tanstack/react-query';

/**
 * Discard epochs. Removing queries from the cache does not make a MOUNTED observer forget the result it already
 * shows, so every discard also advances an epoch that `useOperationQuery` includes in its query key: the observer
 * moves to a fresh (pending) query and the discarded data disappears from the screen.
 */
/** Called after a bump with the bumped workspace id, or undefined when everything was bumped. */
export type BumpListener = (bumpedWorkspaceId?: string) => void;

export class EpochStore {
  private global = 0;
  private readonly byWorkspace = new Map<string, number>();
  private readonly listeners = new Set<BumpListener>();

  /** Advance the epoch of one workspace, or of everything when no workspace is given. */
  bump(workspaceId?: string): void {
    if (workspaceId === undefined) this.global += 1;
    else this.byWorkspace.set(workspaceId, (this.byWorkspace.get(workspaceId) ?? 0) + 1);
    for (const l of [...this.listeners]) l(workspaceId);
  }

  /** Stable primitive for useSyncExternalStore. */
  snapshot(workspaceId?: string): string {
    return `${this.global}.${workspaceId === undefined ? 0 : (this.byWorkspace.get(workspaceId) ?? 0)}`;
  }

  /** `listener` receives the scope that was bumped: a workspace id, or undefined for every workspace. */
  subscribe = (listener: BumpListener): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };
}

const stores = new WeakMap<QueryClient, EpochStore>();

export function epochStoreFor(queryClient: QueryClient): EpochStore {
  let s = stores.get(queryClient);
  if (!s) {
    s = new EpochStore();
    stores.set(queryClient, s);
  }
  return s;
}

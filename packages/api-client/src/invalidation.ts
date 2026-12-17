import type { Query, QueryClient } from '@tanstack/react-query';
import type { InMemoryDraftStore } from './drafts';
import { epochStoreFor } from './epoch';
import { queryKeys } from './keys';

/** Events after which cached server state is DISCARDED (removed), never refreshed in place. */
export type DiscardReason =
  | 'authorization_changed'
  | 'credential_changed'
  | 'workspace_changed'
  | 'redaction'
  | 'session_purge'
  | 'vault_replaced';

export interface VaultIdentityLike {
  readonly vaultId: string;
  readonly lineageId: string;
  readonly instanceId: string;
}

/** Reasons that affect everything the caller can see (not one workspace only). */
const GLOBAL: ReadonlySet<DiscardReason> = new Set([
  'authorization_changed',
  'credential_changed',
  'vault_replaced',
]);

/** The scope a discard bumps: its workspace for the workspace-scoped reasons, undefined (everything) otherwise. */
export function discardScope(
  reason: DiscardReason,
  workspaceId: string | undefined,
): string | undefined {
  return !GLOBAL.has(reason) && workspaceId !== undefined ? workspaceId : undefined;
}

/** Returns `vault_replaced` when vault, lineage or instance id differ, else undefined. */
export function detectVaultReplacement(
  previous: VaultIdentityLike | undefined,
  next: VaultIdentityLike | undefined,
): 'vault_replaced' | undefined {
  if (!previous || !next) return undefined;
  return previous.vaultId !== next.vaultId ||
    previous.lineageId !== next.lineageId ||
    previous.instanceId !== next.instanceId
    ? 'vault_replaced'
    : undefined;
}

/**
 * Mutations are discarded with the data they came from. A global discard clears the whole mutation cache. A
 * workspace-scoped one clears the mutations keyed to that workspace (`[ROOT, 'ws', id, ...]`, see
 * `useOperationMutation`) AND every mutation without a workspace key, because its scope is unknown: that part is
 * deliberately broad. Mutations keyed to other workspaces are kept.
 */
function discardMutations(queryClient: QueryClient, workspaceId: string | undefined): number {
  const cache = queryClient.getMutationCache();
  const count = cache.getAll().length;
  if (workspaceId === undefined) {
    cache.clear();
    return count;
  }
  let removed = 0;
  for (const m of cache.getAll()) {
    const key = m.options.mutationKey;
    const keyedWorkspace = key && key[0] === 'kaiwen' && key[1] === 'ws' ? key[2] : undefined;
    if (keyedWorkspace === undefined || keyedWorkspace === workspaceId) {
      cache.remove(m);
      removed += 1;
    }
  }
  return removed;
}

export interface InvalidationController {
  /**
   * Cancels in-flight reads and removes cached data. `workspaceId` scopes redaction, session purge and
   * workspace change to one workspace; the other reasons always discard everything. Matching drafts are deleted
   * on redaction/purge/vault replacement and kept (but re-validated by their binding) otherwise.
   */
  discard(reason: DiscardReason, workspaceId?: string): Promise<void>;
  /** Feed the daemon-reported identity; discards everything when it changes. Returns the reason if it did. */
  observeIdentity(identity: VaultIdentityLike | undefined): Promise<DiscardReason | undefined>;
  /**
   * Called synchronously, just before a discard removes a query from the cache, with that query's key. Lets
   * `attachErrorDiscard` tell the removals a discard makes from unrelated ones. Returns the unsubscribe function.
   */
  onRemoved(listener: (queryKey: readonly unknown[]) => void): () => void;
}

export function createInvalidationController(
  queryClient: QueryClient,
  drafts?: InMemoryDraftStore,
): InvalidationController {
  let last: VaultIdentityLike | undefined;
  const removalListeners = new Set<(queryKey: readonly unknown[]) => void>();
  const discard = async (reason: DiscardReason, workspaceId?: string): Promise<void> => {
    const scoped = !GLOBAL.has(reason) && workspaceId !== undefined;
    const queryKey = scoped ? queryKeys.workspace(workspaceId).all() : queryKeys.all();
    // Only queries that hold data or are loading need discarding. A query that merely ended in an error holds
    // nothing to hide and is kept: removing it would make its mounted observer refetch and fail again (a loop
    // when the discard itself was triggered by that error).
    const needsDiscard = (q: Query) => q.state.data !== undefined || q.state.fetchStatus !== 'idle';
    const find = () => queryClient.getQueryCache().findAll({ queryKey }).filter(needsDiscard);
    // Taken BEFORE the cancellation: a read that is loading now holds no data afterwards, but its observer must
    // still be re-keyed.
    const loading = find();
    let failure: { error: unknown } | undefined;
    try {
      await queryClient.cancelQueries({ queryKey });
    } catch (error) {
      failure = { error }; // the privacy work below still has to happen
    }
    // Taken AFTER it: data written into the cache while the cancellation was pending must not survive.
    const affected = new Map<string, Query>();
    for (const q of [...loading, ...find()]) affected.set(q.queryHash, q);
    for (const q of affected.values()) {
      for (const listener of [...removalListeners]) listener(q.queryKey);
      queryClient.removeQueries({ queryKey: q.queryKey, exact: true });
    }
    const mutationsRemoved = discardMutations(queryClient, scoped ? workspaceId : undefined);
    // mounted observers re-key onto a fresh query, so the discarded data leaves the screen (see epoch.ts)
    if (affected.size > 0 || mutationsRemoved > 0)
      epochStoreFor(queryClient).bump(scoped ? workspaceId : undefined);
    if (reason === 'redaction' || reason === 'session_purge' || reason === 'vault_replaced') {
      drafts?.clear(scoped ? workspaceId : undefined);
    } else if (reason === 'credential_changed' || reason === 'authorization_changed') {
      drafts?.clear();
    } else if (reason === 'workspace_changed') {
      // without a workspace id every workspace is affected: clear all drafts
      drafts?.clear(workspaceId);
    }
    if (failure) throw failure.error;
  };
  return {
    discard,
    onRemoved(listener) {
      removalListeners.add(listener);
      return () => removalListeners.delete(listener);
    },
    async observeIdentity(identity) {
      const reason = detectVaultReplacement(last, identity);
      last = identity ?? last;
      if (reason) await discard(reason);
      return reason;
    },
  };
}

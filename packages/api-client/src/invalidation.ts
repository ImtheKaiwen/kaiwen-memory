import type { QueryClient } from '@tanstack/react-query';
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

export interface InvalidationController {
  /**
   * Cancels in-flight reads and removes cached data. `workspaceId` scopes redaction, session purge and
   * workspace change to one workspace; the other reasons always discard everything. Matching drafts are deleted
   * on redaction/purge/vault replacement and kept (but re-validated by their binding) otherwise.
   */
  discard(reason: DiscardReason, workspaceId?: string): Promise<void>;
  /** Feed the daemon-reported identity; discards everything when it changes. Returns the reason if it did. */
  observeIdentity(identity: VaultIdentityLike | undefined): Promise<DiscardReason | undefined>;
}

export function createInvalidationController(
  queryClient: QueryClient,
  drafts?: InMemoryDraftStore,
): InvalidationController {
  let last: VaultIdentityLike | undefined;
  const discard = async (reason: DiscardReason, workspaceId?: string): Promise<void> => {
    const scoped = !GLOBAL.has(reason) && workspaceId !== undefined;
    const queryKey = scoped ? queryKeys.workspace(workspaceId).all() : queryKeys.all();
    await queryClient.cancelQueries({ queryKey });
    queryClient.removeQueries({ queryKey });
    // pending/in-flight writes and their results are discarded with the data they came from
    queryClient.getMutationCache().clear();
    // mounted observers re-key onto a fresh query, so the discarded data leaves the screen (see epoch.ts)
    epochStoreFor(queryClient).bump(scoped ? workspaceId : undefined);
    if (reason === 'redaction' || reason === 'session_purge' || reason === 'vault_replaced') {
      drafts?.clear(scoped ? workspaceId : undefined);
    } else if (reason === 'credential_changed' || reason === 'authorization_changed') {
      drafts?.clear();
    } else if (reason === 'workspace_changed') {
      // without a workspace id every workspace is affected: clear all drafts
      drafts?.clear(workspaceId);
    }
  };
  return {
    discard,
    async observeIdentity(identity) {
      const reason = detectVaultReplacement(last, identity);
      last = identity ?? last;
      if (reason) await discard(reason);
      return reason;
    },
  };
}

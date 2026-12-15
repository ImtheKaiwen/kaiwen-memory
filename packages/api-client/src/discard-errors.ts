import type { QueryClient } from '@tanstack/react-query';
import type { DiscardReason, InvalidationController } from './invalidation';

/**
 * Daemon error codes (contracts/api-catalogue.json) that mean cached data may no longer be shown, and the discard
 * reason each one triggers. Vault identity changes arrive through `observeIdentity`, not through an error code.
 */
export const DISCARD_ERROR_CODES: Readonly<Record<string, DiscardReason>> = {
  AUTHORIZATION_CHANGED: 'authorization_changed',
  PRINCIPAL_REVOKED: 'authorization_changed',
  CONSENT_NOT_CURRENT: 'authorization_changed',
  UNAUTHENTICATED: 'credential_changed',
  MEMORY_REDACTED: 'redaction',
  REDACTION_PENDING: 'redaction',
  SESSION_PURGED: 'session_purge',
  CONVERSATION_PURGED: 'session_purge',
};

export function discardReasonForError(code: string | undefined): DiscardReason | undefined {
  return code !== undefined && Object.prototype.hasOwnProperty.call(DISCARD_ERROR_CODES, code)
    ? DISCARD_ERROR_CODES[code]
    : undefined;
}

function workspaceOfKey(key: readonly unknown[] | undefined): string | undefined {
  return key && key[0] === 'kaiwen' && key[1] === 'ws' && typeof key[2] === 'string'
    ? key[2]
    : undefined;
}

function codeOf(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }
  return undefined;
}

export interface AttachOptions {
  /** Minimum time between two discards for the same reason (breaks error -> discard -> refetch -> error loops). */
  cooldownMs?: number;
  now?: () => number;
}

/**
 * Watches the query and mutation caches and runs the mapped discard when a request fails with one of the codes
 * above. Redaction and purge discards are scoped to the workspace in the failing request's key when it has one.
 * Returns the unsubscribe function.
 */
export function attachErrorDiscard(
  queryClient: QueryClient,
  controller: InvalidationController,
  options: AttachOptions = {},
): () => void {
  const cooldown = options.cooldownMs ?? 2000;
  const now = options.now ?? Date.now;
  const lastByReason = new Map<DiscardReason, number>();

  const handle = (error: unknown, key: readonly unknown[] | undefined) => {
    const reason = discardReasonForError(codeOf(error));
    if (!reason) return;
    const t = now();
    const last = lastByReason.get(reason);
    if (last !== undefined && t - last < cooldown) return;
    lastByReason.set(reason, t);
    // run after the cache has finished notifying about this error
    queueMicrotask(() => void controller.discard(reason, workspaceOfKey(key)));
  };

  const offQueries = queryClient.getQueryCache().subscribe((event) => {
    if (event.type === 'updated' && event.action.type === 'error') {
      handle(event.action.error, event.query.queryKey);
    }
  });
  const offMutations = queryClient.getMutationCache().subscribe((event) => {
    if (event.type === 'updated' && event.action.type === 'error') {
      handle(event.action.error, event.mutation.options.mutationKey);
    }
  });
  return () => {
    offQueries();
    offMutations();
  };
}

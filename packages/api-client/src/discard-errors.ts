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

/** The logical query key: the key the caller wrote, without the discard epoch `useOperationQuery` appends. */
function logicalKey(key: readonly unknown[] | undefined): string {
  const last = key?.[key.length - 1];
  const base =
    key && typeof last === 'object' && last !== null && 'epoch' in last ? key.slice(0, -1) : key;
  return JSON.stringify(base ?? null);
}

function codeOf(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }
  return undefined;
}

/**
 * Watches the query and mutation caches and runs the mapped discard when a request fails with one of the codes
 * above. Redaction and purge discards are scoped to the workspace in the failing request's key when it has one.
 *
 * - A failing MUTATION always discards (a write never repeats by itself, so it cannot loop).
 * - A failing QUERY discards, except when that same logical query already caused this same discard and has not
 *   succeeded or left the cache since. Its refetch (triggered by the re-key) fails the same way; the failure is the
 *   same event, and discarding again would remove the fresh data of its healthy neighbours, forever.
 * - Any other query, reason or workspace failing is always a new event. There is no cooldown and nothing is
 *   suppressed over time. The memo is pruned when its query succeeds or is removed from the cache, so it cannot
 *   grow without bound.
 *
 * Returns the unsubscribe function.
 */
export function attachErrorDiscard(
  queryClient: QueryClient,
  controller: InvalidationController,
): () => void {
  // identical (reason, scope) reports within one tick are one event
  const pending = new Set<string>();
  // logical query key -> the (reason|scope) discards that query's failure already caused
  const handledFailures = new Map<string, Set<string>>();
  // >0 while a discard started here is running: its own cache removals must not forget the memo
  let discarding = 0;

  const schedule = (reason: DiscardReason, workspaceId: string | undefined) => {
    const id = `${reason}|${workspaceId ?? '*'}`;
    if (pending.has(id)) return;
    pending.add(id);
    // run after the cache has finished notifying about this error
    queueMicrotask(() => {
      pending.delete(id);
      discarding += 1;
      void controller.discard(reason, workspaceId).finally(() => {
        discarding -= 1;
      });
    });
  };

  const onQueryError = (error: unknown, key: readonly unknown[]) => {
    const reason = discardReasonForError(codeOf(error));
    if (!reason) return;
    const workspaceId = workspaceOfKey(key);
    const id = `${reason}|${workspaceId ?? '*'}`;
    const logical = logicalKey(key);
    const handled = handledFailures.get(logical) ?? new Set<string>();
    if (handled.has(id)) return; // the same failure of the same query: already discarded for it
    handled.add(id);
    handledFailures.set(logical, handled);
    schedule(reason, workspaceId);
  };

  const forget = (key: readonly unknown[]) => handledFailures.delete(logicalKey(key));

  const offQueries = queryClient.getQueryCache().subscribe((event) => {
    if (event.type === 'updated') {
      if (event.action.type === 'error') onQueryError(event.action.error, event.query.queryKey);
      else if (event.action.type === 'success') forget(event.query.queryKey);
    } else if (event.type === 'removed' && discarding === 0) {
      forget(event.query.queryKey);
    }
  });
  const offMutations = queryClient.getMutationCache().subscribe((event) => {
    if (event.type === 'updated' && event.action.type === 'error') {
      const reason = discardReasonForError(codeOf(event.action.error));
      if (reason) schedule(reason, workspaceOfKey(event.mutation.options.mutationKey));
    }
  });
  return () => {
    offQueries();
    offMutations();
    handledFailures.clear();
  };
}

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
 * Every report from a NEW (reason, scope, query) is acted on (there is no cooldown: a privacy discard is never suppressed for a scope that has not
 * been discarded). Repeated failures cannot loop because a discard keeps queries that only hold an error, so
 * their observers do not refetch. Returns the unsubscribe function.
 */
export function attachErrorDiscard(
  queryClient: QueryClient,
  controller: InvalidationController,
): () => void {
  // identical (reason, scope) reports within one tick are one event; nothing is ever suppressed over time
  const pending = new Set<string>();
  // (reason, scope, logical query) whose failure already caused a discard. The same query failing the same way
  // again after that discard (its refetch, triggered by the re-key) must not discard again: that would remove the
  // fresh data of its healthy neighbours and loop forever. Forgotten when that query later succeeds.
  const discardedFor = new Set<string>();

  const handle = (error: unknown, key: readonly unknown[] | undefined) => {
    const reason = discardReasonForError(codeOf(error));
    if (!reason) return;
    const workspaceId = workspaceOfKey(key);
    const id = `${reason}|${workspaceId ?? '*'}`;
    const memo = `${id}|${logicalKey(key)}`;
    if (discardedFor.has(memo)) return;
    discardedFor.add(memo);
    if (pending.has(id)) return;
    pending.add(id);
    // run after the cache has finished notifying about this error
    queueMicrotask(() => {
      pending.delete(id);
      void controller.discard(reason, workspaceId);
    });
  };

  const offQueries = queryClient.getQueryCache().subscribe((event) => {
    if (event.type !== 'updated') return;
    if (event.action.type === 'error') handle(event.action.error, event.query.queryKey);
    else if (event.action.type === 'success') {
      const logical = `|${logicalKey(event.query.queryKey)}`;
      for (const m of [...discardedFor]) if (m.endsWith(logical)) discardedFor.delete(m);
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

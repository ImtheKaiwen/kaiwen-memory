import type { QueryClient } from '@tanstack/react-query';
import { epochStoreFor } from './epoch';
import { discardScope, type DiscardReason, type InvalidationController } from './invalidation';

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

/** The discard epoch `useOperationQuery` appends to its keys (`{ epoch }`), or undefined for any other key. */
function epochOfKey(key: readonly unknown[] | undefined): string | undefined {
  const last = key?.[key.length - 1];
  if (typeof last === 'object' && last !== null && 'epoch' in last) {
    const epoch = (last as { epoch?: unknown }).epoch;
    return typeof epoch === 'string' ? epoch : undefined;
  }
  return undefined;
}

/** The logical query key: the key the caller wrote, without the discard epoch `useOperationQuery` appends. */
function logicalKey(key: readonly unknown[] | undefined): string {
  const base = key && epochOfKey(key) !== undefined ? key.slice(0, -1) : key;
  return JSON.stringify(base ?? null);
}

function codeOf(error: unknown): string | undefined {
  if (typeof error === 'object' && error !== null && 'code' in error) {
    const code = (error as { code?: unknown }).code;
    return typeof code === 'string' ? code : undefined;
  }
  return undefined;
}

/** Upper bound of the memo; the oldest entry is dropped first. */
export const MAX_DISCARD_MEMO_ENTRIES = 256;

interface MemoEntry {
  /** `reason|workspace` of the discard that the query's failure caused or was covered by. */
  readonly id: string;
  /** Workspace of the query (the epoch of a query is the epoch of its workspace). */
  readonly workspaceId: string | undefined;
  /** Epoch (`EpochStore.snapshot`) the discard produced; only a failure of a query KEYED with it is suppressed. */
  epoch: string;
}

interface InFlight {
  /** True once the discard bumped the epoch: later reports are new events, not part of this discard. */
  bumped: boolean;
  /** The epoch scope this discard bumps (a workspace id, or undefined for everything). */
  readonly scope: string | undefined;
  /**
   * Logical queries this discard answers for: the one that failed, and every query it removed or cancelled. Only
   * queries with a mounted observer qualify (an unobserved query is not re-keyed and does not refetch by itself,
   * so no automatic echo of it can arrive; a pending entry for it would swallow an unrelated later failure).
   * `key` is set for the trigger, whose observers are counted when the epoch bumps (it may still be in the cache).
   */
  readonly covered: Map<string, { workspaceId: string | undefined; key?: readonly unknown[] }>;
}

/**
 * Watches the query and mutation caches and runs the mapped discard when a request fails with one of the codes
 * above. Redaction and purge discards are scoped to the workspace in the failing request's key when it has one.
 *
 * - A failing MUTATION always discards (a write never repeats by itself, so it cannot loop).
 * - A failing QUERY discards, except for ONE kind of echo. A discard that actually bumped the epoch re-keys the
 *   mounted observers and they refetch automatically (privacy failures are never auto-retried and there is no
 *   focus refetch). For each query that discard covered (the one that failed, and every one it removed or
 *   cancelled) the memo records the epoch the bump PRODUCED. The first failure of such a query keyed with that
 *   epoch, with the same reason and workspace, is that automatic refetch: it is suppressed and the entry is
 *   CONSUMED. Every other failure is a new event: a later failure of the same query at the same epoch (manual
 *   retry, remount, refetch), another query, reason or workspace, and any failure after a discard that bumped
 *   nothing (such a discard records nothing, so it creates no echo). Each further discard is therefore driven by
 *   an explicit request, never by the previous discard: no storm.
 *   Residual limitation: data that is not refetched stays visible until a discard or a refetch reaches it; how
 *   quickly a redaction reaches a UI that does not happen to request something is the privacy-freshness
 *   requirement (change notification or revalidation) that must be accepted before real daemon connectivity.
 * - A failure of a query keyed with an epoch that is no longer current was started before the latest bump: its
 *   observer was already re-keyed, so it is ignored.
 * - Discards of the same reason and workspace are coalesced until the one in flight has bumped the epoch.
 * - Pending memo entries advance with every bump this attacher causes, is cleared by any other bump (an application-level
 *   discard), forgets an entry only when the current-epoch query succeeds or is removed (never for a removal by
 *   the running discard, nor for the garbage collection of a superseded key), and is size-capped.
 *   Nothing is suppressed over time.
 *
 * Returns the unsubscribe function.
 */
export function attachErrorDiscard(
  queryClient: QueryClient,
  controller: InvalidationController,
): () => void {
  const store = epochStoreFor(queryClient);
  // logical query key -> what its failure (or the discard that covered it) recorded
  const memo = new Map<string, MemoEntry>();
  // reason|workspace -> the latest discard started here and not yet finished
  const inFlight = new Map<string, InFlight>();

  const remember = (logical: string, entry: MemoEntry) => {
    memo.delete(logical); // re-insert: the newest entries survive the cap
    memo.set(logical, entry);
    while (memo.size > MAX_DISCARD_MEMO_ENTRIES) {
      const oldest = memo.keys().next();
      if (oldest.done) break;
      memo.delete(oldest.value);
    }
  };

  const isObserved = (key: readonly unknown[]) =>
    (queryClient.getQueryCache().find({ queryKey: key, exact: true })?.getObserversCount() ?? 0) >
    0;

  /** Records the epoch the covered queries now have. Called only when a bump produced that epoch. */
  const record = (id: string, flight: InFlight) => {
    for (const [logical, c] of flight.covered) {
      if (c.key && !isObserved(c.key)) continue;
      remember(logical, { id, workspaceId: c.workspaceId, epoch: store.snapshot(c.workspaceId) });
    }
  };

  const schedule = (
    reason: DiscardReason,
    workspaceId: string | undefined,
    trigger?: { logical: string; workspaceId: string | undefined; key: readonly unknown[] },
  ) => {
    const id = `${reason}|${workspaceId ?? '*'}`;
    const running = inFlight.get(id);
    if (running && !running.bumped) {
      // identical report while its discard has not bumped yet: one event
      if (trigger)
        running.covered.set(trigger.logical, {
          workspaceId: trigger.workspaceId,
          key: trigger.key,
        });
      return;
    }
    const flight: InFlight = {
      bumped: false,
      scope: discardScope(reason, workspaceId),
      covered: new Map(),
    };
    if (trigger)
      flight.covered.set(trigger.logical, { workspaceId: trigger.workspaceId, key: trigger.key });
    inFlight.set(id, flight);
    // run after the cache has finished notifying about this error
    queueMicrotask(() => {
      void controller
        .discard(reason, workspaceId)
        .catch(() => undefined) // a failed discard must not become an unhandled rejection
        .finally(() => {
          if (inFlight.get(id) === flight) inFlight.delete(id);
        });
    });
  };

  const onQueryError = (error: unknown, key: readonly unknown[]) => {
    const reason = discardReasonForError(codeOf(error));
    if (!reason) return;
    const workspaceId = workspaceOfKey(key);
    const keyEpoch = epochOfKey(key);
    const current = store.snapshot(workspaceId);
    // started before the latest bump: the observer was re-keyed and this answer is about discarded state
    if (keyEpoch !== undefined && keyEpoch !== current) return;
    const id = `${reason}|${workspaceId ?? '*'}`;
    const logical = logicalKey(key);
    const entry = memo.get(logical);
    if (entry && entry.id === id && entry.epoch === current) {
      // the FIRST failure of a query keyed with the epoch a bump produced: the automatic re-keyed refetch
      memo.delete(logical); // consumed: any later failure at this epoch (retry, remount, refetch) is new
      return;
    }
    // a new event. Nothing is remembered here: only a discard that really bumps the epoch makes echoes possible.
    schedule(reason, workspaceId, { logical, workspaceId, key });
  };

  const forget = (key: readonly unknown[]) => {
    const logical = logicalKey(key);
    const entry = memo.get(logical);
    if (!entry) return;
    // only the success or removal of the CURRENT-epoch query forgets; an old-epoch query going away (garbage
    // collection of a superseded key) says nothing about the live one
    const keyEpoch = epochOfKey(key);
    if (keyEpoch === undefined || keyEpoch === entry.epoch) memo.delete(logical);
  };

  // removals a discard is about to make (announced by the controller just before them)
  const ownRemovals = new Set<string>();
  const offRemoved = controller.onRemoved((key) => {
    ownRemovals.add(JSON.stringify(key));
    if (!isObserved(key)) return;
    const ws = workspaceOfKey(key);
    for (const flight of inFlight.values())
      if (flight.scope === undefined || flight.scope === ws)
        flight.covered.set(logicalKey(key), { workspaceId: ws });
  });
  const offEpoch = store.subscribe((bumpedWorkspaceId) => {
    // only a discard of exactly the bumped scope made this bump; a concurrent one of another scope did not
    const causes = [...inFlight].filter(([, f]) => !f.bumped && f.scope === bumpedWorkspaceId);
    if (causes.length === 0) {
      memo.clear(); // a bump this attacher did not cause: what it remembers is about a vanished state
      return;
    }
    for (const entry of memo.values()) entry.epoch = store.snapshot(entry.workspaceId);
    for (const [id, flight] of causes) {
      flight.bumped = true;
      record(id, flight);
    }
  });

  const offQueries = queryClient.getQueryCache().subscribe((event) => {
    if (event.type === 'updated') {
      if (event.action.type === 'error') onQueryError(event.action.error, event.query.queryKey);
      else if (event.action.type === 'success') forget(event.query.queryKey);
    } else if (event.type === 'removed') {
      // a removal made by a discard is not an end of the query's life: its memo stays (and advances with the bump)
      if (!ownRemovals.delete(JSON.stringify(event.query.queryKey))) forget(event.query.queryKey);
    }
  });
  const offMutations = queryClient.getMutationCache().subscribe((event) => {
    if (event.type === 'updated' && event.action.type === 'error') {
      const reason = discardReasonForError(codeOf(event.action.error));
      if (reason) schedule(reason, workspaceOfKey(event.mutation.options.mutationKey));
    }
  });
  return () => {
    offEpoch();
    offRemoved();
    ownRemovals.clear();
    offQueries();
    offMutations();
    memo.clear();
    inFlight.clear();
  };
}

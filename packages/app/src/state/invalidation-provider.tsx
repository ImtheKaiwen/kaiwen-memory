import {
  InMemoryDraftStore,
  attachErrorDiscard,
  createInvalidationController,
  type InvalidationController,
} from '@kaiwen-technologies/api-client';
import { useQueryClient } from '@tanstack/react-query';
import * as React from 'react';
import { usePlatform } from './platform';

interface InvalidationValue {
  controller: InvalidationController;
  /** In-memory drafts (never persisted). */
  drafts: InMemoryDraftStore;
}

const InvalidationContext = React.createContext<InvalidationValue | null>(null);

/**
 * Wires the cache-discard controller to the daemon connection: a changed vault, lineage or instance id
 * discards every cached query and draft. Authorization, credential, workspace, redaction and purge events call
 * `controller.discard(...)` from the code that learns about them.
 */
export function InvalidationProvider({ children }: { children: React.ReactNode }) {
  const queryClient = useQueryClient();
  const platform = usePlatform();
  const value = React.useMemo<InvalidationValue>(() => {
    const drafts = new InMemoryDraftStore();
    return { drafts, controller: createInvalidationController(queryClient, drafts) };
  }, [queryClient]);

  // daemon error codes that mean "stop showing this" (redaction, purge, revoked access, ...) discard caches
  React.useEffect(() => attachErrorDiscard(queryClient, value.controller), [queryClient, value]);

  React.useEffect(() => {
    const observe = (c: Awaited<ReturnType<typeof platform.getConnection>>) => {
      if (c.state === 'connected') void value.controller.observeIdentity(c.identity);
    };
    let active = true;
    void platform.getConnection().then((c) => active && observe(c));
    const off = platform.subscribeConnection(observe);
    return () => {
      active = false;
      off();
    };
  }, [platform, value]);

  return <InvalidationContext.Provider value={value}>{children}</InvalidationContext.Provider>;
}

export function useInvalidation(): InvalidationValue {
  const v = React.useContext(InvalidationContext);
  if (!v) throw new Error('useInvalidation must be used inside <InvalidationProvider>');
  return v;
}

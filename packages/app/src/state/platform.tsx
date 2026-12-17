import type { DaemonConnection, PlatformAdapter } from '@kaiwen-technologies/platform';
import * as React from 'react';

const PlatformContext = React.createContext<PlatformAdapter | null>(null);

export function PlatformProvider({
  adapter,
  children,
}: {
  adapter: PlatformAdapter;
  children: React.ReactNode;
}) {
  return <PlatformContext.Provider value={adapter}>{children}</PlatformContext.Provider>;
}

export function usePlatform(): PlatformAdapter {
  const adapter = React.useContext(PlatformContext);
  if (!adapter) throw new Error('usePlatform must be used inside <PlatformProvider>');
  return adapter;
}

/** Live daemon connection state (starts as "connecting" until the adapter answers). */
export function useDaemonConnection(): DaemonConnection {
  const adapter = usePlatform();
  const [connection, setConnection] = React.useState<DaemonConnection>({ state: 'connecting' });
  React.useEffect(() => {
    let active = true;
    void adapter.getConnection().then((c) => {
      if (active) setConnection(c);
    });
    const off = adapter.subscribeConnection((c) => {
      if (active) setConnection(c);
    });
    return () => {
      active = false;
      off();
    };
  }, [adapter]);
  return connection;
}

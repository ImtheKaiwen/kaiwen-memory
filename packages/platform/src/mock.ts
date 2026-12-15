// the contract version is read from the bundled generated catalogue, never typed by hand
import { versions as catalogueVersions } from '../../../contracts/api-catalogue.json';
import type {
  DaemonConnection,
  FileFilter,
  OperationCall,
  OperationResult,
  PickedFile,
  PlatformAdapter,
  ThemeMode,
} from './types';

export type MockHandler = (call: OperationCall) => OperationResult | Promise<OperationResult>;

export interface MockPlatformOptions {
  connection?: DaemonConnection;
  systemTheme?: ThemeMode;
  systemLocale?: string;
  /** Handlers by operation id. A call with no handler answers NOT_FOUND. */
  handlers?: Record<string, MockHandler>;
  /** File returned by openFile (null = the user cancels). */
  pickedFile?: PickedFile | null;
}

export const SYNTHETIC_IDENTITY = {
  vaultId: 'synthetic-vault-1',
  lineageId: 'synthetic-lineage-1',
  instanceId: 'synthetic-instance-1',
} as const;

/** The contract version of the bundled catalogue (what this build expects; not reported by the daemon). */
export const EXPECTED_CONTRACT_VERSION: string = catalogueVersions.contract.value;

export const SYNTHETIC_CONNECTION: DaemonConnection = {
  state: 'connected',
  apiVersion: 'v1',
  expectedContractVersion: EXPECTED_CONTRACT_VERSION,
  identity: SYNTHETIC_IDENTITY,
};

/** Test double and browser stand-in: synthetic data only, no network, no credential, no storage. */
export class MockPlatformAdapter implements PlatformAdapter {
  readonly kind = 'mock' as const;
  readonly calls: OperationCall[] = [];
  readonly openedLinks: string[] = [];
  readonly savedFiles: { suggestedName: string; text: string }[] = [];
  clipboardText = '';

  private connection: DaemonConnection;
  private theme: ThemeMode;
  private readonly locale: string;
  private readonly handlers: Record<string, MockHandler>;
  private readonly pickedFile: PickedFile | null;
  private readonly connectionListeners = new Set<(c: DaemonConnection) => void>();
  private readonly themeListeners = new Set<(t: ThemeMode) => void>();

  constructor(options: MockPlatformOptions = {}) {
    this.connection = options.connection ?? SYNTHETIC_CONNECTION;
    this.theme = options.systemTheme ?? 'light';
    this.locale = options.systemLocale ?? 'en';
    this.handlers = options.handlers ?? {};
    this.pickedFile = options.pickedFile ?? null;
  }

  readonly clipboard = {
    writeText: (text: string): Promise<void> => {
      this.clipboardText = text;
      return Promise.resolve();
    },
  };

  getConnection(): Promise<DaemonConnection> {
    return Promise.resolve(this.connection);
  }

  subscribeConnection(listener: (connection: DaemonConnection) => void): () => void {
    this.connectionListeners.add(listener);
    return () => this.connectionListeners.delete(listener);
  }

  /** Test control: change the connection state and notify subscribers. */
  setConnection(connection: DaemonConnection): void {
    this.connection = connection;
    for (const l of [...this.connectionListeners]) l(connection);
  }

  async call<T = unknown>(call: OperationCall): Promise<OperationResult<T>> {
    this.calls.push(call);
    if (call.signal?.aborted) {
      return {
        ok: false,
        status: 0,
        error: { code: 'ABORTED', message: 'The request was cancelled.' },
      };
    }
    if (this.connection.state !== 'connected') {
      return {
        ok: false,
        status: 503,
        error: { code: 'DAEMON_UNAVAILABLE', message: 'The daemon is not reachable.' },
      };
    }
    const handler = this.handlers[call.operationId];
    if (!handler) {
      return {
        ok: false,
        status: 404,
        error: { code: 'NOT_FOUND', message: `No synthetic handler for ${call.operationId}.` },
      };
    }
    return (await handler(call)) as OperationResult<T>;
  }

  openFile(options?: { readonly filters?: readonly FileFilter[] }): Promise<PickedFile | null> {
    void options;
    return Promise.resolve(this.pickedFile);
  }

  saveFile(options: { readonly suggestedName: string; readonly text: string }): Promise<boolean> {
    this.savedFiles.push({ ...options });
    return Promise.resolve(true);
  }

  openExternal(url: string): Promise<void> {
    let parsed: URL;
    try {
      parsed = new URL(url);
    } catch {
      return Promise.reject(new Error('Invalid URL.'));
    }
    if (parsed.protocol !== 'https:' && parsed.protocol !== 'http:') {
      return Promise.reject(new Error('Only http(s) links can be opened.'));
    }
    this.openedLinks.push(parsed.href);
    return Promise.resolve();
  }

  getSystemTheme(): ThemeMode {
    return this.theme;
  }

  subscribeSystemTheme(listener: (theme: ThemeMode) => void): () => void {
    this.themeListeners.add(listener);
    return () => this.themeListeners.delete(listener);
  }

  /** Test control: simulate the operating system switching its theme. */
  setSystemTheme(theme: ThemeMode): void {
    this.theme = theme;
    for (const l of [...this.themeListeners]) l(theme);
  }

  getSystemLocale(): string {
    return this.locale;
  }
}

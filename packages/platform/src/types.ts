/**
 * The platform-adapter interface (WP-06F, M6 plan section 6.2).
 *
 * Narrow and capability-oriented. Feature code depends on this interface only; implementations live in the
 * applications (Desktop: native commands, Local Web: a same-origin session, both are NOT part of this work
 * package and need ADR-0055 to be accepted). In this package there is exactly one implementation: the
 * synthetic MockPlatformAdapter. Nothing here performs a network request, holds a credential or reads a cookie.
 */

/** Identity of the vault the daemon reports. A change of any field means a different vault. */
export interface VaultIdentity {
  readonly vaultId: string;
  readonly lineageId: string;
  readonly instanceId: string;
}

export type DaemonUnavailableReason = 'not_running' | 'incompatible' | 'unauthorized' | 'unknown';

/** Daemon unavailable is a state of its own: it is never rendered as an empty vault. */
export type DaemonConnection =
  | { readonly state: 'connecting' }
  | {
      readonly state: 'connected';
      readonly apiVersion: string;
      /**
       * The contract version this application was BUILT against (a build-time constant of the bundled contract).
       * The daemon's health answer reports only `api_version` and its own `version`: it does not report a contract
       * version, so this value is never evidence of what the daemon implements and must not be shown as verified.
       */
      readonly expectedContractVersion: string;
      readonly identity: VaultIdentity;
    }
  | { readonly state: 'unavailable'; readonly reason: DaemonUnavailableReason };

/** One typed operation call; `operationId` names an operation of contracts/api-catalogue.json. */
export interface OperationCall {
  readonly operationId: string;
  readonly path?: Readonly<Record<string, string>>;
  readonly query?: Readonly<Record<string, string | number | boolean | undefined>>;
  readonly body?: unknown;
  /** Cancels a read when the component that wanted it goes away. A cancelled write has an unknown outcome. */
  readonly signal?: AbortSignal;
}

/** The generic error shape of the API (`error_shape` in the catalogue). */
export interface OperationError {
  readonly code: string;
  readonly message: string;
  readonly field?: string;
  readonly expectedRevision?: number;
  readonly currentRevision?: number;
}

export type OperationResult<T = unknown> =
  | { readonly ok: true; readonly status: number; readonly data: T }
  | { readonly ok: false; readonly status: number; readonly error: OperationError };

export interface FileFilter {
  readonly name: string;
  readonly extensions: readonly string[];
}

export interface PickedFile {
  readonly name: string;
  readonly text: string;
}

export type ThemeMode = 'light' | 'dark';

export interface PlatformAdapter {
  readonly kind: 'mock' | 'browser' | 'desktop';

  /** Daemon status and connection. */
  getConnection(): Promise<DaemonConnection>;
  subscribeConnection(listener: (connection: DaemonConnection) => void): () => void;

  /** The single way to reach the daemon. Never throws for API errors (they are `ok: false`). */
  call<T = unknown>(call: OperationCall): Promise<OperationResult<T>>;

  /** File dialogs (user-chosen files only). Resolves null when the user cancels. */
  openFile(options?: { readonly filters?: readonly FileFilter[] }): Promise<PickedFile | null>;
  saveFile(options: { readonly suggestedName: string; readonly text: string }): Promise<boolean>;

  /** Opens an external link; only http(s) URLs are accepted. */
  openExternal(url: string): Promise<void>;

  clipboard: { writeText(text: string): Promise<void> };

  /** Operating-system theme and locale. */
  getSystemTheme(): ThemeMode;
  subscribeSystemTheme(listener: (theme: ThemeMode) => void): () => void;
  getSystemLocale(): string;
}

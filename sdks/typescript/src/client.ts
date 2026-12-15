import { readFile } from 'node:fs/promises';
import { inspect } from 'node:util';
import { HttpCore, SDK_NAME, SDK_VERSION, SUPPORTED_API, type CallOptions, type CoreOptions } from './core.js';
import { ConfigurationError, IncompatibleDaemonError } from './errors.js';
import { AdminApi } from './resources/admin.js';
import { CheckpointsApi } from './resources/checkpoints.js';
import { CommitsApi } from './resources/commits.js';
import { ConsentApi } from './resources/consent.js';
import { ContextApi } from './resources/context.js';
import { EvidenceApi } from './resources/evidence.js';
import { MemoriesApi } from './resources/memories.js';
import { OperationsApi } from './resources/operations.js';
import { RedactionsApi } from './resources/redactions.js';
import { RelationsApi } from './resources/relations.js';
import { SearchApi } from './resources/search.js';
import { SessionsApi } from './resources/sessions.js';
import { ProjectsApi, WorkspacesApi } from './resources/workspaces.js';
import type { Health, Principal } from './types.js';

export type KaiwenMemoryOptions = CoreOptions;

/**
 * Client of one local Kaiwen Memory daemon (Node.js only).
 *
 * The credential is explicit: `token` or `tokenProvider`; the SDK never scans for one. It is never part of
 * `toString`, `JSON.stringify`, `util.inspect` or an error message.
 */
export class KaiwenMemory {
  readonly #core: HttpCore;
  readonly workspaces: WorkspacesApi;
  readonly projects: ProjectsApi;
  readonly memories: MemoriesApi;
  readonly search: SearchApi;
  readonly evidence: EvidenceApi;
  readonly relations: RelationsApi;
  readonly commits: CommitsApi;
  readonly sessions: SessionsApi;
  readonly checkpoints: CheckpointsApi;
  readonly context: ContextApi;
  readonly consent: ConsentApi;
  readonly operations: OperationsApi;
  readonly redactions: RedactionsApi;
  /** Isolated administrator surface. */
  readonly admin: AdminApi;

  constructor(options: KaiwenMemoryOptions) {
    if (options === null || typeof options !== 'object' || typeof options.baseUrl !== 'string') {
      throw new ConfigurationError('baseUrl is required, for example "http://127.0.0.1:7878"');
    }
    const core = new HttpCore(options);
    this.#core = core;
    this.workspaces = new WorkspacesApi(core);
    this.projects = new ProjectsApi(core);
    this.memories = new MemoriesApi(core);
    this.search = new SearchApi(core);
    this.evidence = new EvidenceApi(core);
    this.relations = new RelationsApi(core);
    this.commits = new CommitsApi(core);
    this.sessions = new SessionsApi(core);
    this.checkpoints = new CheckpointsApi(core);
    this.context = new ContextApi(core);
    this.consent = new ConsentApi(core);
    this.operations = new OperationsApi(core);
    this.redactions = new RedactionsApi(core);
    this.admin = new AdminApi(core);
  }

  get baseUrl(): string {
    return this.#core.baseUrl;
  }

  /**
   * Unauthenticated liveness and compatibility check. Throws `IncompatibleDaemonError` unless
   * `api_version` is `"v1"`. The daemon does not report its contract version over HTTP.
   */
  async health(options?: CallOptions): Promise<Health> {
    const h = await this.#core.call<Health>('health', {}, options);
    if (h.api_version !== SUPPORTED_API) throw new IncompatibleDaemonError(SUPPORTED_API, h.api_version);
    return h;
  }

  /** The calling principal. */
  me(options?: CallOptions): Promise<Principal> {
    return this.#core.call<Principal>('me', {}, options);
  }

  toString(): string {
    return `KaiwenMemory(${this.#core.baseUrl})`;
  }
  toJSON(): { baseUrl: string; sdk: string } {
    return { baseUrl: this.#core.baseUrl, sdk: `${SDK_NAME}/${SDK_VERSION}` };
  }
  [inspect.custom](): string {
    return `KaiwenMemory { baseUrl: '${this.#core.baseUrl}', credential: ${this.#core.hasCredential ? '[REDACTED]' : 'none'} }`;
  }
}

/** A `tokenProvider` that reads the token file written by `kaiwen-memory init` on every request (so a rotated token is picked up). */
export function tokenFromFile(path: string): () => Promise<string> {
  return async () => (await readFile(path, 'utf8')).trim();
}

/** A `tokenProvider` reading an environment variable (default `KAIWEN_MEMORY_TOKEN`) on every request. */
export function tokenFromEnv(name = 'KAIWEN_MEMORY_TOKEN'): () => string {
  return () => {
    const v = process.env[name];
    if (v === undefined || v === '') throw new ConfigurationError(`environment variable ${name} is not set`);
    return v.trim();
  };
}

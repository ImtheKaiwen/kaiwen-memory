import type {
  CreateMemoryBody,
  KaiwenOperation,
  Memory,
  MemoryHistory,
  MemoryPage,
  MemoryWriteResult,
  UpdateMemoryChanges,
} from '../types.js';
import { ConfigurationError } from '../errors.js';
import { Resource, paginate, requireId, requireRevision, type CallOptions, type PageOptions } from './base.js';

export interface WriteOptions extends CallOptions {
  /** Agent integrations: the consent-checked operation identity, sent as the `Kaiwen-Operation` header. */
  operation?: KaiwenOperation;
}

export interface ListMemoriesParams {
  project_id?: string;
  status?: string;
  validity?: string;
  limit?: number;
  cursor?: string;
}

function headersOf(o: WriteOptions | undefined): Record<string, string> | undefined {
  if (!o?.operation) return undefined;
  if (typeof o.operation.id !== 'string' || o.operation.id === '') throw new ConfigurationError('operation.id must be a non-empty string');
  // JSON text with every non-ASCII character \u-escaped: still the same JSON, and a valid HTTP header value
  const json = JSON.stringify(o.operation).replace(/[\u007f-\uffff]/g, (c) => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0'));
  return { 'Kaiwen-Operation': json };
}

/**
 * With a logical operation the daemon derives the idempotency identity from the operation id (`mcpop-<id>`) and
 * refuses any other `Idempotency-Key`; every attempt of that operation therefore carries exactly this key.
 */
function callOptions(o: WriteOptions | undefined): CallOptions | undefined {
  if (!o?.operation) return o;
  const key = `mcpop-${o.operation.id}`;
  if (o.idempotencyKey !== undefined) {
    if (o.idempotencyKey !== key) throw new ConfigurationError(`with an operation the idempotency key must be exactly ${JSON.stringify(key)} (the daemon refuses any other); omit idempotencyKey`);
    return o;
  }
  return { ...o, idempotencyKey: key };
}

/**
 * Memories. Every change is a commit; every revision-guarded call takes the revision it is based on as a
 * mandatory argument and a stale one raises `ConflictError` (never an automatic overwrite).
 * Writes carry an `Idempotency-Key` (generated per logical call unless you pass one) and are retried
 * automatically only with that same key.
 */
export class MemoriesApi extends Resource {
  /** One page. Use `iterate` to walk further pages. `limit` is 1 to 200. */
  async list(workspaceId: string, params: ListMemoriesParams = {}, options?: CallOptions): Promise<MemoryPage> {
    return this.core.call(
      'list_memories',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, query: { ...params } },
      options,
    );
  }

  /** Async iterator over `next_cursor`; `maxItems` is mandatory. */
  iterate(workspaceId: string, params: Omit<ListMemoriesParams, 'cursor'>, options: PageOptions): AsyncGenerator<Memory, void, undefined> {
    return paginate<Memory>(
      (limit, cursor) => this.list(workspaceId, { ...params, ...(limit !== undefined ? { limit } : {}), ...(cursor !== undefined ? { cursor } : {}) }, options),
      params.limit,
      options,
    );
  }

  async get(workspaceId: string, memoryId: string, options?: CallOptions): Promise<Memory> {
    return this.core.call(
      'get_memory',
      { path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) } },
      options,
    );
  }

  async create(workspaceId: string, body: CreateMemoryBody, options?: WriteOptions): Promise<MemoryWriteResult> {
    const headers = headersOf(options);
    return this.core.call(
      'create_memory',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, body, ...(headers ? { headers } : {}) },
      callOptions(options),
    );
  }

  /** `expectedRevision` is the revision your change is based on; it is mandatory. */
  async update(
    workspaceId: string,
    memoryId: string,
    expectedRevision: number,
    changes: UpdateMemoryChanges,
    options?: WriteOptions,
  ): Promise<MemoryWriteResult> {
    const headers = headersOf(options);
    return this.core.call(
      'update_memory',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        body: { ...changes, expected_revision: requireRevision('expectedRevision', expectedRevision) },
        ...(headers ? { headers } : {}),
      },
      callOptions(options),
    );
  }

  /** Archives (a new revision; history stays). The logical-operation header is accepted by `create` and `update` only. */
  async archive(
    workspaceId: string,
    memoryId: string,
    expectedRevision: number,
    extra: { message?: string; impact_token?: string } = {},
    options?: CallOptions,
  ): Promise<MemoryWriteResult> {
    return this.core.call(
      'archive_memory',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        body: { ...extra, expected_revision: requireRevision('expectedRevision', expectedRevision) },
      },
      options,
    );
  }

  /** Restores the content of `toRevision` as a NEW revision. */
  async revert(
    workspaceId: string,
    memoryId: string,
    expectedRevision: number,
    toRevision: number,
    extra: { confirm?: boolean; message?: string; impact_token?: string } = {},
    options?: CallOptions,
  ): Promise<MemoryWriteResult> {
    return this.core.call(
      'revert_memory',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        body: {
          ...extra,
          to_revision: requireRevision('toRevision', toRevision),
          expected_revision: requireRevision('expectedRevision', expectedRevision),
        },
      },
      options,
    );
  }

  /** Revision history. Content is included only with `include_content: true`. */
  async history(workspaceId: string, memoryId: string, params: { include_content?: boolean } = {}, options?: CallOptions): Promise<MemoryHistory> {
    return this.core.call(
      'memory_history',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        query: { ...params },
      },
      options,
    );
  }
}

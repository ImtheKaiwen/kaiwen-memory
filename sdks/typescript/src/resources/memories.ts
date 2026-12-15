import type {
  CreateMemoryBody,
  KaiwenOperation,
  Memory,
  MemoryHistory,
  MemoryPage,
  MemoryWriteResult,
  UpdateMemoryChanges,
} from '../types.js';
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
  return o?.operation ? { 'Kaiwen-Operation': JSON.stringify(o.operation) } : undefined;
}

/**
 * Memories. Every change is a commit; every revision-guarded call takes the revision it is based on as a
 * mandatory argument and a stale one raises `ConflictError` (never an automatic overwrite).
 * Writes carry an `Idempotency-Key` (generated per logical call unless you pass one) and are retried
 * automatically only with that same key.
 */
export class MemoriesApi extends Resource {
  /** One page. Use `iterate` to walk further pages. `limit` is 1 to 200. */
  list(workspaceId: string, params: ListMemoriesParams = {}, options?: CallOptions): Promise<MemoryPage> {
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

  get(workspaceId: string, memoryId: string, options?: CallOptions): Promise<Memory> {
    return this.core.call(
      'get_memory',
      { path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) } },
      options,
    );
  }

  create(workspaceId: string, body: CreateMemoryBody, options?: WriteOptions): Promise<MemoryWriteResult> {
    const headers = headersOf(options);
    return this.core.call(
      'create_memory',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, body, ...(headers ? { headers } : {}) },
      options,
    );
  }

  /** `expectedRevision` is the revision your change is based on; it is mandatory. */
  update(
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
      options,
    );
  }

  /** Archives (a new revision; history stays). */
  archive(
    workspaceId: string,
    memoryId: string,
    expectedRevision: number,
    extra: { message?: string; impact_token?: string } = {},
    options?: WriteOptions,
  ): Promise<MemoryWriteResult> {
    const headers = headersOf(options);
    return this.core.call(
      'archive_memory',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        body: { ...extra, expected_revision: requireRevision('expectedRevision', expectedRevision) },
        ...(headers ? { headers } : {}),
      },
      options,
    );
  }

  /** Restores the content of `toRevision` as a NEW revision. */
  revert(
    workspaceId: string,
    memoryId: string,
    expectedRevision: number,
    toRevision: number,
    extra: { confirm?: boolean; message?: string; impact_token?: string } = {},
    options?: WriteOptions,
  ): Promise<MemoryWriteResult> {
    const headers = headersOf(options);
    return this.core.call(
      'revert_memory',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) },
        body: {
          ...extra,
          to_revision: requireRevision('toRevision', toRevision),
          expected_revision: requireRevision('expectedRevision', expectedRevision),
        },
        ...(headers ? { headers } : {}),
      },
      options,
    );
  }

  /** Revision history. Content is included only with `include_content: true`. */
  history(workspaceId: string, memoryId: string, params: { include_content?: boolean } = {}, options?: CallOptions): Promise<MemoryHistory> {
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

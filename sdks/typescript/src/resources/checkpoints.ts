import type { Checkpoint, CheckpointCreated, CheckpointStatus, CreateCheckpointBody } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/**
 * Session checkpoints. `create` has no idempotency slice yet (catalogue retry `never`): it is not retried, and a
 * timeout or lost response raises `UnknownOutcomeError`; list the checkpoints before repeating it.
 */
export class CheckpointsApi extends Resource {
  async create(workspaceId: string, body: CreateCheckpointBody, options?: CallOptions): Promise<CheckpointCreated> {
    return this.core.call('create_checkpoint', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  async list(
    workspaceId: string,
    params: { session_id?: string; project_id?: string; limit?: number; resumable?: boolean } = {},
    options?: CallOptions,
  ): Promise<Checkpoint[]> {
    const r = await this.core.call<{ items: Checkpoint[] }>(
      'list_checkpoints',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, query: { ...params } },
      options,
    );
    return r.items;
  }

  async get(workspaceId: string, checkpointId: string, options?: CallOptions): Promise<CheckpointStatus> {
    return this.core.call(
      'get_checkpoint',
      { path: { workspace_id: requireId('workspaceId', workspaceId), checkpoint_id: requireId('checkpointId', checkpointId) } },
      options,
    );
  }
}

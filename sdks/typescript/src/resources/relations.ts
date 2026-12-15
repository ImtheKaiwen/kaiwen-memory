import type { RelationBody, RelationList, RelationWriteResult } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Typed relations between memories. Removal is a versioned commit (the relation stays visible with `include_removed`). */
export class RelationsApi extends Resource {
  async list(workspaceId: string, params: { memory_id?: string; include_removed?: boolean } = {}, options?: CallOptions): Promise<RelationList> {
    return this.core.call('list_relations', { path: { workspace_id: requireId('workspaceId', workspaceId) }, query: { ...params } }, options);
  }

  async add(workspaceId: string, body: RelationBody, options?: CallOptions): Promise<RelationWriteResult> {
    return this.core.call('add_relation', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  async remove(workspaceId: string, relationId: string, options?: CallOptions): Promise<RelationWriteResult> {
    return this.core.call(
      'remove_relation',
      { path: { workspace_id: requireId('workspaceId', workspaceId), relation_id: requireId('relationId', relationId) } },
      options,
    );
  }
}

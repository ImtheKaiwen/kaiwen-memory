import type { Commit, CommitDiff, CommitPage } from '../types.js';
import { Resource, paginate, requireId, type CallOptions, type PageOptions } from './base.js';

/** Read-only view of the commit log. (Reverting a commit is deliberately not exposed in this SDK version.) */
export class CommitsApi extends Resource {
  async list(workspaceId: string, params: { memory_id?: string; limit?: number; cursor?: string } = {}, options?: CallOptions): Promise<CommitPage> {
    return this.core.call('list_commits', { path: { workspace_id: requireId('workspaceId', workspaceId) }, query: { ...params } }, options);
  }

  iterate(workspaceId: string, params: { memory_id?: string; limit?: number }, options: PageOptions): AsyncGenerator<Commit, void, undefined> {
    return paginate<Commit>(
      (limit, cursor) => this.list(workspaceId, { ...params, ...(limit !== undefined ? { limit } : {}), ...(cursor !== undefined ? { cursor } : {}) }, options),
      params.limit,
      options,
    );
  }

  async show(workspaceId: string, commitRef: string, options?: CallOptions): Promise<Commit> {
    return this.core.call(
      'show_commit',
      { path: { workspace_id: requireId('workspaceId', workspaceId), commit_ref: requireId('commitRef', commitRef) } },
      options,
    );
  }

  async diff(workspaceId: string, commitRef: string, options?: CallOptions): Promise<CommitDiff> {
    return this.core.call(
      'diff_commit',
      { path: { workspace_id: requireId('workspaceId', workspaceId), commit_ref: requireId('commitRef', commitRef) } },
      options,
    );
  }
}

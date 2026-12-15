import type { SearchBody, SearchHit, SearchPage } from '../types.js';
import { Resource, paginate, requireId, type CallOptions, type PageOptions } from './base.js';

/** Lexical search (BM25). Relevance is not trust: check `memory.verification`. A read, so it is retried like one. */
export class SearchApi extends Resource {
  async page(workspaceId: string, body: SearchBody, options?: CallOptions): Promise<SearchPage> {
    return this.core.call('search', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  iterate(workspaceId: string, body: Omit<SearchBody, 'cursor'>, options: PageOptions): AsyncGenerator<SearchHit, void, undefined> {
    return paginate<SearchHit>(
      (limit, cursor) =>
        this.page(workspaceId, { ...body, ...(limit !== undefined ? { limit } : {}), ...(cursor !== undefined ? { cursor } : {}) }, options),
      body.limit ?? undefined,
      options,
    );
  }
}

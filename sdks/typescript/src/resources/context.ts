import type { CompileBody, CompiledContext, ContextReceipt } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Context compilation. `compile` records a receipt (a write); it is not retried automatically. */
export class ContextApi extends Resource {
  async compile(workspaceId: string, body: CompileBody, options?: CallOptions): Promise<CompiledContext> {
    return this.core.call('compile_context', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  async receipt(workspaceId: string, contextId: string, options?: CallOptions): Promise<ContextReceipt> {
    return this.core.call(
      'get_receipt',
      { path: { workspace_id: requireId('workspaceId', workspaceId), context_id: requireId('contextId', contextId) } },
      options,
    );
  }
}

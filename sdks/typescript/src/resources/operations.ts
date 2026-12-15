import type { OperationStatus } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Resolves the outcome of an agent operation by its identity (after a lost response). */
export class OperationsApi extends Resource {
  async status(
    workspaceId: string,
    operationId: string,
    who: { principal_id: string; client: string; conversation: string },
    options?: CallOptions,
  ): Promise<OperationStatus> {
    return this.core.call(
      'operation_status',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), operation_id: requireId('operationId', operationId) },
        query: { principal_id: who.principal_id, client: who.client, conversation: who.conversation },
      },
      options,
    );
  }
}

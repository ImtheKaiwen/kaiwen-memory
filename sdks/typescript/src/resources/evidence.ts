import type { EvidenceBody, EvidenceList, EvidenceWriteResult, VerifyEvidenceBody } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Evidence attached to memories. Verification is a human decision: agent principals are refused (`ForbiddenError`). */
export class EvidenceApi extends Resource {
  async list(workspaceId: string, memoryId: string, params: { revision?: number } = {}, options?: CallOptions): Promise<EvidenceList> {
    return this.core.call(
      'list_evidence',
      { path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) }, query: { ...params } },
      options,
    );
  }

  async add(workspaceId: string, memoryId: string, body: EvidenceBody, options?: CallOptions): Promise<EvidenceWriteResult> {
    return this.core.call(
      'add_evidence',
      { path: { workspace_id: requireId('workspaceId', workspaceId), memory_id: requireId('memoryId', memoryId) }, body },
      options,
    );
  }

  async verify(workspaceId: string, evidenceId: string, body: VerifyEvidenceBody, options?: CallOptions): Promise<EvidenceWriteResult> {
    return this.core.call(
      'verify_evidence',
      { path: { workspace_id: requireId('workspaceId', workspaceId), evidence_id: requireId('evidenceId', evidenceId) }, body },
      options,
    );
  }
}

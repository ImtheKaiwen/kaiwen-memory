import type { components } from './generated/schema.js';

type S = components['schemas'];

// Wire shapes (snake_case, exactly as the contract defines them). Aliases only; nothing is re-declared by hand.
export type Health = S['HealthDto'];
export type Principal = S['PrincipalDto'];
export type Workspace = S['WorkspaceDto'];
export type Project = S['ProjectDto'];
export type Memory = S['MemoryDto'];
export type MemoryPage = S['MemoryPageDto'];
export type MemoryWriteResult = S['MemoryWriteResponse'];
export type MemoryHistory = S['HistoryResponse'];
export type SearchHit = S['SearchHitDto'];
export type SearchPage = S['SearchPageDto'];
export type Evidence = S['EvidenceDto'];
export type EvidenceList = S['EvidenceList'];
export type EvidenceWriteResult = S['EvidenceWriteResponse'];
export type Relation = S['RelationDto'];
export type RelationList = S['RelationList'];
export type RelationWriteResult = S['RelationWriteResponse'];
export type Commit = S['CommitSummaryDto'];
export type CommitPage = S['CommitPageDto'];
export type CommitDiff = S['CommitDiffDto'];
export type Session = S['SessionDto'];
export type Checkpoint = S['CheckpointDto'];
export type CheckpointCreated = S['CheckpointCreatedDto'];
export type CheckpointStatus = S['CheckpointStatusDto'];
export type CompiledContext = S['CompiledDto'];
export type ContextReceipt = S['ReceiptDto'];
export type Consent = S['ConsentDto'];
export type ConsentRevoked = S['ConsentRevokedDto'];
export type OperationStatus = S['OperationStatusDto'];
export type PurgePlan = S['PurgeDto'];
export type StorageStatus = S['StorageStatusDto'];
export type PrincipalCreated = S['PrincipalCreatedDto'];

// Request bodies.
export type CreateWorkspaceBody = S['CreateWorkspaceRequest'];
export type CreateProjectBody = S['CreateProjectRequest'];
export type CreateMemoryBody = S['CreateMemoryRequest'];
/** An update without its revision guard: the revision is a separate, mandatory argument. */
export type UpdateMemoryChanges = Omit<S['UpdateMemoryRequest'], 'expected_revision'>;
export type EvidenceBody = S['EvidenceRequest'];
export type VerifyEvidenceBody = S['VerifyEvidenceRequest'];
export type RelationBody = S['RelationRequest'];
export type SearchBody = S['SearchRequest'];
export type CreateSessionBody = S['CreateSessionRequest'];
export type EndSessionBody = S['EndSessionRequest'];
export type CreateCheckpointBody = S['CreateCheckpointRequest'];
export type CompileBody = S['CompileRequest'];
export type GrantConsentBody = S['GrantConsentRequest'];
export type RevokeConsentBody = S['RevokeConsentRequest'];
export type CreatePrincipalBody = S['CreatePrincipalRequest'];
export type SetGrantBody = S['SetGrantRequest'];

/** What may be redacted; at least one list or `session_id` must be given. */
export type RedactionTargets = Omit<S['RedactRequest'], 'confirm' | 'dry_run'>;

/** The `Kaiwen-Operation` header an agent integration sends so the daemon can check consent (see the consent conformance case). */
export interface KaiwenOperation {
  id: string;
  tool: string;
  client: string;
  conversation: string;
  session_id?: string;
  generation?: string;
}

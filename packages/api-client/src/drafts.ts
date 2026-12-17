/**
 * Drafts are IN MEMORY ONLY (M6 plan D-15): nothing is persisted (no localStorage, sessionStorage, IndexedDB)
 * until a privacy and retention contract exists. A draft is bound to
 * (vault, lineage, workspace, principal, record, base revision); a draft whose binding no longer holds is
 * never returned as editable. Drafts are never canonical.
 */
export interface DraftBinding {
  readonly vaultId: string;
  readonly lineageId: string;
  readonly workspaceId: string;
  readonly principalId: string;
  readonly recordId: string;
  readonly baseRevision: number;
}

export interface Draft<T = unknown> {
  readonly binding: DraftBinding;
  readonly value: T;
}

export type DraftContext = Pick<
  DraftBinding,
  'vaultId' | 'lineageId' | 'workspaceId' | 'principalId'
>;

const key = (b: Pick<DraftBinding, 'workspaceId' | 'recordId'>) =>
  `${b.workspaceId}\u0000${b.recordId}`;

export class InMemoryDraftStore {
  private readonly drafts = new Map<string, Draft>();

  save<T>(binding: DraftBinding, value: T): void {
    this.drafts.set(key(binding), { binding, value });
  }

  /** Returns the draft only if every part of its binding still holds. */
  get<T>(current: DraftBinding): Draft<T> | undefined {
    const d = this.drafts.get(key(current));
    if (!d) return undefined;
    const b = d.binding;
    const holds =
      b.vaultId === current.vaultId &&
      b.lineageId === current.lineageId &&
      b.principalId === current.principalId &&
      b.baseRevision === current.baseRevision;
    return holds ? (d as Draft<T>) : undefined;
  }

  delete(workspaceId: string, recordId: string): void {
    this.drafts.delete(key({ workspaceId, recordId }));
  }

  /** Deletes the drafts of a workspace (redaction, purge, workspace removal) or all of them. */
  clear(workspaceId?: string): void {
    if (workspaceId === undefined) {
      this.drafts.clear();
      return;
    }
    for (const [k, d] of [...this.drafts]) {
      if (d.binding.workspaceId === workspaceId) this.drafts.delete(k);
    }
  }

  get size(): number {
    return this.drafts.size;
  }
}

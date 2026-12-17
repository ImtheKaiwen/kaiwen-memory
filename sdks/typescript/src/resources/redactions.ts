import { ProtocolError } from '../errors.js';
import type { PurgePlan, RedactionTargets } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** A previewed redaction. Nothing was changed when you hold one. */
export interface RedactionPlan {
  readonly targets: Readonly<RedactionTargets>;
  /** The single-use confirmation token of this plan. */
  readonly token: string;
  readonly preview: PurgePlan;
}

/**
 * Redaction (irreversible removal of text from memories, history, events, checkpoints) is ALWAYS two explicit steps:
 * `plan` (changes nothing, returns a token) then `confirm`. There is no one-call form.
 * Needs the verify permission of a user principal. Neither step is retried automatically.
 */
export class RedactionsApi extends Resource {
  async plan(workspaceId: string, targets: RedactionTargets, options?: CallOptions): Promise<RedactionPlan> {
    const preview = await this.core.call<PurgePlan>(
      'redact',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, body: { ...targets, dry_run: true } },
      options,
    );
    if (preview.dry_run !== true || typeof preview.token !== 'string' || preview.token === '') {
      throw new ProtocolError('redaction plan answer carries no confirmation token');
    }
    return { targets: { ...targets }, token: preview.token, preview };
  }

  /**
   * IRREVERSIBLE. On an `UnknownOutcomeError` repeat the confirmation with the same plan: confirming twice is harmless.
   */
  async confirm(workspaceId: string, plan: RedactionPlan, options?: CallOptions): Promise<PurgePlan> {
    return this.core.call(
      'redact',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, body: { ...plan.targets, confirm: requireId('plan.token', plan.token) } },
      options,
    );
  }
}

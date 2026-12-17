import type { Consent, ConsentRevoked, GrantConsentBody, RevokeConsentBody } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Per-conversation consent for agent integrations. Needs a workspace-administrator user principal. */
export class ConsentApi extends Resource {
  async list(workspaceId: string, options?: CallOptions): Promise<Consent[]> {
    const r = await this.core.call<{ items: Consent[] }>('list_consents', { path: { workspace_id: requireId('workspaceId', workspaceId) } }, options);
    return r.items;
  }

  async grant(workspaceId: string, body: GrantConsentBody, options?: CallOptions): Promise<Consent> {
    return this.core.call('grant_consent', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  /** Takes effect at once: the next agent write of that conversation fails with code `CONSENT_NOT_CURRENT`. Nothing is rolled back. */
  async revoke(workspaceId: string, body: RevokeConsentBody, options?: CallOptions): Promise<ConsentRevoked> {
    return this.core.call('revoke_consent', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }
}

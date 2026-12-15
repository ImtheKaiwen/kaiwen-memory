import { Secret, assertTokenShape } from '../secret.js';
import { ProtocolError } from '../errors.js';
import type { CreatePrincipalBody, Principal, SetGrantBody, StorageStatus } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/**
 * Isolated administrator surface (needs an admin principal). Deliberately small: principal and grant management
 * and read-only storage status. Backup, shutdown, token rotation/expiry, indexing and sharing are not exposed.
 */
export class AdminApi extends Resource {
  async status(options?: CallOptions): Promise<StorageStatus> {
    return this.core.call('status', {}, options);
  }

  /** The new principal's token is shown once; it is returned inside a `Secret` (call `.reveal()`). */
  async createPrincipal(body: CreatePrincipalBody, options?: CallOptions): Promise<{ principal: Principal; token: Secret }> {
    const r = await this.core.call<{ principal: Principal; token: string }>('create_principal', { body }, options);
    try {
      assertTokenShape(r.token);
    } catch {
      throw new ProtocolError('create_principal answer carries no usable token');
    }
    return { principal: r.principal, token: new Secret(r.token) };
  }

  /** Immediate and permanent for the principal's tokens. */
  async revokePrincipal(principalId: string, options?: CallOptions): Promise<void> {
    await this.core.call('revoke_principal', { path: { principal_id: requireId('principalId', principalId) } }, options);
  }

  async setGrant(workspaceId: string, principalId: string, grant: SetGrantBody, options?: CallOptions): Promise<void> {
    await this.core.call(
      'set_grant',
      { path: { workspace_id: requireId('workspaceId', workspaceId), principal_id: requireId('principalId', principalId) }, body: grant },
      options,
    );
  }
}

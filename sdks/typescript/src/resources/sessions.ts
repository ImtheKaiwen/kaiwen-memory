import { ProtocolError } from '../errors.js';
import type { CreateSessionBody, EndSessionBody, PurgePlan, Session } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** A previewed session purge. Nothing was changed when you hold one. */
export interface SessionPurgePlan {
  readonly sessionId: string;
  readonly conversations: readonly string[];
  /** The single-use confirmation token of this plan. */
  readonly token: string;
  readonly preview: PurgePlan;
}

export class SessionsApi extends Resource {
  async create(workspaceId: string, body: CreateSessionBody, options?: CallOptions): Promise<Session> {
    return this.core.call('create_session', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }

  async list(workspaceId: string, params: { limit?: number } = {}, options?: CallOptions): Promise<Session[]> {
    const r = await this.core.call<{ items: Session[] }>(
      'list_sessions',
      { path: { workspace_id: requireId('workspaceId', workspaceId) }, query: { ...params } },
      options,
    );
    return r.items;
  }

  async get(workspaceId: string, sessionId: string, options?: CallOptions): Promise<Session> {
    return this.core.call(
      'get_session',
      { path: { workspace_id: requireId('workspaceId', workspaceId), session_id: requireId('sessionId', sessionId) } },
      options,
    );
  }

  async end(workspaceId: string, sessionId: string, body: EndSessionBody = {}, options?: CallOptions): Promise<Session> {
    return this.core.call(
      'end_session',
      { path: { workspace_id: requireId('workspaceId', workspaceId), session_id: requireId('sessionId', sessionId) }, body },
      options,
    );
  }

  /**
   * Step 1 of 2: report what purging the session would redact. Changes nothing.
   * Needs the verify permission of a user principal.
   */
  async planPurge(
    workspaceId: string,
    sessionId: string,
    params: { conversations?: string[] } = {},
    options?: CallOptions,
  ): Promise<SessionPurgePlan> {
    const conversations = params.conversations ?? [];
    const preview = await this.core.call<PurgePlan>(
      'purge_session',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), session_id: requireId('sessionId', sessionId) },
        body: { conversations, dry_run: true },
      },
      options,
    );
    if (preview.dry_run !== true || typeof preview.token !== 'string' || preview.token === '') {
      throw new ProtocolError('purge plan answer carries no confirmation token');
    }
    return { sessionId, conversations, token: preview.token, preview };
  }

  /**
   * Step 2 of 2: IRREVERSIBLY redact what the plan described. Never retried automatically; on an
   * `UnknownOutcomeError` repeat this call with the same plan (a repeated confirmation is harmless).
   */
  async confirmPurge(workspaceId: string, plan: SessionPurgePlan, options?: CallOptions): Promise<PurgePlan> {
    return this.core.call(
      'purge_session',
      {
        path: { workspace_id: requireId('workspaceId', workspaceId), session_id: requireId('sessionId', plan.sessionId) },
        body: { conversations: [...plan.conversations], confirm: requireId('plan.token', plan.token) },
      },
      options,
    );
  }
}

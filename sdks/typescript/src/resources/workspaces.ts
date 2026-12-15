import type { CreateProjectBody, CreateWorkspaceBody, Project, Workspace } from '../types.js';
import { Resource, requireId, type CallOptions } from './base.js';

/** Workspaces. Creating one needs an administrator principal. */
export class WorkspacesApi extends Resource {
  async list(options?: CallOptions): Promise<Workspace[]> {
    const r = await this.core.call<{ items: Workspace[] }>('list_workspaces', {}, options);
    return r.items;
  }

  async create(body: CreateWorkspaceBody, options?: CallOptions): Promise<Workspace> {
    return this.core.call('create_workspace', { body }, options);
  }
}

/** Projects inside a workspace. Creating one needs workspace administration. */
export class ProjectsApi extends Resource {
  async list(workspaceId: string, options?: CallOptions): Promise<Project[]> {
    const r = await this.core.call<{ items: Project[] }>('list_projects', { path: { workspace_id: requireId('workspaceId', workspaceId) } }, options);
    return r.items;
  }

  async create(workspaceId: string, body: CreateProjectBody, options?: CallOptions): Promise<Project> {
    return this.core.call('create_project', { path: { workspace_id: requireId('workspaceId', workspaceId) }, body }, options);
  }
}

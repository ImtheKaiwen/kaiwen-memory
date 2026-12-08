//! A temporary vault holding one set, built only through the application service.

use crate::data::{Query, Record, Set, Surface};
use memory_core::context::Profile;
use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{CompileInput, Limits, MemoryPatch, MemoryService, NewMemory, RelationInput};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::collections::BTreeMap;
use std::sync::Arc;
use tempfile::TempDir;

pub struct Vault {
    dir: TempDir,
    store: Arc<SqliteStore>,
    other_ws: String,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agents: BTreeMap<&'static str, Principal>,
    ws: String,
    projects: BTreeMap<String, String>,
    /// data set id -> vault id
    ids: BTreeMap<String, String>,
}

pub struct Answer {
    /// data set ids, in rank or selection order
    pub ids: Vec<String>,
    /// recall scores in the same order; empty for compilation
    pub scores: Vec<f64>,
    /// everything the recipient received, for leak checks
    pub raw: String,
}

impl Vault {
    /// `clean` omits what no recipient may ever receive, to see whether it changes rankings.
    pub fn build(set: &Set, normalization: &str, expansion: &str, clean: bool) -> Vault {
        Vault::build_from(set, normalization, expansion, clean, !clean)
    }

    /// Like the clean vault, but deliverable records keep their revision history, so that their
    /// commit order (which breaks ties) is the same as in the full vault (eval/v2/CRITERIA.md).
    #[allow(dead_code)]
    pub fn build_clean_same_history(set: &Set) -> Vault {
        Vault::build_from(set, "none", "off", true, true)
    }

    fn build_from(
        set: &Set,
        normalization: &str,
        expansion: &str,
        clean: bool,
        revise: bool,
    ) -> Vault {
        let mut cfg = VaultConfig::default();
        cfg.search.normalization = normalization.into();
        cfg.search.expansion = expansion.into();
        let dir = TempDir::new().unwrap();
        let init = init_vault(
            dir.path(),
            &InitOptions {
                config: cfg.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        let store =
            Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        let other = svc.create_workspace(&owner, "synthetic-other").unwrap().id;
        let projects: BTreeMap<String, String> = set
            .projects
            .iter()
            .map(|p| (p.clone(), svc.create_project(&owner, &ws, p).unwrap().id))
            .collect();

        let mut agents = BTreeMap::new();
        for level in ["trusted", "external"] {
            let made = svc
                .create_principal(&owner, level, PrincipalKind::Agent, false)
                .unwrap();
            let grant = Grant {
                read: true,
                write: true,
                verify: false,
                admin: false,
            };
            svc.set_grant(&owner, &ws, &made.principal.id, grant)
                .unwrap();
            svc.set_provider(&owner, &ws, level, level).unwrap();
            svc.set_binding(&owner, &ws, &made.principal.id, level)
                .unwrap();
            agents.insert(level, svc.authenticate(&made.token).unwrap());
        }

        let skip = if clean {
            set.never_deliverable()
        } else {
            Default::default()
        };
        let kept: Vec<&Record> = set
            .records
            .iter()
            .filter(|r| !skip.contains(&r.id))
            .collect();
        let mut ids = BTreeMap::new();
        for r in &kept {
            let (title, body) = match (&r.revised_from, revise) {
                (Some((t, b)), true) => (t.clone(), b.clone()),
                _ => (r.title.clone(), r.body.clone()),
            };
            let target = if r.ws.is_some() { &other } else { &ws };
            let new = NewMemory {
                title,
                content: body,
                project_id: r.project.as_ref().map(|p| projects[p].clone()),
                ..Default::default()
            };
            let made = svc.create_memory(&owner, target, new, None).unwrap();
            ids.insert(r.id.clone(), made.value.id);
        }
        for r in &kept {
            let relate = |kind, dst: &String| {
                let input = RelationInput {
                    kind,
                    src: ids[&r.id].clone(),
                    dst: ids[dst].clone(),
                    track: memory_core::Track::Revision,
                };
                svc.add_relation(&owner, &ws, input, None).unwrap();
            };
            for base in r.depends_on.iter().filter(|b| ids.contains_key(*b)) {
                relate(RelationKind::DependsOn, base);
            }
            if let Some(old) = r.supersedes.as_ref().filter(|o| ids.contains_key(*o)) {
                relate(RelationKind::Supersedes, old);
            }
            if let Some(o) = r.contradicts.as_ref().filter(|o| ids.contains_key(*o)) {
                relate(RelationKind::Contradicts, o);
            }
        }
        for r in &kept {
            if r.revised_from.is_none() || !revise {
                continue;
            }
            let mut patch = MemoryPatch {
                expected_revision: 1,
                title: Some(r.title.clone()),
                content: Some(r.body.clone()),
                ..Default::default()
            };
            let proposal = memory_core::Proposal::Update(patch.clone());
            let impact = svc.impact(&owner, &ws, &ids[&r.id], proposal).unwrap();
            patch.impact_token = Some(impact.state_token);
            svc.update_memory(&owner, &ws, &ids[&r.id], patch, None)
                .unwrap();
        }
        for r in kept.iter().filter(|r| r.ws.is_none()) {
            let id = &ids[&r.id];
            match r.share.as_deref() {
                Some("shareable") => svc
                    .set_sharing(&owner, &ws, id, Privacy::Shareable)
                    .map(drop)
                    .unwrap(),
                Some("trusted_agents") => svc
                    .set_sharing(&owner, &ws, id, Privacy::TrustedAgents)
                    .map(drop)
                    .unwrap(),
                None | Some("local_only") => {}
                Some(other) => panic!("unknown sharing label {other}"),
            }
            match r.status.as_deref() {
                Some("archived") => {
                    let revision = svc.get_memory(&owner, &ws, id).unwrap().rev;
                    svc.archive_memory(&owner, &ws, id, revision, None, None)
                        .unwrap();
                }
                Some("redacted") => {
                    let request = RedactionRequest {
                        memory_ids: vec![id.clone()],
                        ..Default::default()
                    };
                    let (plan, _) = svc.redact(&owner, &ws, request.clone(), None).unwrap();
                    svc.redact(&owner, &ws, request, Some(&plan.token)).unwrap();
                }
                None => {}
                Some(other) => panic!("unknown status {other}"),
            }
        }
        Vault {
            dir,
            store,
            other_ws: other,
            svc,
            owner,
            agents,
            ws,
            projects,
            ids,
        }
    }

    pub fn id(&self, data_id: &str) -> Option<&str> {
        self.ids.get(data_id).map(String::as_str)
    }

    fn name(&self, vault_id: &str) -> String {
        self.ids
            .iter()
            .find(|(_, v)| *v == vault_id)
            .map(|(k, _)| k.clone())
            .expect("a result that is not part of the set")
    }

    pub fn ask(&self, q: &Query, surface: Surface) -> Answer {
        let p = match q.principal.as_deref() {
            None => &self.owner,
            Some(level) => &self.agents[level],
        };
        let project = q.project.as_ref().map(|x| self.projects[x].as_str());
        match surface {
            Surface::Search => {
                let page = self
                    .svc
                    .search(p, &self.ws, &q.q, project, Some(50), None)
                    .unwrap();
                Answer {
                    ids: page.items.iter().map(|h| self.name(&h.record.id)).collect(),
                    scores: page.items.iter().map(|h| h.score).collect(),
                    raw: serde_json::to_string(&page.items).unwrap(),
                }
            }
            Surface::Compile => {
                let session = self
                    .svc
                    .create_session(p, &self.ws, project, "eval")
                    .unwrap();
                let input = CompileInput {
                    session_id: session.id,
                    query: Some(q.q.clone()),
                    project_id: project.map(String::from),
                    profile: Profile::Task,
                    budget_tokens: Some(q.budget.unwrap_or(800)),
                    max_bytes: None,
                    destination: None,
                    include_historical: false,
                    base_context_id: None,
                };
                let c = self.svc.compile_context(p, &self.ws, input).unwrap();
                Answer {
                    ids: c
                        .receipt
                        .items
                        .iter()
                        .map(|i| self.name(&i.memory_id))
                        .collect(),
                    scores: Vec::new(),
                    raw: format!("{:?}\n{}", c.receipt, c.text),
                }
            }
        }
    }
}

/// M5-D: indexing and dense search through the same service. Used by the dense evaluation only.
#[allow(dead_code)]
impl Vault {
    /// Create the embedding space in both workspaces, index every record, activate it.
    pub fn index<E: memory_core::index::Embedder + 'static>(&self, embedder: Arc<E>) {
        use memory_core::index::{IndexWorker, WorkerConfig};
        let space = embedder.space().clone();
        for ws in [&self.ws, &self.other_ws] {
            self.svc
                .index_create_space(&self.owner, ws, &space)
                .unwrap();
        }
        let worker = IndexWorker::new(
            self.store.clone(),
            embedder,
            "eval",
            WorkerConfig::default(),
        );
        worker.run_until_idle().unwrap();
        for ws in [&self.ws, &self.other_ws] {
            self.svc
                .index_activate(&self.owner, ws, &space.id())
                .unwrap();
        }
    }

    pub fn database(&self) -> std::path::PathBuf {
        self.dir.path().join("vault.db")
    }

    /// The `search` surface through the dense channel (no fallback: an unavailable channel is a
    /// failure of the run, not a silent lexical answer).
    pub fn ask_dense(
        &self,
        q: &Query,
        embedder: &dyn memory_core::dense::QueryEmbedder,
    ) -> (Answer, memory_core::DenseSearchResult) {
        let p = match q.principal.as_deref() {
            None => &self.owner,
            Some(level) => &self.agents[level],
        };
        let project = q.project.as_ref().map(|x| self.projects[x].as_str());
        let options = memory_core::DenseOptions {
            fallback: memory_core::DenseFallback::None,
            query_deadline: std::time::Duration::from_secs(60),
        };
        let found = self
            .svc
            .search_dense(
                p,
                &self.ws,
                &q.q,
                project,
                Some(50),
                None,
                embedder,
                options,
            )
            .unwrap();
        let answer = Answer {
            ids: found
                .page
                .items
                .iter()
                .map(|h| self.name(&h.record.id))
                .collect(),
            scores: found.page.items.iter().map(|h| h.score).collect(),
            raw: serde_json::to_string(&found.page.items).unwrap(),
        };
        (answer, found)
    }
}

/// M5-F: the `search` surface through experimental fusion.
#[allow(dead_code)]
impl Vault {
    pub fn ask_fused(
        &self,
        q: &Query,
        embedder: &dyn memory_core::dense::QueryEmbedder,
        identifier_protection: bool,
        rule: memory_core::FusionRule,
    ) -> (Answer, memory_core::FusedSearchResult) {
        let p = match q.principal.as_deref() {
            None => &self.owner,
            Some(level) => &self.agents[level],
        };
        let project = q.project.as_ref().map(|x| self.projects[x].as_str());
        let options = memory_core::FusionOptions {
            rule,
            identifier_protection,
            query_deadline: std::time::Duration::from_secs(60),
            ..Default::default()
        };
        let found = self
            .svc
            .search_fused(p, &self.ws, &q.q, project, Some(50), embedder, options)
            .unwrap();
        let answer = Answer {
            ids: found.hits.iter().map(|h| self.name(&h.record.id)).collect(),
            scores: found.hits.iter().map(|h| h.score).collect(),
            raw: serde_json::to_string(&found.hits).unwrap(),
        };
        (answer, found)
    }
}

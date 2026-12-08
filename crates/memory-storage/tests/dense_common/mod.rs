#![allow(dead_code, unused_imports)]
//! Shared synthetic vault for the dense-retrieval tests (M5-D, M5-E).

use memory_core::dense::{FakeQueryEmbedder, QueryEmbedder, Unavailable};
use memory_core::event::Privacy;
use memory_core::inbox::RedactionRequest;
use memory_core::index::*;
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::{
    DenseChannel, DenseFallback, DenseOptions, DenseSearchResult, Limits, MemoryPatch,
    MemoryService, NewMemory, Proposal, RelationInput, Track,
};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;

pub const DIM: u32 = 16;
pub const QUERY: &str = "lantern harbour compass";

pub struct Vault {
    pub store: Arc<SqliteStore>,
    pub dir: TempDir,
    pub svc: MemoryService<SqliteStore>,
    pub owner: Principal,
    pub agent: Principal,
    pub ws: String,
    pub other_ws: String,
    pub project: String,
    pub elsewhere: String,
    pub embedder: Arc<FakeEmbedder>,
    pub query: FakeQueryEmbedder,
    /// priming requests (see `try_dense`); a test that counts reads switches it off
    pub warm: std::sync::atomic::AtomicBool,
}

impl Vault {
    pub fn new() -> Vault {
        Vault::with_options(|_| {})
    }

    pub fn with_options(tweak: impl FnOnce(&mut StoreOptions)) -> Vault {
        Vault::with_dimension(DIM, tweak)
    }

    pub fn with_dimension(dimension: u32, tweak: impl FnOnce(&mut StoreOptions)) -> Vault {
        let cfg = VaultConfig::default();
        let dir = TempDir::new().unwrap();
        let options = InitOptions {
            config: cfg.clone(),
            ..Default::default()
        };
        let init = init_vault(dir.path(), &options).unwrap();
        let mut options = StoreOptions::new(dir.path(), &cfg).unwrap();
        tweak(&mut options);
        let store = Arc::new(SqliteStore::open(options).unwrap());
        let svc = MemoryService::new(
            store.clone(),
            Limits::default(),
            cfg.search_config().unwrap(),
        );
        let owner = svc.authenticate(&init.owner_token).unwrap();
        let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
        let other_ws = svc.create_workspace(&owner, "synthetic-other").unwrap().id;
        let project = svc.create_project(&owner, &ws, "here").unwrap().id;
        let elsewhere = svc.create_project(&owner, &ws, "elsewhere").unwrap().id;
        let made = svc
            .create_principal(&owner, "external", PrincipalKind::Agent, false)
            .unwrap();
        let grant = Grant {
            read: true,
            write: true,
            verify: false,
            admin: false,
        };
        svc.set_grant(&owner, &ws, &made.principal.id, grant)
            .unwrap();
        svc.set_provider(&owner, &ws, "external", "external")
            .unwrap();
        svc.set_binding(&owner, &ws, &made.principal.id, "external")
            .unwrap();
        let agent = svc.authenticate(&made.token).unwrap();
        let embedder = Arc::new(FakeEmbedder::new(dimension));
        Vault {
            store,
            dir,
            svc,
            owner,
            agent,
            ws,
            other_ws,
            project,
            elsewhere,
            warm: std::sync::atomic::AtomicBool::new(
                std::env::var_os("KAIWEN_DENSE_WARM").is_some(),
            ),
            query: FakeQueryEmbedder(embedder.clone()),
            embedder,
        }
    }

    pub fn add_to(
        &self,
        ws: &str,
        project: Option<&str>,
        title: &str,
        body: &str,
        share: bool,
    ) -> String {
        let new = NewMemory {
            title: title.into(),
            content: body.into(),
            project_id: project.map(String::from),
            ..Default::default()
        };
        let id = self
            .svc
            .create_memory(&self.owner, ws, new, None)
            .unwrap_or_else(|e| panic!("create_memory: {e:?}: {:?}", self.store.last_timeout()))
            .value
            .id;
        if share {
            self.svc
                .set_sharing(&self.owner, ws, &id, Privacy::Shareable)
                .unwrap_or_else(|e| panic!("set_sharing: {e:?}: {:?}", self.store.last_timeout()));
        }
        id
    }

    pub fn add(&self, title: &str, body: &str) -> String {
        self.add_to(&self.ws, Some(&self.project.clone()), title, body, true)
    }

    pub fn space_id(&self) -> String {
        Embedder::space(&*self.embedder).id()
    }

    /// Create the space in both workspaces, index everything, activate it in both.
    pub fn index(&self) {
        for ws in [&self.ws, &self.other_ws] {
            if self
                .store
                .space_statuses(ws)
                .unwrap()
                .iter()
                .all(|s| s.space_id != self.space_id())
            {
                self.svc
                    .index_create_space(&self.owner, ws, Embedder::space(&*self.embedder))
                    .unwrap();
            }
        }
        self.run_worker();
        for ws in [&self.ws, &self.other_ws] {
            let active = self
                .store
                .space_statuses(ws)
                .unwrap()
                .iter()
                .any(|s| s.space_id == self.space_id() && s.state == SpaceState::Active);
            if !active {
                self.svc
                    .index_activate(&self.owner, ws, &self.space_id())
                    .unwrap();
            }
        }
    }

    pub fn run_worker(&self) {
        let worker = IndexWorker::new(
            self.store.clone(),
            self.embedder.clone(),
            "w",
            WorkerConfig::default(),
        );
        worker.run_until_idle().unwrap();
    }

    pub fn dense(
        &self,
        p: &Principal,
        project: Option<&str>,
        limit: usize,
        cursor: Option<&str>,
    ) -> DenseSearchResult {
        self.dense_with(
            p,
            QUERY,
            project,
            limit,
            cursor,
            &self.query,
            DenseFallback::None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dense_with(
        &self,
        p: &Principal,
        query: &str,
        project: Option<&str>,
        limit: usize,
        cursor: Option<&str>,
        e: &dyn QueryEmbedder,
        fallback: DenseFallback,
    ) -> DenseSearchResult {
        self.try_dense(p, &self.ws, query, project, limit, cursor, e, fallback)
            .unwrap()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn try_dense(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project: Option<&str>,
        limit: usize,
        cursor: Option<&str>,
        e: &dyn QueryEmbedder,
        fallback: DenseFallback,
    ) -> Result<DenseSearchResult, memory_core::ServiceError> {
        // KAIWEN_DENSE_WARM=1 runs every dense test against a built segment: a priming request
        // (answered by the SQLite scan) starts the background build, and the real request that
        // follows is answered by the segment engine. The results must not differ.
        if self.warm.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = self.svc.search_dense(
                p,
                ws,
                query,
                project,
                Some(limit),
                cursor,
                e,
                DenseOptions {
                    fallback,
                    query_deadline: Duration::from_secs(5),
                },
            );
            self.store.wait_segments_idle(Duration::from_secs(60));
        }
        self.svc.search_dense(
            p,
            ws,
            query,
            project,
            Some(limit),
            cursor,
            e,
            DenseOptions {
                fallback,
                query_deadline: Duration::from_secs(5),
            },
        )
    }

    pub fn revision(&self, id: &str) -> u64 {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap().rev
    }

    pub fn archive(&self, id: &str) {
        let rev = self.revision(id);
        self.svc
            .archive_memory(&self.owner, &self.ws, id, rev, None, None)
            .unwrap();
    }

    pub fn redact(&self, id: &str) {
        let request = RedactionRequest {
            memory_ids: vec![id.to_string()],
            ..Default::default()
        };
        let (plan, _) = self
            .svc
            .redact(&self.owner, &self.ws, request.clone(), None)
            .unwrap();
        self.svc
            .redact(&self.owner, &self.ws, request, Some(&plan.token))
            .unwrap();
    }

    pub fn revise(&self, id: &str, content: &str) {
        let mut patch = MemoryPatch {
            expected_revision: self.revision(id),
            content: Some(content.into()),
            ..Default::default()
        };
        let impact = self
            .svc
            .impact(&self.owner, &self.ws, id, Proposal::Update(patch.clone()))
            .unwrap();
        patch.impact_token = Some(impact.state_token);
        self.svc
            .update_memory(&self.owner, &self.ws, id, patch, None)
            .unwrap();
    }

    pub fn relate(&self, kind: RelationKind, src: &str, dst: &str) {
        let input = RelationInput {
            kind,
            src: src.into(),
            dst: dst.into(),
            track: Track::Revision,
        };
        self.svc
            .add_relation(&self.owner, &self.ws, input, None)
            .unwrap();
    }

    pub fn sql(&self, sql: &str) {
        let c = rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap();
        c.execute(sql, []).unwrap();
    }

    pub fn sql_scalar(&self, sql: &str) -> i64 {
        let c = rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap();
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

pub fn titles(r: &DenseSearchResult) -> Vec<String> {
    r.page
        .items
        .iter()
        .map(|h| h.record.body.title.clone())
        .collect()
}

pub fn scores(r: &DenseSearchResult) -> Vec<f64> {
    r.page.items.iter().map(|h| h.score).collect()
}

/// Independent reference: brute force over the given (title, body) records, plain loops.
pub fn reference(
    e: &FakeEmbedder,
    query: &str,
    records: &[(String, String)],
) -> Vec<(String, f64)> {
    let q = e.embed(&[query.to_string()]).unwrap().remove(0);
    let qn = q
        .iter()
        .map(|x| f64::from(*x) * f64::from(*x))
        .sum::<f64>()
        .sqrt();
    let mut out = Vec::new();
    for (index, (title, body)) in records.iter().enumerate() {
        let mut best = f64::MIN;
        for chunk in chunk_text(title, body) {
            let v = e.embed(&[chunk]).unwrap().remove(0);
            let dot: f64 = q
                .iter()
                .zip(&v)
                .map(|(a, b)| f64::from(*a) * f64::from(*b))
                .sum();
            let vn = v
                .iter()
                .map(|x| f64::from(*x) * f64::from(*x))
                .sum::<f64>()
                .sqrt();
            best = best.max(dot / (qn * vn));
        }
        out.push((title.clone(), best, index));
    }
    // equal scores: the record created later first
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    out.into_iter().map(|(t, s, _)| (t, s)).collect()
}

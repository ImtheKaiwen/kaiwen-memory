//! M5-D (ADR-0044): exact dense retrieval through the application service. Synthetic text and the
//! deterministic fake embedder only (it has no linguistic meaning): these tests are about exact
//! scoring, eligibility, space identity and failure handling, not about retrieval quality.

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

const DIM: u32 = 16;
const QUERY: &str = "lantern harbour compass";

struct Vault {
    store: Arc<SqliteStore>,
    dir: TempDir,
    svc: MemoryService<SqliteStore>,
    owner: Principal,
    agent: Principal,
    ws: String,
    other_ws: String,
    project: String,
    elsewhere: String,
    embedder: Arc<FakeEmbedder>,
    query: FakeQueryEmbedder,
}

impl Vault {
    fn new() -> Vault {
        let cfg = VaultConfig::default();
        let dir = TempDir::new().unwrap();
        let options = InitOptions {
            config: cfg.clone(),
            ..Default::default()
        };
        let init = init_vault(dir.path(), &options).unwrap();
        let store =
            Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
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
        let embedder = Arc::new(FakeEmbedder::new(DIM));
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
            query: FakeQueryEmbedder(embedder.clone()),
            embedder,
        }
    }

    fn add_to(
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
            .unwrap()
            .value
            .id;
        if share {
            self.svc
                .set_sharing(&self.owner, ws, &id, Privacy::Shareable)
                .unwrap();
        }
        id
    }

    fn add(&self, title: &str, body: &str) -> String {
        self.add_to(&self.ws, Some(&self.project.clone()), title, body, true)
    }

    fn space_id(&self) -> String {
        Embedder::space(&*self.embedder).id()
    }

    /// Create the space in both workspaces, index everything, activate it in both.
    fn index(&self) {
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

    fn run_worker(&self) {
        let worker = IndexWorker::new(
            self.store.clone(),
            self.embedder.clone(),
            "w",
            WorkerConfig::default(),
        );
        worker.run_until_idle().unwrap();
    }

    fn dense(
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
    fn dense_with(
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
    fn try_dense(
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

    fn revision(&self, id: &str) -> u64 {
        self.svc.get_memory(&self.owner, &self.ws, id).unwrap().rev
    }

    fn archive(&self, id: &str) {
        let rev = self.revision(id);
        self.svc
            .archive_memory(&self.owner, &self.ws, id, rev, None, None)
            .unwrap();
    }

    fn redact(&self, id: &str) {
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

    fn revise(&self, id: &str, content: &str) {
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

    fn relate(&self, kind: RelationKind, src: &str, dst: &str) {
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

    fn sql(&self, sql: &str) {
        let c = rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap();
        c.execute(sql, []).unwrap();
    }

    fn sql_scalar(&self, sql: &str) -> i64 {
        let c = rusqlite::Connection::open(self.dir.path().join("vault.db")).unwrap();
        c.query_row(sql, [], |r| r.get(0)).unwrap()
    }
}

fn titles(r: &DenseSearchResult) -> Vec<String> {
    r.page
        .items
        .iter()
        .map(|h| h.record.body.title.clone())
        .collect()
}

fn scores(r: &DenseSearchResult) -> Vec<f64> {
    r.page.items.iter().map(|h| h.score).collect()
}

/// Independent reference: brute force over the given (title, body) records, plain loops.
fn reference(e: &FakeEmbedder, query: &str, records: &[(String, String)]) -> Vec<(String, f64)> {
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

#[test]
fn scores_and_order_equal_a_brute_force_reference_and_records_are_not_duplicated() {
    let v = Vault::new();
    let long_tail = format!("{} lantern harbour compass", "filler ".repeat(200));
    let records: Vec<(String, String)> = vec![
        ("r0".into(), "lantern harbour compass".into()),
        ("r1".into(), "lantern harbour".into()),
        ("r2".into(), "lantern".into()),
        ("r3".into(), "compass rose and north".into()),
        ("r4".into(), "unrelated kettle tea".into()),
        ("r5".into(), "harbour wall repairs in spring".into()),
        // three chunks; only the last one resembles the query: the best chunk must decide
        ("long".into(), long_tail),
        ("r7".into(), "tea".into()),
    ];
    for (t, b) in &records {
        v.add(t, b);
    }
    v.index();
    let got = v.dense(&v.owner, None, 50, None);
    assert_eq!(got.channel, DenseChannel::Dense);
    assert!(got.complete && got.unusable_vectors == 0 && got.unavailable.is_none());
    let want = reference(&v.embedder, QUERY, &records);
    assert_eq!(
        titles(&got),
        want.iter().map(|w| w.0.clone()).collect::<Vec<_>>()
    );
    for (g, w) in scores(&got).iter().zip(&want) {
        assert!((g - w.1).abs() < 1e-12, "{g} vs {}", w.1);
    }
    let unique: BTreeSet<_> = got.page.items.iter().map(|h| h.record.id.clone()).collect();
    assert_eq!(unique.len(), records.len(), "one result per memory");
    // exposes no vector
    let json = serde_json::to_string(&got).unwrap();
    assert!(
        !json.contains("\"vector\"") && !json.contains("embedding"),
        "a vector key is present"
    );
}

#[test]
fn equal_scores_are_ordered_newest_commit_first_and_repeatably() {
    let v = Vault::new();
    let created: Vec<String> = (0..6)
        .map(|_| v.add("same", "lantern harbour compass"))
        .collect();
    v.index();
    let ids = |r: &DenseSearchResult| -> Vec<String> {
        r.page.items.iter().map(|h| h.record.id.clone()).collect()
    };
    let first = v.dense(&v.owner, None, 50, None);
    assert!(
        scores(&first).windows(2).all(|w| w[0] == w[1]),
        "a real tie"
    );
    let mut newest_first = created.clone();
    newest_first.reverse();
    assert_eq!(ids(&first), newest_first);
    for _ in 0..3 {
        assert_eq!(ids(&v.dense(&v.owner, None, 50, None)), newest_first);
    }
}

#[test]
fn pages_walk_one_consistent_ranking() {
    let v = Vault::new();
    for i in 0..25 {
        let extra = "filler ".repeat(i % 5);
        v.add(&format!("p{i:02}"), &format!("lantern {extra} item{i}"));
    }
    v.index();
    let all = v.dense(&v.owner, None, 50, None);
    assert_eq!(all.page.items.len(), 25);
    assert!(all.page.next_cursor.is_none());
    let mut walked = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = v.dense(&v.owner, None, 7, cursor.as_deref());
        walked.extend(titles(&page));
        cursor = page.page.next_cursor.clone();
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(walked, titles(&all));
}

// ---------------------------------------------------------------- eligibility and interference

#[derive(Clone, Copy, PartialEq, Debug)]
enum Noise {
    OtherWorkspace,
    Archived,
    Redacted,
    Superseded,
    Disputed,
    /// not shareable: ineligible for the external agent only
    LocalOnly,
    /// another project: ineligible for project-scoped requests only
    OtherProject,
}

/// More than the page asked for (10) plus the one extra candidate; even, for the disputed pairs.
const PER_KIND: usize = 16;

fn kinds_for(agent: bool, project: bool) -> Vec<Noise> {
    let mut k = vec![
        Noise::OtherWorkspace,
        Noise::Archived,
        Noise::Redacted,
        Noise::Superseded,
        Noise::Disputed,
    ];
    if agent {
        k.push(Noise::LocalOnly);
    }
    if project {
        k.push(Noise::OtherProject);
    }
    k
}

/// A vault with eight eligible records and, for each kind, more noise records than any page, each
/// with exactly the query text (the best possible score). Returns the vault.
fn noisy(kinds: &[Noise]) -> Vault {
    let v = Vault::new();
    for i in 0..8 {
        let tail = "filler ".repeat(i);
        v.add(&format!("e{i}"), &format!("lantern {tail}harbour item{i}"));
    }
    let successor = v.add("successor", "an unrelated successor note");
    let mut later: Vec<(Noise, String, Option<String>)> = Vec::new();
    for kind in kinds {
        for i in 0..PER_KIND {
            let title = format!("noise-{kind:?}-{i}");
            let (ws, project, share) = match kind {
                Noise::OtherWorkspace => (v.other_ws.clone(), None, true),
                Noise::LocalOnly => (v.ws.clone(), Some(v.project.clone()), false),
                Noise::OtherProject => (v.ws.clone(), Some(v.elsewhere.clone()), true),
                _ => (v.ws.clone(), Some(v.project.clone()), true),
            };
            let id = v.add_to(&ws, project.as_deref(), &title, QUERY, share);
            later.push((*kind, id, None));
        }
    }
    v.index();
    // states that make an indexed record ineligible, applied after its vector exists
    let mut dispute_pending: Option<String> = None;
    for (kind, id, _) in &later {
        match kind {
            Noise::Archived => v.archive(id),
            Noise::Redacted => v.redact(id),
            Noise::Superseded => v.relate(RelationKind::Supersedes, &successor, id),
            Noise::Disputed => match dispute_pending.take() {
                Some(other) => v.relate(RelationKind::Contradicts, &other, id),
                None => dispute_pending = Some(id.clone()),
            },
            _ => {}
        }
    }
    v.run_worker();
    v
}

fn assert_no_interference(agent: bool, project: bool) {
    let kinds = kinds_for(agent, project);
    let clean = noisy(&[]);
    let dirty = noisy(&kinds);
    let ask = |v: &Vault| {
        let p = if agent { &v.agent } else { &v.owner };
        let scope = project.then(|| v.project.clone());
        v.dense(p, scope.as_deref(), 10, None)
    };
    let (a, b) = (ask(&clean), ask(&dirty));
    let label = format!("agent={agent} project={project}");
    assert!(!titles(&a).is_empty(), "{label}: nothing returned");
    assert_eq!(titles(&a), titles(&b), "{label}: order changed");
    assert_eq!(scores(&a), scores(&b), "{label}: scores changed");
    assert_eq!(
        (a.complete, a.unusable_vectors, a.page.next_cursor.clone()),
        (b.complete, b.unusable_vectors, b.page.next_cursor.clone()),
        "{label}: completeness or paging changed"
    );
    assert!(a.complete, "{label}");
    assert!(
        titles(&b).iter().all(|t| !t.starts_with("noise-")),
        "{label}: noise returned: {:?}",
        titles(&b)
    );
    // the noise really would have won: it is the query text itself
    let reference = reference(
        &dirty.embedder,
        QUERY,
        &[("noise".to_string(), QUERY.to_string())],
    );
    assert!(
        reference[0].1 > scores(&b)[0],
        "{label}: noise must outscore the eligible records"
    );
}

#[test]
fn ineligible_records_do_not_change_scores_order_completeness_or_paging() {
    for agent in [false, true] {
        for project in [false, true] {
            assert_no_interference(agent, project);
        }
    }
}

#[test]
fn unindexed_records_the_request_may_not_receive_do_not_change_completeness() {
    let v = Vault::new();
    v.add("visible", "lantern harbour");
    v.index();
    // records created after indexing have no vector yet: another project, not shareable
    v.add_to(&v.ws, Some(&v.elsewhere.clone()), "elsewhere", QUERY, true);
    v.add_to(&v.ws, Some(&v.project.clone()), "private", QUERY, false);
    let scoped = v.dense(&v.agent, Some(&v.project.clone()), 10, None);
    assert!(
        scoped.complete,
        "records the agent cannot see cannot make it incomplete"
    );
    assert_eq!(titles(&scoped), ["visible"]);
    // the owner may see the private record in the project: it is missing, so incomplete
    let owner = v.dense(&v.owner, Some(&v.project.clone()), 10, None);
    assert!(!owner.complete);
    v.run_worker();
    assert!(
        v.dense(&v.owner, Some(&v.project.clone()), 10, None)
            .complete
    );
}

#[test]
fn a_record_revised_after_indexing_is_never_scored_with_its_old_vector() {
    let v = Vault::new();
    let id = v.add("note", "lantern harbour compass");
    v.add("other", "kettle tea");
    v.index();
    assert_eq!(titles(&v.dense(&v.owner, None, 10, None))[0], "note");
    v.revise(&id, "kettle tea biscuits");
    // the new revision has no vector yet; the old vector must not stand in for it
    let during = v.dense(&v.owner, None, 10, None);
    assert!(!titles(&during).contains(&"note".to_string()));
    assert!(!during.complete);
    v.run_worker();
    let after = v.dense(&v.owner, None, 10, None);
    assert!(after.complete);
    let note = after
        .page
        .items
        .iter()
        .find(|h| h.record.body.title == "note")
        .unwrap();
    assert!(note.score < 0.5, "scored with the new text: {}", note.score);
}

// ---------------------------------------------------------------- space identity

/// The same vectors under another identity: a different model digest.
struct Impostor {
    inner: FakeQueryEmbedder,
    spec: SpaceSpec,
}

impl QueryEmbedder for Impostor {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }
    fn embed_query(&self, text: &str, d: Duration) -> Result<Vec<f32>, EmbedError> {
        self.inner.embed_query(text, d)
    }
}

#[test]
fn vectors_of_another_space_are_never_compared() {
    let v = Vault::new();
    v.add("one", "lantern harbour compass");
    v.index();
    let mut spec = Embedder::space(&*v.embedder).clone();
    spec.model_sha256 = memory_core::ids::sha256_hex(b"another model");
    assert_ne!(spec.id(), v.space_id());
    let impostor = Impostor {
        inner: FakeQueryEmbedder(v.embedder.clone()),
        spec,
    };
    // same dimension, same vectors, other identity: refused
    let got = v.dense_with(
        &v.owner,
        QUERY,
        None,
        10,
        None,
        &impostor,
        DenseFallback::None,
    );
    assert_eq!(got.channel, DenseChannel::Unavailable);
    assert_eq!(got.unavailable, Some(Unavailable::SpaceMismatch.code()));
    assert!(got.page.items.is_empty());
    // another dimension: refused as well
    let wide = FakeQueryEmbedder(Arc::new(FakeEmbedder::new(DIM + 8)));
    let got = v.dense_with(&v.owner, QUERY, None, 10, None, &wide, DenseFallback::None);
    assert_eq!(got.unavailable, Some("space_mismatch"));
    // a space that exists but is not active is not searched either
    let w = FakeQueryEmbedder(Arc::new(FakeEmbedder::new(DIM + 8)));
    v.svc
        .index_create_space(&v.owner, &v.ws, QueryEmbedder::space(&w))
        .unwrap();
    let got = v.dense_with(&v.owner, QUERY, None, 10, None, &w, DenseFallback::None);
    assert_eq!(got.unavailable, Some("space_mismatch"));
    // the matching embedder still works
    assert_eq!(
        v.dense(&v.owner, None, 10, None).channel,
        DenseChannel::Dense
    );
}

#[test]
fn without_an_active_space_the_channel_is_unavailable_and_the_fallback_is_lexical() {
    let v = Vault::new();
    v.add("one", "lantern harbour compass");
    let none = v.dense(&v.owner, None, 10, None);
    assert_eq!(none.channel, DenseChannel::Unavailable);
    assert_eq!(none.unavailable, Some("no_active_space"));
    // a space that is only building is not active
    v.svc
        .index_create_space(&v.owner, &v.ws, Embedder::space(&*v.embedder))
        .unwrap();
    assert_eq!(
        v.dense(&v.owner, None, 10, None).unavailable,
        Some("no_active_space")
    );
    let fallback = v.dense_with(
        &v.owner,
        QUERY,
        None,
        10,
        None,
        &v.query,
        DenseFallback::Lexical,
    );
    assert_eq!(fallback.channel, DenseChannel::LexicalFallback);
    let lexical = v
        .svc
        .search(&v.owner, &v.ws, QUERY, None, Some(10), None)
        .unwrap();
    assert_eq!(fallback.page, lexical);
    assert!(!fallback.complete);
}

// ---------------------------------------------------------------- failures

struct Broken {
    spec: SpaceSpec,
    result: Result<Vec<f32>, EmbedError>,
    calls: AtomicUsize,
}

impl QueryEmbedder for Broken {
    fn space(&self) -> &SpaceSpec {
        &self.spec
    }
    fn embed_query(&self, _: &str, _: Duration) -> Result<Vec<f32>, EmbedError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.result.clone()
    }
}

#[test]
fn a_failed_or_unusable_query_embedding_falls_back_or_says_so_without_leaking() {
    let v = Vault::new();
    v.add("one", "lantern harbour compass");
    v.index();
    let spec = Embedder::space(&*v.embedder).clone();
    let cases: Vec<(&str, Result<Vec<f32>, EmbedError>)> = vec![
        (
            "inference_busy",
            Err(EmbedError {
                code: "inference_busy",
                retryable: true,
            }),
        ),
        (
            "model_integrity",
            Err(EmbedError {
                code: "model_integrity",
                retryable: false,
            }),
        ),
        ("query_vector_not_finite", Ok(vec![f32::NAN; DIM as usize])),
        ("query_vector_dimension", Ok(vec![1.0; DIM as usize + 1])),
        ("query_vector_zero", Ok(vec![0.0; DIM as usize])),
    ];
    for (code, result) in cases {
        let broken = Broken {
            spec: spec.clone(),
            result,
            calls: AtomicUsize::new(0),
        };
        let none = v.dense_with(
            &v.owner,
            QUERY,
            None,
            10,
            None,
            &broken,
            DenseFallback::None,
        );
        assert_eq!(
            (none.channel, none.unavailable, none.page.items.len()),
            (DenseChannel::Unavailable, Some(code), 0),
            "{code}"
        );
        let lexical = v.dense_with(
            &v.owner,
            QUERY,
            None,
            10,
            None,
            &broken,
            DenseFallback::Lexical,
        );
        assert_eq!(lexical.channel, DenseChannel::LexicalFallback, "{code}");
        assert_eq!(lexical.unavailable, Some(code));
        assert_eq!(lexical.page.items.len(), 1);
    }
}

#[test]
fn unusable_stored_vectors_are_rejected_not_scored() {
    let v = Vault::new();
    let titles_in: Vec<String> = (0..6).map(|i| format!("t{i}")).collect();
    for t in &titles_in {
        v.add(t, "lantern harbour compass");
    }
    v.index();
    // corrupt three eligible vectors by hand: wrong length, NaN components, a zero vector
    let nan: String = "0000C07F".repeat(DIM as usize);
    let zero: String = "00000000".repeat(DIM as usize);
    for (title, blob) in [("t0", "0102030405".to_string()), ("t1", nan), ("t2", zero)] {
        v.sql(&format!(
            "UPDATE memory_vectors SET vector = X'{blob}' WHERE memory_id = (SELECT memory_id FROM current_state WHERE title = '{title}')"
        ));
    }
    let got = v.dense(&v.owner, None, 10, None);
    assert_eq!(got.unusable_vectors, 3);
    assert!(
        !got.complete,
        "records without a usable vector make it incomplete"
    );
    let found: BTreeSet<String> = titles(&got).into_iter().collect();
    assert_eq!(
        found,
        ["t3", "t4", "t5"].iter().map(|s| s.to_string()).collect()
    );
    assert!(scores(&got).iter().all(|s| s.is_finite() && *s <= 1.0));
}

#[test]
fn authorization_comes_first_and_validation_does_not_embed() {
    let v = Vault::new();
    v.add("one", "lantern harbour compass");
    v.index();
    // an agent without a grant, and an unknown workspace: not found, and the model is never used
    let made = v
        .svc
        .create_principal(&v.owner, "stranger", PrincipalKind::Agent, false)
        .unwrap();
    let stranger = v.svc.authenticate(&made.token).unwrap();
    let before = v.embedder.calls();
    for ws in [v.ws.clone(), "ws_doesnotexist".to_string()] {
        let r = v.try_dense(
            &stranger,
            &ws,
            QUERY,
            None,
            10,
            None,
            &v.query,
            DenseFallback::Lexical,
        );
        assert!(
            matches!(r, Err(memory_core::ServiceError::NotFound)),
            "{r:?}"
        );
    }
    // invalid requests and empty queries do not embed either
    let bad = |limit: usize, cursor: Option<&str>, project: Option<&str>, q: &str| {
        v.try_dense(
            &v.owner,
            &v.ws,
            q,
            project,
            limit,
            cursor,
            &v.query,
            DenseFallback::None,
        )
    };
    assert!(bad(0, None, None, QUERY).is_err());
    assert!(bad(10, Some("x"), None, QUERY).is_err());
    assert!(bad(10, None, Some("proj_nope"), QUERY).is_err());
    assert!(bad(10, None, None, &"x".repeat(100_000)).is_err());
    let empty = bad(10, None, None, "   ").unwrap();
    assert!(empty.page.items.is_empty());
    assert_eq!(v.embedder.calls(), before, "the model was not used");
}

// ---------------------------------------------------------------- concurrent changes

#[test]
fn changes_between_the_request_and_the_snapshot_are_honoured() {
    let v = Arc::new(Vault::new());
    let (a, b, c, d) = (
        v.add("a", "lantern harbour compass"),
        v.add("b", "lantern harbour"),
        v.add("c", "lantern"),
        v.add("d", "compass"),
    );
    v.index();
    assert_eq!(titles(&v.dense(&v.agent, None, 10, None)).len(), 4);
    let hook = |f: Box<dyn Fn(&Vault) + Send + Sync>| {
        let inner = v.clone();
        let fired = Arc::new(AtomicUsize::new(0));
        v.store.read_hook().set(Some(Box::new(move || {
            if fired.fetch_add(1, Ordering::SeqCst) == 0 {
                f(&inner);
            }
        })));
    };
    // archived, redacted, made private and revised while the request is in flight
    hook(Box::new({
        let a = a.clone();
        move |v| v.archive(&a)
    }));
    let got = v.dense(&v.agent, None, 10, None);
    assert!(!titles(&got).contains(&"a".to_string()), "archived");
    hook(Box::new({
        let b = b.clone();
        move |v| v.redact(&b)
    }));
    let got = v.dense(&v.agent, None, 10, None);
    assert!(!titles(&got).contains(&"b".to_string()), "redacted");
    assert!(got.complete);
    hook(Box::new({
        let c = c.clone();
        move |v| {
            v.svc
                .set_sharing(&v.owner, &v.ws, &c, Privacy::LocalOnly)
                .unwrap();
        }
    }));
    let got = v.dense(&v.agent, None, 10, None);
    assert!(
        !titles(&got).contains(&"c".to_string()),
        "no longer shareable"
    );
    assert!(
        got.complete,
        "a record the agent may no longer see is not 'missing'"
    );
    hook(Box::new({
        let d = d.clone();
        move |v| v.revise(&d, "kettle tea")
    }));
    let got = v.dense(&v.agent, None, 10, None);
    assert!(
        !titles(&got).contains(&"d".to_string()),
        "revision without a vector is not scored"
    );
    assert!(!got.complete);
    v.store.read_hook().set(None);
}

#[test]
fn a_policy_change_during_a_dense_request_is_retried_and_then_refused() {
    let v = Arc::new(Vault::new());
    v.add("a", "lantern harbour compass");
    v.index();
    let calls = Arc::new(AtomicUsize::new(0));
    let arm = |flips: usize| {
        calls.store(0, Ordering::SeqCst);
        let (inner, calls) = (v.clone(), calls.clone());
        v.store.read_hook().set(Some(Box::new(move || {
            let n = calls.fetch_add(1, Ordering::SeqCst);
            if n < flips {
                let trust = if n % 2 == 0 { "trusted" } else { "external" };
                inner
                    .svc
                    .set_provider(&inner.owner, &inner.ws, "external", trust)
                    .unwrap();
            }
        })));
    };
    arm(1);
    assert_eq!(v.dense(&v.agent, None, 10, None).page.items.len(), 1);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        2,
        "one retry under the new policy"
    );
    v.store.read_hook().set(None);
    v.svc
        .set_provider(&v.owner, &v.ws, "external", "external")
        .unwrap();
    arm(usize::MAX);
    let refused = v
        .try_dense(
            &v.agent,
            &v.ws,
            QUERY,
            None,
            10,
            None,
            &v.query,
            DenseFallback::Lexical,
        )
        .unwrap_err();
    assert!(
        format!("{refused:?}").contains("POLICY_CHANGING"),
        "{refused:?}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    v.store.read_hook().set(None);
}

#[test]
fn a_provider_without_trust_gets_only_what_it_may_receive() {
    let v = Vault::new();
    v.add_to(&v.ws, None, "shared", "lantern harbour compass", true);
    v.add_to(&v.ws, None, "private", "lantern harbour compass", false);
    v.index();
    assert_eq!(titles(&v.dense(&v.agent, None, 10, None)), ["shared"]);
    let mut owner = titles(&v.dense(&v.owner, None, 10, None));
    owner.sort();
    assert_eq!(owner, ["private", "shared"]);
}

#[test]
fn a_multi_chunk_record_with_one_corrupted_chunk_is_scored_but_never_complete() {
    let v = Vault::new();
    let long_tail = format!("{} lantern harbour compass", "filler ".repeat(200));
    v.add("long", &long_tail);
    v.add("short", "lantern harbour compass");
    v.index();
    let clean = v.dense(&v.owner, None, 10, None);
    assert!(clean.complete && clean.unusable_vectors == 0);
    let chunks: i64 = v.sql_scalar(
        "SELECT COUNT(*) FROM memory_vectors WHERE memory_id = (SELECT memory_id FROM current_state WHERE title = 'long')",
    );
    assert!(chunks >= 2, "fixture must be multi-chunk, got {chunks}");
    // corrupt only the FIRST chunk of the multi-chunk record; the others stay valid
    v.sql(
        "UPDATE memory_vectors SET vector = X'0102030405' WHERE chunk = 0 AND memory_id = (SELECT memory_id FROM current_state WHERE title = 'long')",
    );
    let got = v.dense(&v.owner, None, 10, None);
    assert_eq!(got.unusable_vectors, 1);
    assert!(
        !got.complete,
        "a partly corrupted index must not claim to be complete"
    );
    assert!(
        titles(&got).contains(&"long".to_string()),
        "valid chunks still score the record"
    );
    assert_eq!(titles(&got).len(), 2);
}

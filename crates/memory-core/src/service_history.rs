//! WP-03 (M5-H, R-21): internal historical retrieval. Exact lexical search and an optional
//! graph-assisted Context Compiler compilation over ONE snapshot of `main` as of a commit, under
//! the CURRENT authorization and redaction. Internal and experimental: no adapter offers it;
//! the lexical present-state compiler stays the default. Dense retrieval is not used: there are
//! no revision-correct vectors for historical revisions, and current vectors are never used to
//! score another revision.

use super::*;
use crate::context::{
    COMPILER_VERSION, CompileSpec, DeliveryState, DepLink, Destination, ESTIMATOR, POLICY_VERSION,
    PackKind, Profile, Receipt, RetrievalBlock, Snapshot, estimate_tokens, render_items,
    review_allowance, select, wrap,
};
use crate::history::{
    Expansion, HistRecord, HistoricalRead, HistoricalSnapshot, HistoryCaps, HistoryLimits,
    MAX_EXPANSION_DEPTH, MAX_EXPANSION_EDGES, MAX_EXPANSION_NODES, canonical_validity, eligibility,
    expand,
};
use crate::search::{ProjectScope, query_clauses};
use crate::validity::Validity;
use std::collections::BTreeSet;

/// A historical search request.
#[derive(Clone, Debug)]
pub struct HistoricalQuery {
    pub query: String,
    /// `head`, a commit sequence, a commit id or a tag of `main`.
    pub as_of: String,
    pub project_id: Option<String>,
    pub limit: usize,
    /// Also rank records that were not current at that commit (shown as such).
    pub include_historical: bool,
    pub limits: HistoryLimits,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HistoricalHit {
    pub memory_id: String,
    /// The revision that existed at the commit (never a later one).
    pub rev: u64,
    pub title: String,
    pub content: String,
    pub project_id: Option<String>,
    /// As the reader may be shown it.
    pub validity: Validity,
    pub score: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct HistoricalSearch {
    /// The commit as the caller may be told it (see `GraphView::as_of_seq`).
    pub as_of_seq: Option<u64>,
    pub hits: Vec<HistoricalHit>,
    /// Records ranked: the WHOLE eligible universe of this reader at that commit (exact).
    pub ranked: usize,
}

/// Request-level limits of a historical graph expansion.
pub type HistoricalExpansion = Expansion;

/// How many times a historical read is taken again when the policy, the grant or a redaction
/// moved during it.
const HISTORY_TRIES: usize = 3;

/// One reader's view of a snapshot: what it may see, what it may use.
struct View {
    usable: BTreeSet<String>,
    /// Visible, not redacted, in the compiler's scope and with no hidden-caused validity: the
    /// records the compiler may be told about (and may report as excluded for a visible reason).
    reportable: BTreeSet<String>,
    /// Visible records and relations: the caller's limits are applied to these only.
    visible_records: usize,
    visible_relations: usize,
}

impl<S: Store> MemoryService<S> {
    /// The commit `as_of` names, and what the caller may be told about it. A restricted caller may
    /// name only a commit it may see (anything else is the same `NotFound` as an unknown one);
    /// for `head` it is told no number.
    fn resolve_history(
        &self,
        ws: &str,
        vis: &super::disclosure::Visibility<'_>,
        as_of: &str,
    ) -> Result<(u64, Option<u64>), E> {
        let seq = self
            .store
            .resolve_commit(ws, as_of)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        if vis.unrestricted() {
            return Ok((seq, Some(seq)));
        }
        if as_of == "head" {
            return Ok((seq, None));
        }
        let disclosed = match self.store.get_commit(ws, seq).map_err(map)? {
            Some(c) => self.commit_visible(vis, &c)?,
            None => false,
        };
        if !disclosed {
            return Err(E::NotFound);
        }
        Ok((seq, Some(seq)))
    }

    /// The caller's limits, applied to what it may see.
    fn within_limits(view: &View, limits: &HistoryLimits) -> Result<(), E> {
        for (what, n, limit) in [
            ("records", view.visible_records, limits.max_records),
            ("relations", view.visible_relations, limits.max_relations),
        ] {
            if n > limit {
                return Err(E::Blocked {
                    code: "HISTORY_LIMIT_EXCEEDED",
                    message: format!(
                        "more than {limit} {what} at that commit: the exact historical read was \
                         refused (nothing was truncated)"
                    ),
                    items: vec![format!("{what}_limit={limit}")],
                });
            }
        }
        Ok(())
    }

    /// Bounded by SERVER-FIXED caps only: a caller-chosen threshold applied to all records
    /// (hidden ones included) would let a restricted caller count hidden records. The caller's
    /// limits are applied to its own view ([`Self::within_limits`]).
    fn read_history(&self, ws: &str, seq: u64) -> Result<HistoricalSnapshot, E> {
        match self
            .store
            .historical_snapshot(ws, seq, &HistoryCaps::HARD)
            .map_err(map)?
        {
            HistoricalRead::Snapshot(s) => Ok(*s),
            HistoricalRead::TooLarge { what, limit } => Err(E::Blocked {
                code: "HISTORY_LIMIT_EXCEEDED",
                message: format!(
                    "the workspace had more than {limit} {what} at that commit: the exact \
                     historical read was refused (nothing was truncated)"
                ),
                items: vec![format!("{what}_limit={limit}")],
            }),
        }
    }

    /// The reader's view of a snapshot, from the snapshot's OWN policy (read in the same
    /// transaction): visibility, then canonical eligibility. A record whose caller-visible
    /// validity differs from its canonical validity (a hidden record caused a mark) is not
    /// usable: it is neither shown as current nor shown with a cause the reader may not see.
    fn history_view(
        &self,
        p: &Principal,
        snap: &HistoricalSnapshot,
        scope: ProjectScope,
        historical: bool,
        requested: Option<&str>,
    ) -> Result<(View, Destination), E> {
        // the destination rules of the present compiler: an unknown provider is refused, an agent
        // can only narrow its binding. What the DESTINATION may receive decides visibility, also
        // for a user: everything below (eligibility, statistics, expansion, pinned records,
        // dependencies) sees only that.
        let dest = super::m3::destination(p, &snap.policy, requested)?;
        let sees: BTreeSet<String> = snap
            .records
            .keys()
            .filter(|id| dest.permits(snap.policy.label(id)))
            .cloned()
            .collect();
        // the scopes of the present: search (`All` / `Only`) and the compiler (`Shared`)
        let in_scope = |r: &HistRecord| match &scope {
            ProjectScope::All => true,
            ProjectScope::Only(p) => r.project_id.as_deref() == Some(p.as_str()),
            ProjectScope::Shared(Some(p)) => {
                r.project_id.is_none() || r.project_id.as_deref() == Some(p.as_str())
            }
            ProjectScope::Shared(None) => r.project_id.is_none(),
        };
        let see = |id: &str| sees.contains(id);
        // a support may come from the record's own project or from the shared workspace
        let support_scope = |r: &HistRecord| match &scope {
            ProjectScope::All => true,
            ProjectScope::Only(p) | ProjectScope::Shared(Some(p)) => {
                r.project_id.is_none() || r.project_id.as_deref() == Some(p.as_str())
            }
            ProjectScope::Shared(None) => r.project_id.is_none(),
        };
        let elig = eligibility(snap, &see, &in_scope, &support_scope, historical);
        let honest = |id: &str| {
            let marks = &snap.records[id].marks;
            crate::graph::visible_validity(marks, &see) == canonical_validity(marks)
        };
        let reportable = snap
            .records
            .values()
            .filter(|r| see(&r.memory_id) && !r.redacted && support_scope(r))
            .map(|r| r.memory_id.clone())
            .filter(|id| honest(id))
            .collect();
        let visible_relations = snap
            .relations
            .iter()
            .filter(|r| see(&r.src) && see(&r.dst))
            .count();
        let visible_records = sees.len();
        let usable = elig
            .into_iter()
            .filter(|(_, e)| e.is_ok())
            .map(|(id, _)| id)
            .filter(|id| honest(id))
            .collect();
        Ok((
            View {
                usable,
                reportable,
                visible_records,
                visible_relations,
            },
            dest,
        ))
    }

    /// The snapshot's authorization is still the present one, and no record about to be
    /// returned was redacted meanwhile. Otherwise the read is taken again.
    fn history_still_valid(
        &self,
        p: &Principal,
        ws: &str,
        snap: &HistoricalSnapshot,
        returned: &[String],
    ) -> Result<bool, E> {
        self.access(p, ws, Need::Read)?;
        if !self
            .store
            .redaction_targets(ws, returned)
            .map_err(map)?
            .is_empty()
        {
            return Ok(false);
        }
        // read last: a policy change during any of the reads above is seen here
        let now = self.store.sharing_routes(ws).map_err(map)?;
        Ok(now.revision == snap.policy.revision)
    }

    /// Exact historical lexical search: BM25 computed over the reader's ELIGIBLE universe at the
    /// commit only (statistics, order and limit never see another record), ties broken by the
    /// newer revision and then the identifier.
    pub fn search_as_of(
        &self,
        p: &Principal,
        ws: &str,
        q: &HistoricalQuery,
    ) -> Result<HistoricalSearch, E> {
        self.access(p, ws, Need::Read)?;
        if q.query.trim().is_empty() || q.query.chars().count() > self.limits.max_query_chars {
            return Err(E::invalid("query", "1 to the maximum query length"));
        }
        if !(1..=100).contains(&q.limit) {
            return Err(E::invalid("limit", "1-100"));
        }
        self.project_in(ws, q.project_id.as_deref())?;
        let mut vis = self.visibility(p, ws)?;
        let (mut seq, mut disclosed) = self.resolve_history(ws, &vis, &q.as_of)?;
        for _ in 0..HISTORY_TRIES {
            let snap = self.read_history(ws, seq)?;
            let scope = q
                .project_id
                .clone()
                .map_or(ProjectScope::All, ProjectScope::Only);
            if vis.revision().is_some_and(|r| r != snap.policy.revision) {
                // the commit was judged visible under another policy revision: judge again
                vis = self.visibility(p, ws)?;
                (seq, disclosed) = self.resolve_history(ws, &vis, &q.as_of)?;
                continue;
            }
            let (view, _) = self.history_view(p, &snap, scope, q.include_historical, None)?;
            Self::within_limits(&view, &q.limits)?;
            let ranked = self.rank_history(ws, &snap, &view, &q.query)?;
            let hits: Vec<HistoricalHit> = ranked
                .iter()
                .take(q.limit)
                .map(|(id, score)| {
                    let r = &snap.records[id];
                    HistoricalHit {
                        memory_id: id.clone(),
                        rev: r.rev,
                        title: r.title.clone(),
                        content: r.content.clone(),
                        project_id: r.project_id.clone(),
                        validity: canonical_validity(&r.marks),
                        score: *score,
                    }
                })
                .collect();
            let ids: Vec<String> = hits.iter().map(|h| h.memory_id.clone()).collect();
            if self.history_still_valid(p, ws, &snap, &ids)? {
                return Ok(HistoricalSearch {
                    as_of_seq: disclosed,
                    hits,
                    ranked: view.usable.len(),
                });
            }
        }
        Err(E::Blocked {
            code: "POLICY_CHANGING",
            message: "the sharing policy or a redaction is changing: try again".into(),
            items: vec![],
        })
    }

    /// The same exact search over the effective state of a BRANCH (`q.as_of`: `head`, `base`, or
    /// a branch commit the caller may see). Main is never searched instead, and nothing is
    /// indexed.
    pub fn branch_search(
        &self,
        p: &Principal,
        ws: &str,
        branch: &str,
        q: &HistoricalQuery,
    ) -> Result<HistoricalSearch, E> {
        self.access(p, ws, Need::Read)?;
        if q.query.trim().is_empty() || q.query.chars().count() > self.limits.max_query_chars {
            return Err(E::invalid("query", "1 to the maximum query length"));
        }
        if !(1..=100).contains(&q.limit) {
            return Err(E::invalid("limit", "1-100"));
        }
        self.project_in(ws, q.project_id.as_deref())?;
        self.coherent(p, ws, || {
            let at = self.branch_at(p, ws, branch, &q.as_of)?;
            let (snap, _, reader) = self.branch_snapshot(p, ws, branch, at)?;
            let scope = q
                .project_id
                .clone()
                .map_or(ProjectScope::All, ProjectScope::Only);
            let (view, _) = self.history_view(p, &snap, scope, q.include_historical, None)?;
            Self::within_limits(&view, &q.limits)?;
            let hits: Vec<HistoricalHit> = self
                .rank_history(ws, &snap, &view, &q.query)?
                .into_iter()
                .take(q.limit)
                .map(|(id, score)| {
                    let r = &snap.records[&id];
                    HistoricalHit {
                        memory_id: id,
                        rev: r.rev,
                        title: r.title.clone(),
                        content: r.content.clone(),
                        project_id: r.project_id.clone(),
                        validity: canonical_validity(&r.marks),
                        score,
                    }
                })
                .collect();
            let ids: Vec<String> = hits.iter().map(|h| h.memory_id.clone()).collect();
            if !self.history_still_valid(p, ws, &snap, &ids)? {
                return Err(super::m3::stale());
            }
            Ok(HistoricalSearch {
                // a branch commit number, told only to a reader who may count them
                as_of_seq: reader.unrestricted().then_some(snap.id.seq),
                hits,
                ranked: view.usable.len(),
            })
        })
    }

    /// Matches among the usable records, best first.
    fn rank_history(
        &self,
        ws: &str,
        snap: &HistoricalSnapshot,
        view: &View,
        query: &str,
    ) -> Result<Vec<(String, f64)>, E> {
        let docs: Vec<(String, String, String)> = view
            .usable
            .iter()
            .map(|id| {
                let r = &snap.records[id];
                (id.clone(), r.title.clone(), r.content.clone())
            })
            .collect();
        let clauses = query_clauses(query, self.search);
        let scores = self
            .store
            .bm25_over(ws, snap.normalization, &docs, &clauses)
            .map_err(map)?;
        let mut ranked: Vec<(String, f64)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| {
                    snap.records[&b.0]
                        .commit_seq
                        .cmp(&snap.records[&a.0].commit_seq)
                })
                .then_with(|| a.0.cmp(&b.0))
        });
        Ok(ranked)
    }

    /// A Context Compiler package of the state of `main` at `as_of`, with optional bounded graph
    /// expansion of the lexical hits. Experimental and internal. The compiler's own selection,
    /// mandatory records, dependency closure, budget and firewall apply unchanged to records of
    /// that snapshot; a hidden, redacted or ineligible record is absent, never a cause. No delta:
    /// a base context is refused.
    pub fn compile_context_as_of(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
        as_of: &str,
        expansion: Option<&HistoricalExpansion>,
        limits: &HistoryLimits,
    ) -> Result<Compiled, E> {
        let started = std::time::Instant::now();
        self.settled(|| {
            self.compile_history_once(p, ws, input.clone(), as_of, expansion, limits, started)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn compile_history_once(
        &self,
        p: &Principal,
        ws: &str,
        input: CompileInput,
        as_of: &str,
        expansion: Option<&HistoricalExpansion>,
        limits: &HistoryLimits,
        started: std::time::Instant,
    ) -> Result<Compiled, E> {
        if input.base_context_id.is_some() {
            return Err(E::invalid(
                "base_context_id",
                "a historical compilation is always a full package",
            ));
        }
        if !matches!(input.profile, Profile::Task | Profile::Detailed) {
            return Err(E::invalid("profile", "task or detailed"));
        }
        if let Some(x) = expansion
            && (x.depth > MAX_EXPANSION_DEPTH
                || x.max_nodes > MAX_EXPANSION_NODES
                || x.max_edges > MAX_EXPANSION_EDGES
                || x.depth == 0)
        {
            return Err(E::invalid(
                "expansion",
                "depth 1-4, nodes <= 200, edges <= 2000",
            ));
        }
        let grant = self.access(p, ws, Need::Read)?;
        // before any content is read: a redaction applied later makes this package stale
        let redactions = self.store.redaction_count(ws).map_err(map)?;
        let session = self.own_session(p, ws, &input.session_id)?;
        self.project_in(ws, input.project_id.as_deref())?;
        let project = session.project_id.clone().or(input.project_id.clone());
        let query = input.query.clone().filter(|q| !q.trim().is_empty());
        if query
            .as_ref()
            .is_some_and(|q| q.chars().count() > self.limits.max_query_chars)
        {
            return Err(E::invalid("query", "too long"));
        }
        let budget = input
            .budget_tokens
            .unwrap_or_else(|| input.profile.default_budget());
        if !(50..=32_000).contains(&budget) {
            return Err(E::invalid("budget_tokens", "50-32000"));
        }
        let max_bytes = input.max_bytes.unwrap_or(crate::context::DEFAULT_MAX_BYTES);
        if !(256..=crate::context::HARD_MAX_BYTES).contains(&max_bytes) {
            return Err(E::invalid("max_bytes", "256-65536"));
        }
        let mut vis = self.visibility(p, ws)?;
        let (mut seq, mut disclosed) = self.resolve_history(ws, &vis, as_of)?;
        let historical = input.include_historical && input.profile == Profile::Detailed;
        for _ in 0..HISTORY_TRIES {
            let snap = self.read_history(ws, seq)?;
            if vis.revision().is_some_and(|r| r != snap.policy.revision) {
                vis = self.visibility(p, ws)?;
                (seq, disclosed) = self.resolve_history(ws, &vis, as_of)?;
                continue;
            }
            let (view, dest) = self.history_view(
                p,
                &snap,
                ProjectScope::Shared(project.clone()),
                historical,
                input.destination.as_deref(),
            )?;
            Self::within_limits(&view, limits)?;
            let hit_limit = if input.profile == Profile::Detailed {
                60
            } else {
                30
            };
            let hits: Vec<(String, f64)> = match &query {
                Some(q) => self
                    .rank_history(ws, &snap, &view, q)?
                    .into_iter()
                    .take(hit_limit)
                    .collect(),
                None => Vec::new(),
            };
            // graph expansion over USABLE records only: a hidden or ineligible record changes no
            // order, limit or result
            let expanded = expansion.map(|x| {
                let seeds: Vec<String> = hits.iter().map(|(id, _)| id.clone()).collect();
                let usable = |id: &str| view.usable.contains(id);
                expand(&snap.relations, &seeds, &usable, x)
            });
            let mut c = Snapshot {
                head_seq: seq,
                policy: snap.policy.clone(),
                ..Snapshot::default()
            };
            // the compiler sees every record it may report on, so a visible pinned record that is
            // archived, not current or without its support is EXCLUDED with that reason (and the
            // package is incomplete) instead of silently absent; only usable records are ranked.
            // A record whose problem has a hidden cause is not reportable: plain absence, or the
            // generic `required_support_unavailable` when its hidden support is missing.
            for id in &view.reportable {
                let r = &snap.records[id];
                c.records.insert(id.clone(), record_of(ws, r));
                c.order.insert(id.clone(), r.commit_seq as i64);
            }
            for rel in snap.relations.iter().filter(|r| r.kind.is_dependency()) {
                if view.reportable.contains(&rel.src) {
                    c.dependencies.push(DepLink {
                        src: rel.src.clone(),
                        dst: rel.dst.clone(),
                        kind: rel.kind,
                    });
                }
            }
            let floor = hits.iter().map(|(_, s)| *s).fold(f64::INFINITY, f64::min);
            for (id, s) in &hits {
                c.scores.insert(id.clone(), *s);
            }
            if let Some(e) = &expanded {
                // below every direct hit, in expansion order
                let base = if floor.is_finite() { floor } else { 1.0 };
                for (i, (id, _)) in e.order.iter().enumerate() {
                    if !c.scores.contains_key(id) {
                        c.scores.insert(id.clone(), base * 1e-3 / (2.0 + i as f64));
                        c.graph_expanded.insert(id.clone());
                    }
                }
            }
            let spec = CompileSpec {
                profile: input.profile,
                project_id: project.clone(),
                destination: dest.clone(),
                budget_tokens: budget,
                max_bytes,
                include_historical: input.include_historical,
                priorities: self.limits.priorities,
            };
            let selection = select(&spec, &c).map_err(|e| match e {
                crate::context::CompileError::BudgetInsufficient {
                    needed_tokens,
                    needed_bytes,
                } => E::Blocked {
                    code: "CONTEXT_BUDGET_INSUFFICIENT",
                    message: "mandatory context does not fit the budget: request a larger one"
                        .into(),
                    items: vec![
                        format!("needed_tokens={needed_tokens}"),
                        format!("needed_bytes={needed_bytes}"),
                    ],
                },
            })?;
            let allowance = review_allowance(budget, max_bytes);
            let (lines, detailed) = render_items(&selection.items, &c, allowance);
            let text = wrap(&lines);
            let ids: Vec<String> = selection
                .items
                .iter()
                .map(|i| i.memory_id.clone())
                .collect();
            if !self.history_still_valid(p, ws, &snap, &ids)? {
                continue;
            }
            let expansion_note = expanded.as_ref().map(|e| {
                let x = expansion.expect("expanded only with an expansion");
                let mut s = format!(
                    "depth={} nodes={} edges={}",
                    x.depth, x.max_nodes, x.max_edges
                );
                if let Some(t) = e.truncated {
                    s.push_str(&format!(" truncated={t}"));
                }
                s
            });
            let receipt = Receipt {
                workspace_id: ws.into(),
                id: crate::ids::new_id("ctx"),
                principal_id: p.id.clone(),
                session_id: session.id.clone(),
                epoch: session.epoch,
                state: DeliveryState::Compiled,
                kind: PackKind::Full,
                base_context_id: None,
                fallback_reason: None,
                profile: input.profile,
                destination: dest,
                project_id: project,
                query_sha256: query
                    .map(|q| crate::ids::sha256_hex(format!("{ws}\0{q}").as_bytes())),
                // exact and internal; what the caller is told is `snapshot_seq`
                head_seq: seq,
                policy_revision: snap.policy.revision,
                grant: super::m3::grant_label(grant),
                compiler_version: COMPILER_VERSION.into(),
                policy_version: POLICY_VERSION.into(),
                budget_tokens: budget,
                max_bytes,
                estimated_tokens: estimate_tokens(text.len()),
                estimator: ESTIMATOR.into(),
                bytes: text.len(),
                context_sha256: crate::ids::sha256_hex(text.as_bytes()),
                latency_us: started.elapsed().as_micros() as u64,
                complete: selection.complete
                    && detailed
                    && expanded.as_ref().is_none_or(|e| e.truncated.is_none()),
                items: selection.items,
                exclusions: selection.exclusions,
                delta: None,
                created_at_us: crate::time::now_us(),
                checkpoint_id: None,
                retrieval: Some(RetrievalBlock {
                    strategy: "historical".into(),
                    rule: "bm25-exact".into(),
                    requested_space: String::new(),
                    used_space: None,
                    k: 0,
                    depth: hit_limit,
                    evidence_share_milli: None,
                    identifier_protection: false,
                    dense_only_included: false,
                    lexical: "used".into(),
                    // no revision-correct vectors exist for historical revisions
                    dense: "unavailable".into(),
                    fallback_reason: None,
                    dense_complete: None,
                    abstained: None,
                    qualification: "keep-all-1".into(),
                    withheld: None,
                    snapshot_seq: disclosed,
                    expansion: expansion_note,
                }),
            };
            // the authorization of the package is decided HERE, in the writer's transaction
            self.save_receipt(
                &receipt,
                crate::inbox::ReceiptBasis {
                    grant,
                    session_state: session.state,
                    redactions,
                },
            )?;
            return Ok(Compiled {
                receipt,
                text,
                commit_seq: disclosed,
            });
        }
        Err(E::Blocked {
            code: "POLICY_CHANGING",
            message: "the sharing policy or a redaction is changing: try again".into(),
            items: vec![],
        })
    }
}

/// The record as the compiler sees it: the revision of the snapshot, its canonical validity.
fn record_of(ws: &str, r: &HistRecord) -> MemoryRecord {
    MemoryRecord {
        workspace_id: ws.into(),
        id: r.memory_id.clone(),
        rev: r.rev,
        body: RevisionBody {
            project_id: r.project_id.clone(),
            kind: r.kind,
            title: r.title.clone(),
            content: r.content.clone(),
            status: r.status,
            importance: r.importance,
            pinned: r.pinned,
            verification: r.verification,
            source_kind: r.source_kind,
            evidence: Vec::new(),
            valid_from: None,
            valid_to: None,
        },
        author: String::new(),
        author_kind: r.source_kind,
        created_at_us: 0,
        updated_at_us: 0,
        commit_id: String::new(),
        content_sha256: r.content_sha256.clone(),
        validity: canonical_validity(&r.marks),
        marks: Vec::new(),
        evidence_summary: Default::default(),
    }
}

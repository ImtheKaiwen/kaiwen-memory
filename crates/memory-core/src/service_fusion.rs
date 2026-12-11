//! M5-F (ADR-0050): experimental fusion of exact lexical and exact dense retrieval. Not wired into
//! any adapter and never the default; the Context Compiler does not use it.
//!
//! The order of work is that of dense search: authorize and decide visibility, embed the query,
//! then read BOTH rankings in ONE snapshot with the same eligibility, and compare the
//! sharing-policy revision of that snapshot with the one the visibility decision used.

use super::*;
use crate::dense::{DenseRead, QueryEmbedder, QueryVector};
use crate::fusion::{
    CANDIDATE_DEPTH, EVIDENCE_SHARE, Entry, RRF_K, contains_identifier, evidence_rrf, identifiers,
    protect_all_or_best, rrf,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionChannel {
    Fused,
    /// The dense ranking was unavailable or refused by policy: the ordinary lexical order.
    LexicalFallback,
}

/// What to do while some record the request may receive has no usable vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnIncompleteIndex {
    /// A record that is not indexed yet would be ranked below indexed ones: answer lexically.
    LexicalOnly,
    /// Fuse what there is and report `complete = false`. For experiments.
    Fuse,
}

/// Which lexical ranks count. Both are experiments.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FusionRule {
    /// Plain reciprocal rank fusion (ADR-0050): the experimental baseline.
    #[default]
    Plain,
    /// `evidence-1` (docs/M5-F2-EVIDENCE-RULE.md).
    LexicalEvidence,
}

#[derive(Clone, Copy, Debug)]
pub struct FusionOptions {
    pub rule: FusionRule,
    pub on_incomplete: OnIncompleteIndex,
    pub identifier_protection: bool,
    /// Bounds only the wait for the model (see [`QueryEmbedder`]).
    pub query_deadline: Duration,
}

impl Default for FusionOptions {
    fn default() -> Self {
        Self {
            rule: FusionRule::Plain,
            on_incomplete: OnIncompleteIndex::LexicalOnly,
            identifier_protection: true,
            query_deadline: Duration::from_secs(5),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FusedHit {
    pub record: MemoryRecord,
    /// The RRF score (not a similarity or a relevance).
    pub score: f64,
    pub lexical_rank: Option<usize>,
    pub dense_rank: Option<usize>,
    /// The lexical rank contributed to the score.
    pub lexical_counted: bool,
    /// Under `LexicalEvidence`: the IDF share of a lexical hit, from eligible records only.
    pub lexical_share: Option<f64>,
    pub protected: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct FusedSearchResult {
    pub channel: FusionChannel,
    pub hits: Vec<FusedHit>,
    /// Every record the request may receive has a usable vector in the space.
    pub complete: bool,
    /// Why the dense ranking was not used (a stable code).
    pub unavailable: Option<&'static str>,
    /// The embedding space of the query; one request never reads another.
    pub space_id: String,
}

impl<S: Store> MemoryService<S> {
    /// Experimental. The best `limit` (at most [`CANDIDATE_DEPTH`]) records by Reciprocal Rank
    /// Fusion of the BM25 and the exact cosine rankings. No pagination.
    #[allow(clippy::too_many_arguments)]
    pub fn search_fused(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project_id: Option<&str>,
        limit: Option<usize>,
        embedder: &dyn QueryEmbedder,
        options: FusionOptions,
    ) -> Result<FusedSearchResult, E> {
        let mut vis = self.visibility(p, ws)?;
        if query.chars().count() > self.limits.max_query_chars {
            return Err(E::invalid(
                "q",
                &format!("at most {} characters", self.limits.max_query_chars),
            ));
        }
        let limit = self.limit(limit)?;
        if limit > CANDIDATE_DEPTH {
            return Err(E::invalid("limit", &format!("1-{CANDIDATE_DEPTH}")));
        }
        if let Some(pid) = project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid("project", "unknown project in this workspace"));
        }
        let space = embedder.space();
        let space_id = space.id();
        let clauses = query_clauses(query, self.search);
        if query.trim().is_empty() {
            return Ok(FusedSearchResult {
                channel: FusionChannel::Fused,
                hits: vec![],
                complete: true,
                unavailable: None,
                space_id,
            });
        }
        let vector = embedder
            .embed_query(query, options.query_deadline)
            .map_err(|e| e.code)
            .and_then(|v| QueryVector::new(v, space.dimension).map_err(|e| e.code()));
        let vector = match vector {
            Ok(v) => v,
            Err(code) => {
                let page = self.search_filtered(
                    p,
                    ws,
                    query,
                    project_id,
                    ValidityFilter::Current,
                    Some(limit),
                    None,
                )?;
                return Ok(lexical_only(page.items, limit, code, space_id));
            }
        };

        let mut attempt = 0;
        let read = loop {
            attempt += 1;
            let eligibility = Eligibility {
                project: project_id.map_or(ProjectScope::All, |p| ProjectScope::Only(p.into())),
                min_privacy: vis.min_rank(),
                validity: ValidityFilter::Current.as_sql(),
                deliverable_supports: false,
            };
            let (read, revision) = self
                .store
                .hybrid_search(
                    ws,
                    &clauses,
                    &space_id,
                    &vector,
                    &eligibility,
                    CANDIDATE_DEPTH,
                )
                .map_err(map)?;
            if vis.revision().is_none_or(|r| r == revision) {
                break read;
            }
            if attempt == 3 {
                return Err(E::Blocked {
                    code: "POLICY_CHANGING",
                    message: "the sharing policy is changing: try again".into(),
                    items: vec![],
                });
            }
            vis = self.visibility(p, ws)?;
        };
        let shares = read.shares;
        let shown = |mut hits: Vec<SearchHit>| {
            for h in &mut hits {
                h.record = vis.record(h.record.clone());
            }
            hits
        };
        let lexical = shown(read.lexical);
        let dense = match read.dense {
            DenseRead::Unavailable(why) => {
                return Ok(lexical_only(lexical, limit, why.code(), space_id));
            }
            DenseRead::Ready(found) => found,
        };
        if !dense.complete && options.on_incomplete == OnIncompleteIndex::LexicalOnly {
            return Ok(lexical_only(
                lexical,
                limit,
                "dense_index_incomplete",
                space_id,
            ));
        }
        let complete = dense.complete;
        let dense = shown(dense.hits);

        let (fused, share_of) = fuse_hits(query, &lexical, &shares, &dense, &options)?;
        let mut records: BTreeMap<String, MemoryRecord> = dense
            .into_iter()
            .chain(lexical)
            .map(|h| (h.record.id.clone(), h.record))
            .collect();
        let hits = fused
            .into_iter()
            .take(limit)
            .filter_map(|f| {
                records.remove(&f.memory_id).map(|record| FusedHit {
                    record,
                    score: f.score,
                    lexical_rank: f.lexical_rank,
                    dense_rank: f.dense_rank,
                    lexical_counted: f.lexical_counted,
                    lexical_share: share_of.get(&f.memory_id).copied(),
                    protected: f.protected,
                })
            })
            .collect();
        Ok(FusedSearchResult {
            channel: FusionChannel::Fused,
            hits,
            complete,
            unavailable: None,
            space_id,
        })
    }
}

/// The lexical ranking, unchanged in order.
fn lexical_only(
    hits: Vec<SearchHit>,
    limit: usize,
    why: &'static str,
    space_id: String,
) -> FusedSearchResult {
    FusedSearchResult {
        channel: FusionChannel::LexicalFallback,
        hits: hits
            .into_iter()
            .take(limit)
            .enumerate()
            .map(|(i, h)| FusedHit {
                record: h.record,
                score: 1.0 / (RRF_K + (i + 1) as f64),
                lexical_rank: Some(i + 1),
                dense_rank: None,
                lexical_counted: true,
                lexical_share: None,
                protected: false,
            })
            .collect(),
        complete: false,
        unavailable: Some(why),
        space_id,
    }
}

/// Fuse two rankings of ONE read. Only what the recipient may receive is passed in. Returns the
/// fused order and, under the evidence rule, the lexical share of each lexical hit.
pub(crate) fn fuse_hits(
    query: &str,
    lexical: &[SearchHit],
    shares: &[f64],
    dense: &[SearchHit],
    options: &FusionOptions,
) -> Result<(Vec<crate::fusion::Fused>, BTreeMap<String, f64>), E> {
    // only what the recipient is shown is inspected
    let wanted = if options.identifier_protection {
        identifiers(query)
    } else {
        Vec::new()
    };
    let protected: BTreeSet<String> = match options.rule {
        FusionRule::Plain => lexical
            .iter()
            .filter(|h| {
                wanted.iter().any(|w| {
                    contains_identifier(&h.record.body.title, w)
                        || contains_identifier(&h.record.body.content, w)
                })
            })
            .map(|h| h.record.id.clone())
            .collect(),
        FusionRule::LexicalEvidence => {
            let texts: Vec<(&str, &str, &str)> = lexical
                .iter()
                .map(|h| {
                    let b = &h.record.body;
                    (h.record.id.as_str(), b.title.as_str(), b.content.as_str())
                })
                .collect();
            protect_all_or_best(&texts, &wanted)
        }
    };
    if shares.len() != lexical.len() {
        return Err(E::Internal("a lexical hit has no evidence share".into()));
    }
    let share_of: BTreeMap<String, f64> = match options.rule {
        FusionRule::Plain => BTreeMap::new(),
        FusionRule::LexicalEvidence => lexical
            .iter()
            .zip(shares)
            .map(|(h, s)| (h.record.id.clone(), *s))
            .collect(),
    };
    fn entries(hits: &[SearchHit]) -> Vec<Entry<'_>> {
        hits.iter()
            .map(|h| Entry {
                memory_id: &h.record.id,
                rev: h.record.rev,
            })
            .collect()
    }
    let (l, d) = (entries(lexical), entries(dense));
    let fused = match options.rule {
        FusionRule::Plain => rrf(&l, &d, &protected, RRF_K),
        FusionRule::LexicalEvidence => {
            let evidence: Vec<bool> = shares.iter().map(|s| *s >= EVIDENCE_SHARE).collect();
            evidence_rrf(&l, &d, &evidence, &protected, RRF_K)
        }
    }
    .map_err(|_| E::Internal("the two rankings disagree about the same snapshot".into()))?;
    Ok((fused, share_of))
}

// ------------------------------------------------------------------ Context Compiler (internal)

/// How a candidate that only the dense channel found is treated. No relevance threshold for a
/// dense-only candidate exists or is invented here (docs/M5-F2-RECEIPT-DESIGN.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DenseOnly {
    /// Not delivered: a candidate qualifies only through a counted lexical rank or identifier
    /// protection. The conservative default.
    #[default]
    Exclude,
    /// Delivered in fused order. For synthetic experiments only: nothing says a nearest neighbour
    /// is relevant.
    Include,
}

/// The experimental retrieval strategy of one compilation. Internal: no adapter offers it.
pub struct HybridCompile<'a> {
    pub embedder: &'a dyn QueryEmbedder,
    pub options: FusionOptions,
    pub dense_only: DenseOnly,
    /// The optional-candidate rejection rule (only `KeepAll` exists).
    pub qualification: &'a dyn crate::abstention::Rule,
}

/// One candidate that qualified (a counted lexical rank, identifier protection, or the synthetic
/// dense-only inclusion), in fused order.
pub(crate) struct Qualified {
    pub id: String,
    pub provenance: crate::context::Provenance,
    pub score: f64,
}

/// Fused candidates read for the compile eligibility, with the state they were read at. The
/// rejection rule has NOT run yet: it needs the compiler's snapshot to know which candidates are
/// mandatory (see [`MemoryService::qualify`]).
pub(crate) struct FusedRead {
    pub qualified: Vec<Qualified>,
    /// Every eligible record had a usable vector.
    pub complete: bool,
    /// `abstained` is not decided yet (`None`).
    pub block: crate::context::RetrievalBlock,
    pub head_seq: u64,
    pub revision: u64,
}

pub(crate) enum FusedAttempt {
    Fused(FusedRead),
    /// The answer is the lexical compilation; the block says why.
    Lexical(crate::context::RetrievalBlock),
}

fn rule_name(r: FusionRule) -> &'static str {
    match r {
        FusionRule::Plain => "plain-1",
        FusionRule::LexicalEvidence => "evidence-1",
    }
}

impl<S: Store> MemoryService<S> {
    fn retrieval_block(
        h: &HybridCompile<'_>,
        used_space: Option<String>,
        dense: &str,
        fallback: Option<&str>,
        complete: Option<bool>,
        abstained: Option<bool>,
    ) -> crate::context::RetrievalBlock {
        crate::context::RetrievalBlock {
            strategy: "fused".into(),
            rule: rule_name(h.options.rule).into(),
            requested_space: h.embedder.space().id(),
            used_space,
            k: RRF_K as u32,
            depth: CANDIDATE_DEPTH,
            evidence_share_milli: matches!(h.options.rule, FusionRule::LexicalEvidence)
                .then(|| (EVIDENCE_SHARE * 1000.0).round() as u32),
            identifier_protection: h.options.identifier_protection,
            dense_only_included: h.dense_only == DenseOnly::Include,
            lexical: "used".into(),
            dense: dense.into(),
            fallback_reason: fallback.map(str::to_string),
            dense_complete: complete,
            abstained,
            qualification: format!("{}-{}", h.qualification.id(), h.qualification.version()),
            withheld: None,
        }
    }

    /// Read both channels for the COMPILE eligibility in one read transaction, fuse them, keep the
    /// candidates that qualify and run the rejection rule. Nothing here sees a record the
    /// destination may not receive: the store applies the eligibility before any limit.
    pub(crate) fn fused_attempt(
        &self,
        ws: &str,
        query: &str,
        vector: &Result<QueryVector, &'static str>,
        h: &HybridCompile<'_>,
        eligibility: &Eligibility,
    ) -> Result<FusedAttempt, E> {
        let space_id = h.embedder.space().id();
        // a fallback is not an abstention: nothing was judged (`abstained` stays `None`)
        let lexical_fallback = |dense: &str, why: &str| {
            Ok(FusedAttempt::Lexical(Self::retrieval_block(
                h,
                None,
                dense,
                Some(why),
                Some(false),
                None,
            )))
        };
        let vector = match vector {
            Ok(v) => v,
            Err(code) => return lexical_fallback("unavailable", code),
        };
        let clauses = query_clauses(query, self.search);
        // a store failure of this experimental read is a lexical answer, not a failed compilation
        let Ok((read, revision)) = self.store.hybrid_search(
            ws,
            &clauses,
            &space_id,
            vector,
            eligibility,
            CANDIDATE_DEPTH,
        ) else {
            return lexical_fallback("unavailable", "retrieval_read_failed");
        };
        let dense = match read.dense {
            DenseRead::Unavailable(why) => return lexical_fallback("unavailable", why.code()),
            DenseRead::Ready(found) => found,
        };
        if !dense.complete && h.options.on_incomplete == OnIncompleteIndex::LexicalOnly {
            return lexical_fallback("incomplete_refused", "dense_index_incomplete");
        }
        let complete = dense.complete;
        let (fused, _) = fuse_hits(query, &read.lexical, &read.shares, &dense.hits, &h.options)?;
        let qualified = fused
            .into_iter()
            .filter(|f| h.dense_only == DenseOnly::Include || f.lexical_counted || f.protected)
            .map(|f| Qualified {
                provenance: crate::context::Provenance {
                    lexical_rank: f.lexical_rank,
                    dense_rank: f.dense_rank,
                    lexical_counted: f.lexical_counted,
                    protected: f.protected,
                },
                id: f.memory_id,
                score: f.score,
            })
            .collect();
        Ok(FusedAttempt::Fused(FusedRead {
            block: Self::retrieval_block(h, Some(space_id), "used", None, Some(complete), None),
            qualified,
            complete,
            head_seq: read.head_seq,
            revision,
        }))
    }

    /// Run the optional-candidate rejection rule on candidates of the SAME state as `snap`, with
    /// the roles the compiler's contract gives them (docs/M5-F3-ABSTENTION-CONTRACT.md):
    ///
    /// * a pinned candidate is **mandatory** and a support (transitively) of a pinned record is a
    ///   **dependency**: the rule never sees them as optional, so it cannot reject them, and they
    ///   never count for or against query-level abstention;
    /// * every other qualified candidate is **optional**. A support of an optional candidate stays
    ///   optional: if the rule rejected it, the compiler's dependency closure still brings it with
    ///   the record that needs it (judged with that record, not on its own relevance);
    /// * `abstained` is decided only for a **full** retrieval: `Some(true)` when no optional
    ///   candidate is left. Under partial retrieval nothing is judged and it is `None`, never "nothing
    ///   is relevant".
    ///
    /// Budget omission is decided later by the compiler and is not abstention.
    pub(crate) fn qualify(
        h: &HybridCompile<'_>,
        read: &FusedRead,
        snap: &crate::context::Snapshot,
    ) -> Result<(crate::context::FusedCandidates, Option<bool>), E> {
        use crate::abstention::{Candidate, Retrieval, Role, State, apply};
        let pinned = |id: &str| snap.records.get(id).is_some_and(|r| r.body.pinned);
        // supports of pinned records, transitively: delivered with them whatever retrieval says
        let mut supports: BTreeSet<&str> = BTreeSet::new();
        let mut stack: Vec<&str> = snap
            .records
            .values()
            .filter(|r| r.body.pinned)
            .map(|r| r.id.as_str())
            .collect();
        while let Some(cur) = stack.pop() {
            for d in snap
                .dependencies
                .iter()
                .filter(|d| d.kind.is_dependency() && d.src == cur)
            {
                if supports.insert(d.dst.as_str()) {
                    stack.push(d.dst.as_str());
                }
            }
        }
        let cands: Vec<Candidate> = read
            .qualified
            .iter()
            .enumerate()
            .map(|(i, q)| Candidate {
                id: q.id.clone(),
                role: if pinned(&q.id) {
                    Role::Mandatory
                } else if supports.contains(q.id.as_str()) {
                    Role::Dependency
                } else {
                    Role::Optional
                },
                score: q.score,
                rank: i + 1,
            })
            .collect();
        let space_id = h.embedder.space().id();
        let outcome = apply(
            h.qualification,
            &space_id,
            if read.complete {
                Retrieval::Full
            } else {
                Retrieval::Partial
            },
            &cands,
        )
        .map_err(|_| E::invalid("rule", "the rule's calibration belongs to another space"))?;
        let kept: BTreeSet<&str> = outcome.kept.iter().map(String::as_str).collect();
        let optional_kept = cands
            .iter()
            .filter(|c| c.role == Role::Optional && kept.contains(c.id.as_str()))
            .count();
        let abstained = match outcome.state {
            State::Applied => Some(optional_kept == 0),
            State::NotApplicable => None,
        };
        let order = read
            .qualified
            .iter()
            .filter(|q| kept.contains(q.id.as_str()))
            .map(|q| (q.id.clone(), q.provenance))
            .collect();
        Ok((crate::context::FusedCandidates { order }, abstained))
    }
}

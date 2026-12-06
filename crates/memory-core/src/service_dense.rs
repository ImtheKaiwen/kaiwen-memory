//! M5-D (ADR-0044): experimental exact dense search. Not wired into any adapter and never the
//! default: a caller must pass a [`QueryEmbedder`] explicitly. Lexical search is unchanged.
//!
//! The order of work is the disclosure order of lexical search: authorize and decide visibility
//! first, then embed the query, then read ONE snapshot in which the store applies the eligibility
//! before it scores anything, and finally compare the sharing-policy revision of that snapshot
//! with the one the visibility decision used.

use super::*;
use crate::dense::{DenseRead, QueryEmbedder, QueryVector, Unavailable};
use std::time::Duration;

/// Which channel produced the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DenseChannel {
    /// Exact cosine over the active embedding space.
    Dense,
    /// The dense channel was unavailable; the page is the ordinary lexical result.
    LexicalFallback,
    /// The dense channel was unavailable and no fallback was requested: the page is empty.
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenseFallback {
    Lexical,
    None,
}

#[derive(Clone, Copy, Debug)]
pub struct DenseOptions {
    pub fallback: DenseFallback,
    /// Longest the query may wait for the model (waiting for a background batch, loading it).
    pub query_deadline: Duration,
}

impl Default for DenseOptions {
    fn default() -> Self {
        Self {
            fallback: DenseFallback::Lexical,
            query_deadline: Duration::from_secs(5),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DenseSearchResult {
    pub channel: DenseChannel,
    pub page: Page<SearchHit>,
    /// Dense channel only: every record this request may receive has a usable vector. When false
    /// the results are a ranking of the indexed part only.
    pub complete: bool,
    /// Why the dense channel did not answer (a stable code), if it did not.
    pub unavailable: Option<&'static str>,
    /// Eligible vectors that were skipped as unusable.
    pub unusable_vectors: u64,
}

impl<S: Store> MemoryService<S> {
    /// Experimental. Ranks the records the principal may receive by the exact cosine similarity
    /// of their best chunk to the query, in the embedding space of `embedder`, which must be the
    /// workspace's active space. Equal scores: newest commit first, then identifier.
    #[allow(clippy::too_many_arguments)]
    pub fn search_dense(
        &self,
        p: &Principal,
        ws: &str,
        query: &str,
        project_id: Option<&str>,
        limit: Option<usize>,
        cursor: Option<&str>,
        embedder: &dyn QueryEmbedder,
        options: DenseOptions,
    ) -> Result<DenseSearchResult, E> {
        // authorization and visibility BEFORE anything else
        let mut vis = self.visibility(p, ws)?;
        if query.chars().count() > self.limits.max_query_chars {
            return Err(E::invalid(
                "q",
                &format!("at most {} characters", self.limits.max_query_chars),
            ));
        }
        let limit = self.limit(limit)?;
        let offset = match cursor {
            None => 0,
            Some(c) => c
                .parse::<usize>()
                .ok()
                .filter(|o| *o <= self.limits.max_search_offset)
                .ok_or_else(|| E::invalid("cursor", "invalid cursor"))?,
        };
        if let Some(pid) = project_id
            && (!is_valid_id(pid) || self.store.project(ws, pid).map_err(map)?.is_none())
        {
            return Err(E::invalid("project", "unknown project in this workspace"));
        }
        let empty = || Page {
            items: vec![],
            next_cursor: None,
        };
        if query.trim().is_empty() {
            return Ok(DenseSearchResult {
                channel: DenseChannel::Dense,
                page: empty(),
                complete: true,
                unavailable: None,
                unusable_vectors: 0,
            });
        }

        let unavailable = |this: &Self, why: Unavailable| -> Result<DenseSearchResult, E> {
            match options.fallback {
                DenseFallback::Lexical => {
                    let page = this.search_filtered(
                        p,
                        ws,
                        query,
                        project_id,
                        ValidityFilter::Current,
                        Some(limit),
                        cursor,
                    )?;
                    Ok(DenseSearchResult {
                        channel: DenseChannel::LexicalFallback,
                        page,
                        complete: false,
                        unavailable: Some(why.code()),
                        unusable_vectors: 0,
                    })
                }
                DenseFallback::None => Ok(DenseSearchResult {
                    channel: DenseChannel::Unavailable,
                    page: empty(),
                    complete: false,
                    unavailable: Some(why.code()),
                    unusable_vectors: 0,
                }),
            }
        };

        let space = embedder.space();
        let vector = match embedder.embed_query(query, options.query_deadline) {
            Ok(v) => v,
            Err(e) => return unavailable(self, Unavailable::QueryEmbedding(e.code)),
        };
        let vector = match QueryVector::new(vector, space.dimension) {
            Ok(v) => v,
            Err(e) => return unavailable(self, Unavailable::QueryEmbedding(e.code())),
        };
        let space_id = space.id();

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
                .dense_search(ws, &space_id, &vector, &eligibility, limit + 1, offset)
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
        let found = match read {
            DenseRead::Unavailable(why) => return unavailable(self, why),
            DenseRead::Ready(found) => found,
        };
        let mut hits = found.hits;
        for h in &mut hits {
            h.record = vis.record(h.record.clone());
        }
        let next_cursor = if hits.len() > limit {
            hits.truncate(limit);
            Some((offset + limit).to_string())
        } else {
            None
        };
        Ok(DenseSearchResult {
            channel: DenseChannel::Dense,
            page: Page {
                items: hits,
                next_cursor,
            },
            complete: found.complete,
            unavailable: None,
            unusable_vectors: found.unusable,
        })
    }
}

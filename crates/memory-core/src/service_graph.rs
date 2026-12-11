//! M5-H: the as-of graph read of the application service. Current authorization applies to a
//! historical query; only structure is returned (see [`crate::graph`]).

use super::*;
use crate::graph::{
    After, AsOfEdge, AsOfGraph, AsOfMark, EdgeScan, GraphQuery, GraphView, traverse,
};

struct StoreGraph<'a> {
    store: &'a dyn Store,
    ws: &'a str,
    seq: u64,
}

impl AsOfGraph for StoreGraph<'_> {
    fn rev_as_of(&self, id: &str) -> Result<Option<u64>, StoreError> {
        self.store.memory_rev_as_of(self.ws, id, self.seq)
    }
    fn archived_as_of(&self, id: &str) -> Result<bool, StoreError> {
        self.store.memory_archived_as_of(self.ws, id, self.seq)
    }
    fn marks_as_of(&self, id: &str) -> Result<Vec<AsOfMark>, StoreError> {
        self.store.memory_marks_as_of(self.ws, id, self.seq)
    }
    fn edges_as_of(
        &self,
        id: &str,
        scan: &EdgeScan,
        after: After,
        limit: usize,
    ) -> Result<Vec<AsOfEdge>, StoreError> {
        self.store
            .relations_as_of(self.ws, id, self.seq, scan, after, limit)
    }
}

/// How many of the newest commits are examined to find the last one a restricted caller may see.
const VISIBLE_COMMIT_SCAN: usize = 2_000;

impl<S: Store> MemoryService<S> {
    /// The relation graph around `seed` as it was at `as_of` (`head`, a sequence number, a commit
    /// id or a tag). An unknown, invisible or not-yet-existing seed is one and the same
    /// `NotFound`.
    pub fn graph_as_of(
        &self,
        p: &Principal,
        ws: &str,
        seed: &str,
        as_of: &str,
        query: &GraphQuery,
    ) -> Result<GraphView, E> {
        // The answer is computed under ONE sharing-policy revision (the visibility decision is
        // captured once). If the policy moved while the traversal ran, the answer may mix two
        // authorizations: it is discarded and recomputed, and after three tries the caller is
        // told to retry rather than given a mixed answer.
        for _ in 0..3 {
            let (view, used) = self.graph_as_of_once(p, ws, seed, as_of, query)?;
            if self.visibility(p, ws)?.revision() == used {
                return Ok(view);
            }
        }
        Err(E::Timeout)
    }

    fn graph_as_of_once(
        &self,
        p: &Principal,
        ws: &str,
        seed: &str,
        as_of: &str,
        query: &GraphQuery,
    ) -> Result<(GraphView, Option<u64>), E> {
        let vis = self.visibility(p, ws)?;
        let used = vis.revision();
        query.validate().map_err(|m| E::invalid("graph", &m))?;
        if !is_valid_id(seed) || !vis.sees(seed) {
            return Err(E::NotFound);
        }
        let seq = self
            .store
            .resolve_commit(ws, as_of)
            .map_err(map)?
            .ok_or(E::NotFound)?;
        // A restricted caller may name only commits it may see: otherwise commit numbers could be
        // probed to find where hidden records changed. `head` is the present state, not a probe.
        if !vis.unrestricted() && as_of != "head" {
            let disclosed = match self.store.get_commit(ws, seq).map_err(map)? {
                Some(c) => self.commit_visible(&vis, &c)?,
                None => false,
            };
            if !disclosed {
                return Err(E::NotFound);
            }
        }
        let g = StoreGraph {
            store: &*self.store as &dyn Store,
            ws,
            seq,
        };
        let Some(seed_rev) = g.rev_as_of(seed).map_err(map)? else {
            return Err(E::NotFound);
        };
        let mut view = traverse(&g, seq, seed, seed_rev, query, &|id| vis.sees(id)).map_err(map)?;
        if !vis.unrestricted() {
            // the real sequence number counts commits, hidden ones included: a restricted caller
            // is told the last commit it may see at or before the queried state (0: none within
            // the scan bound), never a number it could use to count hidden commits
            view.as_of_seq = self.last_visible_commit(ws, &vis, seq)?;
        }
        Ok((view, used))
    }

    /// The newest commit at or before `seq` that `vis` may see; 0 if there is none among the
    /// newest [`VISIBLE_COMMIT_SCAN`] commits.
    fn last_visible_commit(
        &self,
        ws: &str,
        vis: &crate::service::disclosure::Visibility<'_>,
        seq: u64,
    ) -> Result<u64, E> {
        let mut before = seq.checked_add(1);
        let mut scanned = 0;
        while scanned < VISIBLE_COMMIT_SCAN {
            let page = self
                .store
                .list_commits(ws, None, before, 100)
                .map_err(map)?;
            if page.is_empty() {
                return Ok(0);
            }
            scanned += page.len();
            for c in &page {
                if self.commit_visible(vis, c)? {
                    return Ok(c.commit.seq);
                }
            }
            before = page.last().map(|c| c.commit.seq);
        }
        Ok(0)
    }
}

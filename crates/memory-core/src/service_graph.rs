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
        let vis = self.visibility(p, ws)?;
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
        traverse(&g, seq, seed, seed_rev, query, &|id| vis.sees(id)).map_err(map)
    }
}

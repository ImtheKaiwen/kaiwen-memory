#![allow(dead_code)]
//! Helpers of the branch and merge tests (WP-04). Synthetic data only.

use crate::dense_common::Vault;
use memory_core::history::HistoryLimits;
use memory_core::inbox::RedactionRequest;
use memory_core::merge::{Conflict, Decision, Side};
use memory_core::model::*;
use memory_core::validity::RelationKind;
use memory_core::*;
use memory_storage::{SqliteStore, StoreOptions, VaultConfig};
use std::path::Path;
use std::sync::Arc;

pub struct Work<'a> {
    pub v: &'a Vault,
}

impl<'a> Work<'a> {
    pub fn new(v: &'a Vault, _name: &str) -> Self {
        Self { v }
    }
    pub fn fork(&self, p: &Principal, name: &str) -> String {
        self.v.svc.create_branch(p, &self.v.ws, name).unwrap().id
    }
    pub fn create(&self, p: &Principal, b: &str, title: &str, content: &str) -> String {
        self.v
            .svc
            .branch_create_memory(p, &self.v.ws, b, new(title, content), None)
            .unwrap()
            .memory_id
            .unwrap()
    }
    pub fn update(
        &self,
        p: &Principal,
        b: &str,
        id: &str,
        rev: u64,
        content: &str,
    ) -> BranchWritten {
        self.v
            .svc
            .branch_update_memory(p, &self.v.ws, b, id, patch(rev, content), None)
            .unwrap()
    }
    pub fn relate(&self, p: &Principal, b: &str, kind: RelationKind, src: &str, dst: &str) {
        self.v
            .svc
            .branch_add_relation(
                p,
                &self.v.ws,
                b,
                RelationInput {
                    kind,
                    src: src.into(),
                    dst: dst.into(),
                    track: Track::Revision,
                },
                None,
            )
            .unwrap();
    }
    pub fn depends(&self, p: &Principal, b: &str, src: &str, dst: &str) {
        self.relate(p, b, RelationKind::DependsOn, src, dst);
    }
}

pub fn new(title: &str, content: &str) -> NewMemory {
    NewMemory {
        title: title.into(),
        content: content.into(),
        ..Default::default()
    }
}

pub fn patch(rev: u64, content: &str) -> MemoryPatch {
    MemoryPatch {
        expected_revision: rev,
        content: Some(content.into()),
        ..Default::default()
    }
}

/// A workspace-level, shareable record of main.
pub fn shared(v: &Vault, title: &str, content: &str) -> String {
    v.add_to(&v.ws, None, title, content, true)
}

/// A shareable decision of the owner (protected from agents).
pub fn decision(v: &Vault, title: &str, content: &str) -> String {
    let id = v
        .svc
        .create_memory(
            &v.owner,
            &v.ws,
            NewMemory {
                kind: Some(MemoryKind::Decision),
                ..new(title, content)
            },
            None,
        )
        .unwrap()
        .value
        .id;
    v.svc
        .set_sharing(&v.owner, &v.ws, &id, memory_core::event::Privacy::Shareable)
        .unwrap();
    id
}

pub fn main_head(v: &Vault) -> u64 {
    v.sql_scalar(&format!(
        "SELECT commit_head FROM workspaces WHERE id = '{}'",
        v.ws
    )) as u64
}

pub fn raw(v: &Vault, q: &str) -> rusqlite::Result<usize> {
    rusqlite::Connection::open(v.dir.path().join("vault.db"))
        .unwrap()
        .execute(q, [])
}

pub fn code(e: &ServiceError) -> &'static str {
    match e {
        ServiceError::Blocked { code, .. } => code,
        _ => "",
    }
}

pub fn items(v: &Vault, p: &Principal, b: &str, at: &str) -> Vec<BranchItem> {
    v.svc.branch_memories(p, &v.ws, b, Some(at)).unwrap()
}

pub fn search(v: &Vault, p: &Principal, b: &str, q: &str, at: &str) -> Vec<(String, f64)> {
    v.svc
        .branch_search(
            p,
            &v.ws,
            b,
            &HistoricalQuery {
                query: q.into(),
                as_of: at.into(),
                project_id: None,
                limit: 50,
                include_historical: false,
                limits: HistoryLimits::default(),
            },
        )
        .unwrap()
        .hits
        .into_iter()
        .map(|h| (h.memory_id, h.score))
        .collect()
}

pub fn token(v: &Vault, b: &str, pick: Option<&str>) -> String {
    v.svc
        .merge_preview(&v.owner, &v.ws, b, pick)
        .unwrap()
        .token
        .unwrap()
}

pub fn merge(v: &Vault, b: &str) -> MergeApplied {
    let t = token(v, b, None);
    v.svc
        .apply_merge(&v.owner, &v.ws, b, None, &t, None, None)
        .unwrap()
}

pub fn decide(v: &Vault, b: &str, c: &Conflict, side: Side, value: Option<serde_json::Value>) {
    v.svc
        .decide_conflict(
            &v.owner,
            &v.ws,
            b,
            None,
            &c.id,
            &c.basis,
            Decision { side, value },
        )
        .unwrap();
}

pub fn redact(v: &Vault, ids: &[&str]) {
    let r = RedactionRequest {
        memory_ids: ids.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let (plan, _) = v.svc.redact(&v.owner, &v.ws, r.clone(), None).unwrap();
    v.svc.redact(&v.owner, &v.ws, r, Some(&plan.token)).unwrap();
}

/// `table.column` of every stored value that contains `needle`.
pub fn copies(db: &Path, needle: &str) -> Vec<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = std::collections::BTreeSet::new();
    for t in tables {
        let Ok(mut st) = c.prepare(&format!("SELECT * FROM \"{t}\"")) else {
            continue;
        };
        let cols: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
        let mut rows = st.query([]).unwrap();
        while let Some(r) = rows.next().unwrap() {
            for (i, col) in cols.iter().enumerate() {
                let hit = match r.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => b
                        .windows(needle.len())
                        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes())),
                    _ => false,
                };
                if hit {
                    out.insert(format!("{t}.{col}"));
                }
            }
        }
    }
    out.into_iter().collect()
}

/// Everything a branch write or a merge could leave behind, as one value.
pub fn fingerprint(v: &Vault) -> Vec<(String, i64)> {
    let mut out: Vec<(String, i64)> = [
        "commits",
        "memories",
        "memory_revisions",
        "relations",
        "validity_marks",
        "evidence",
        "sharing_policy",
        "operations",
        "branches",
        "branch_commits",
        "branch_memories",
        "branch_revisions",
        "branch_relations",
        "branch_relation_removals",
        "branch_marks",
        "branch_commit_memories",
        "branch_operations",
        "merge_parents",
        "merge_conflicts",
    ]
    .iter()
    .map(|t| {
        (
            t.to_string(),
            v.sql_scalar(&format!("SELECT COUNT(*) FROM {t}")),
        )
    })
    .collect();
    for q in [
        "SELECT COALESCE(SUM(head_seq), 0) FROM branches",
        "SELECT COUNT(*) FROM branches WHERE state = 'open'",
        "SELECT COUNT(*) FROM merge_conflicts WHERE state = 'open'",
        "SELECT SUM(commit_head) FROM workspaces",
        "SELECT COALESCE(SUM(rev), 0) FROM current_state",
    ] {
        out.push((q.to_string(), v.sql_scalar(q)));
    }
    out
}

/// Holds the writer, queues `first` and then `second` (whose service-side checks therefore still
/// see the state before `first`), and lets the writer go. Returns the second answer.
pub fn in_order<T: Send>(
    v: &Vault,
    first: impl FnOnce() + Send,
    second: impl FnOnce() -> T + Send,
) -> T {
    in_order_seen(v, first, second).0
}

/// [`in_order`], with the command names of every transaction the writer ran.
pub fn in_order_seen<T: Send>(
    v: &Vault,
    first: impl FnOnce() + Send,
    second: impl FnOnce() -> T + Send,
) -> (T, Vec<Vec<&'static str>>) {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    use std::sync::mpsc::channel;
    let (held, is_held) = channel();
    let (release, released) = channel::<()>();
    let mut once = true;
    v.store.group_hook().set(Some(Box::new(move |names| {
        log.lock().unwrap().push(names.to_vec());
        if std::mem::take(&mut once) {
            held.send(()).unwrap();
            let _ = released.recv();
        }
    })));
    let queued = |n: usize| -> bool {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        while v.store.group_hook().queued() < n {
            if std::time::Instant::now() > until {
                return false;
            }
            std::thread::yield_now();
        }
        true
    };
    let start = v.store.group_hook().queued();
    let out = std::thread::scope(|s| {
        s.spawn(|| v.svc.create_project(&v.owner, &v.ws, "holds the writer"));
        is_held.recv().unwrap();
        s.spawn(first);
        let a = queued(start + 2);
        let second = s.spawn(second);
        let b = queued(start + 3);
        let _ = release.send(());
        assert!(a && b, "a command was never queued");
        second.join().unwrap()
    });
    v.store.group_hook().set(None);
    let groups = seen.lock().unwrap().clone();
    (out, groups)
}

pub fn reopen(v: &Vault) -> (Arc<SqliteStore>, MemoryService<SqliteStore>) {
    v.store.close();
    let cfg = VaultConfig::default();
    let store =
        Arc::new(SqliteStore::open(StoreOptions::new(v.dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(
        store.clone(),
        Limits::default(),
        cfg.search_config().unwrap(),
    );
    (store, svc)
}

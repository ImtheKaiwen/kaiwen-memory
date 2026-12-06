//! Backup/restore verification. Spike code.
//!
//! The history tables are immutable, so a backup taken at snapshot boundary `H` (its head
//! commit) must be *exactly* the live database restricted to `commit_seq <= H`. Writes that
//! committed after `H` are reported separately and are never expected in the backup.

use crate::model::{Change, StoreError, WriteRequest, sha256_hex};
use crate::store::{Reader, Store, StoreConfig};
use rusqlite::{Connection, OpenFlags, params};
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub memories: u64,
    pub revisions: u64,
    pub commits: u64,
    pub commit_changes: u64,
    pub operations: u64,
    pub current_state: u64,
}

#[derive(Clone, Debug, Default)]
pub struct BackupVerification {
    /// Head commit of the backup = snapshot boundary.
    pub boundary_head: u64,
    pub backup: Counts,
    /// Live database restricted to `commit_seq <= boundary_head`.
    pub live_prefix: Counts,
    pub live_head_at_verify: u64,
    /// Commits / revisions that exist only in the live database (after the boundary).
    pub commits_after_boundary: u64,
    pub revisions_after_boundary: u64,
    /// Records whose projection moved on after the boundary (expected to differ).
    pub projections_changed_after_boundary: u64,
    /// Anything listed here is a verification FAILURE.
    pub problems: Vec<String>,
    pub idempotency_probed: u64,
    pub idempotency_enforced: u64,
    /// Probes that did not end in `IdempotencyMismatch`: what happened instead.
    pub idempotency_unexpected: Vec<String>,
}

impl BackupVerification {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
            && self.backup == self.live_prefix
            && self.idempotency_probed == self.idempotency_enforced
    }
}

fn count(c: &Connection, sql: &str, h: i64) -> Result<u64, StoreError> {
    Ok(c.query_row(sql, params![h], |r| r.get::<_, i64>(0))? as u64)
}

/// Verify a restored/backup file against the live database it was taken from.
/// `backup` is opened read-only; `live` is only read (attached read-only).
pub fn verify_backup(live: &Path, backup: &Path) -> Result<BackupVerification, StoreError> {
    let mut v = BackupVerification::default();
    let cfg = StoreConfig::default();

    // 1. Internal consistency of the backup itself.
    let mut rb = Reader::open(backup, &cfg)?;
    let rep = rb.snapshot_check()?;
    v.boundary_head = rep.head_seq;
    v.problems.extend(rep.violations.iter().cloned());
    v.problems.extend(rb.integrity_problems()?);
    let h = rep.head_seq as i64;
    let b = rb.connection();
    v.backup = Counts {
        memories: count(b, "SELECT COUNT(*) FROM memories WHERE ?1 >= 0", h)?,
        revisions: count(b, "SELECT COUNT(*) FROM memory_revisions WHERE ?1 >= 0", h)?,
        commits: count(b, "SELECT COUNT(*) FROM commits WHERE ?1 >= 0", h)?,
        commit_changes: count(b, "SELECT COUNT(*) FROM commit_changes WHERE ?1 >= 0", h)?,
        operations: count(b, "SELECT COUNT(*) FROM operations WHERE ?1 >= 0", h)?,
        current_state: count(b, "SELECT COUNT(*) FROM current_state WHERE ?1 >= 0", h)?,
    };
    // content really hashes to the stored digest (revisions and projection)
    for (table, key) in [
        ("memory_revisions", "workspace, memory_id, rev"),
        ("current_state", "workspace, memory_id"),
    ] {
        let mut st = b.prepare(&format!(
            "SELECT {key}, content, content_sha256 FROM {table}"
        ))?;
        let mut rows = st.query([])?;
        let mut bad = 0u64;
        while let Some(r) = rows.next()? {
            let n = r.as_ref().column_count();
            let content: String = r.get(n - 2)?;
            let sha: String = r.get(n - 1)?;
            if sha256_hex(&content) != sha {
                bad += 1;
            }
        }
        if bad > 0 {
            v.problems.push(format!(
                "{table}: {bad} rows whose content does not match content_sha256"
            ));
        }
    }

    // 2. Exact prefix relationship with the live database (read-only, one snapshot).
    let conn = Connection::open_with_flags(
        backup,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(30))?;
    conn.execute(
        "ATTACH DATABASE ?1 AS live",
        [live.to_string_lossy().as_ref()],
    )?;
    conn.execute_batch("BEGIN")?;
    let live_cnt = |sql: &str| count(&conn, sql, h);
    v.live_head_at_verify = live_cnt("SELECT COALESCE(MAX(seq),0) + ?1 * 0 FROM live.commits")?;
    v.commits_after_boundary = v.live_head_at_verify.saturating_sub(h as u64);
    v.live_prefix = Counts {
        memories: live_cnt("SELECT COUNT(*) FROM live.memories WHERE created_commit_seq <= ?1")?,
        revisions: live_cnt("SELECT COUNT(*) FROM live.memory_revisions WHERE commit_seq <= ?1")?,
        commits: live_cnt("SELECT COUNT(*) FROM live.commits WHERE seq <= ?1")?,
        commit_changes: live_cnt(
            "SELECT COUNT(*) FROM live.commit_changes WHERE commit_seq <= ?1",
        )?,
        operations: live_cnt("SELECT COUNT(*) FROM live.operations WHERE commit_seq <= ?1")?,
        // projections cannot be compared by count at the boundary; use the memory count
        current_state: live_cnt(
            "SELECT COUNT(*) FROM live.memories WHERE created_commit_seq <= ?1",
        )?,
    };
    v.revisions_after_boundary =
        live_cnt("SELECT COUNT(*) FROM live.memory_revisions WHERE commit_seq > ?1")?;
    v.projections_changed_after_boundary =
        live_cnt("SELECT COUNT(*) FROM live.current_state WHERE commit_seq > ?1")?;

    // Row-level, both directions (EXCEPT). Content is compared through its SHA-256 (checked
    // against the content above) to keep the comparison cheap.
    let pairs: &[(&str, &str, &str)] = &[
        (
            "memories",
            "SELECT workspace, memory_id, created_commit_seq FROM {s}.memories",
            "created_commit_seq <= ?1",
        ),
        (
            "commits",
            "SELECT seq, parent_seq, workspace, principal, author, message, created_at_us FROM {s}.commits",
            "seq <= ?1",
        ),
        (
            "memory_revisions",
            "SELECT workspace, memory_id, rev, commit_seq, author, content_sha256, recorded_at_us FROM {s}.memory_revisions",
            "commit_seq <= ?1",
        ),
        (
            "commit_changes",
            "SELECT commit_seq, workspace, memory_id, op, before_rev, after_rev FROM {s}.commit_changes",
            "commit_seq <= ?1",
        ),
        (
            "operations",
            "SELECT workspace, principal, idempotency_key, digest, commit_seq, result_json, created_at_us FROM {s}.operations",
            "commit_seq <= ?1",
        ),
    ];
    for (name, select, filter) in pairs {
        let main = select.replace("{s}", "main");
        let live_sel = format!(
            "SELECT * FROM ({}) WHERE {filter}",
            select.replace("{s}", "live")
        );
        for (l, r, dir) in [
            (&main, &live_sel, "backup-only"),
            (&live_sel, &main, "live-only"),
        ] {
            let sql = format!("SELECT COUNT(*) FROM ({l} EXCEPT {r})");
            let n = conn.query_row(&sql, params![h], |x| x.get::<_, i64>(0))?;
            if n != 0 {
                v.problems
                    .push(format!("{name}: {n} {dir} rows differ within the boundary"));
            }
        }
    }
    // projection rows the live database has NOT touched since the boundary must be identical
    let n = conn.query_row(
        "SELECT COUNT(*) FROM main.current_state b JOIN live.current_state l USING (workspace, memory_id)
         WHERE l.commit_seq <= ?1
           AND (b.rev != l.rev OR b.commit_seq != l.commit_seq OR b.content_sha256 != l.content_sha256)",
        params![h],
        |x| x.get::<_, i64>(0),
    )?;
    if n != 0 {
        v.problems.push(format!(
            "current_state: {n} projections differ from live although unchanged since the boundary"
        ));
    }
    conn.execute_batch("COMMIT")?;
    Ok(v)
}

/// Prove that restored idempotency records are *enforced*: re-submitting a sampled key with a
/// different payload must be rejected as `IdempotencyMismatch`. `restored` must be a COPY of
/// the backup (this opens it read-write; nothing is committed because every probe is rejected).
pub fn probe_idempotency(
    restored: &Path,
    sample: usize,
    v: &mut BackupVerification,
) -> Result<(), StoreError> {
    let keys: Vec<(String, String, String)> = {
        let r = Reader::open(restored, &StoreConfig::default())?;
        let total: i64 = r
            .connection()
            .query_row("SELECT COUNT(*) FROM operations", [], |x| x.get(0))?;
        let step = (total as usize / sample.max(1)).max(1);
        let mut st = r.connection().prepare(
            "SELECT workspace, principal, idempotency_key FROM operations WHERE commit_seq % ?1 = 0 ORDER BY commit_seq LIMIT ?2",
        )?;
        st.query_map(params![step as i64, sample as i64], |x| {
            Ok((x.get(0)?, x.get(1)?, x.get(2)?))
        })?
        .collect::<Result<_, _>>()?
    };
    if keys.len() < sample {
        // too few operations to draw the sample from: say so, do not probe fewer silently
        v.problems.push(format!(
            "idempotency probe needs {sample} recorded operations, the backup holds {}",
            keys.len()
        ));
    }
    let store = Store::open(restored, StoreConfig::default())?;
    for (workspace, principal, key) in keys {
        v.idempotency_probed += 1;
        let req = WriteRequest {
            principal,
            idempotency_key: key,
            workspace,
            author: "probe".into(),
            message: "idempotency probe with a payload that cannot match".into(),
            changes: vec![Change {
                memory_id: "probe-never-created".into(),
                expected_rev: None,
                content: "probe".into(),
            }],
        };
        let (ws, pr, ik) = (
            req.workspace.clone(),
            req.principal.clone(),
            req.idempotency_key.clone(),
        );
        match store.write(req, Duration::from_secs(30)) {
            Err(StoreError::IdempotencyMismatch) => v.idempotency_enforced += 1,
            other => v
                .idempotency_unexpected
                .push(format!("{ws}/{pr}/{ik}: {other:?}")),
        }
    }
    Ok(())
}

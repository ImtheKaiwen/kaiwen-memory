//! Owner-controlled lineage and anchor transitions (ADR-0053): authority selection, anchor
//! re-establishment, extra anchor locations and adoption of a restored lineage.
//!
//! Every function here takes the vault's daemon ownership lock (an administrative command with the
//! vault directory, run while the daemon is stopped) and none is reachable over HTTP: an agent
//! credential can neither select, re-establish nor adopt. Each one verifies before it writes and
//! records its transition in the ledger (anchored) and in the database.

use crate::anchor::{
    self, ANCHOR_FORMAT, AUTHORITY_FORMAT, AnchorFault, AnchorRecord, AnchorState, Assessment,
    Authority, AuthorityState, Identity,
};
use crate::ledger::{self, Body, Ledger, Receipt};
use crate::migrate::db_err;
use crate::vault::{self, VaultPaths};
use memory_core::StoreError;
use memory_core::ids::new_id;
use memory_core::time::now_us;
use rusqlite::{Connection, params};
use serde::Serialize;
use std::path::{Path, PathBuf};

fn blocked(code: &'static str, message: impl Into<String>) -> StoreError {
    let message = message.into();
    StoreError::Blocked {
        code,
        message: format!("{code}: {message}"),
        items: Vec::new(),
    }
}

/// An opened vault for an owner transition: its daemon lock, a writable connection, its identity.
struct Owned {
    _lock: std::fs::File,
    paths: VaultPaths,
    conn: Connection,
    id: Identity,
}

fn own(dir: &Path) -> Result<Owned, StoreError> {
    let paths = VaultPaths::new(dir);
    vault::refuse_interrupted_restore(&paths)?;
    if !paths.db().is_file() {
        return Err(StoreError::Invalid(format!(
            "no vault at {}",
            dir.display()
        )));
    }
    let lock = vault::acquire_daemon_lock(&paths)?;
    let conn = Connection::open(paths.db()).map_err(db_err)?;
    vault::apply_pragmas(&conn, std::time::Duration::from_secs(5), false)?;
    if crate::migrate::current_version(&conn)? != crate::migrate::latest() {
        return Err(StoreError::Invalid(
            "the vault has not been started with this version yet: start it once (it upgrades the schema and records its lineage)".into(),
        ));
    }
    let id = anchor::identity(&conn)?.ok_or_else(|| {
        StoreError::Invalid(
            "the vault has no lineage identity yet: start it once with this version".into(),
        )
    })?;
    Ok(Owned {
        _lock: lock,
        paths,
        conn,
        id,
    })
}

fn read_ledger(dir: &Path, vault_id: &str) -> Result<Ledger, StoreError> {
    Ok(ledger::read_file(&ledger::ledger_path(dir), vault_id)?
        .unwrap_or_else(|| Ledger::new(vault_id)))
}

/// Append records, write the ledger and move the anchor over them; mirror them in the database.
fn record(o: &Owned, l: &mut Ledger, bodies: Vec<Body>) -> Result<(), StoreError> {
    for b in bodies {
        l.append(b);
    }
    ledger::write_ledger(&o.paths.dir, l)?;
    anchor::advance(&o.conn, &o.paths.dir, l);
    mirror(&o.conn, l, &o.id.lineage_id)
}

fn mirror(c: &Connection, l: &Ledger, lineage: &str) -> Result<(), StoreError> {
    for r in &l.records {
        let (kind, anchor, location) = match &r.body {
            Body::Reestablished(e) if e.lineage_id == lineage => {
                ("reestablished", e.anchor_id.clone(), None)
            }
            Body::AnchorLocation(x) if x.lineage_id == lineage => {
                ("location", x.anchor_id.clone(), Some(x.location.clone()))
            }
            Body::Adopted(x) if x.lineage_id == lineage => ("adopted", String::new(), None),
            Body::Selected(x) if x.lineage_id == lineage => ("selected", String::new(), None),
            _ => continue,
        };
        c.execute(
            "INSERT OR IGNORE INTO anchor_events(lineage_id, kind, anchor_id, location, ledger_seq, ledger_head, at_us) VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![lineage, kind, anchor, location, r.seq as i64, r.hash, now_us()],
        )
        .map_err(db_err)?;
    }
    Ok(())
}

fn authority_of(o: &Owned, basis: &str, previous: Option<String>) -> Authority {
    Authority {
        format: AUTHORITY_FORMAT.into(),
        vault_id: o.id.vault_id.clone(),
        lineage_id: o.id.lineage_id.clone(),
        instance_id: o.id.instance_id.clone(),
        basis: basis.into(),
        previous_lineage_id: previous,
        selected_at_us: now_us(),
    }
}

/// A receipt is owner evidence for THIS lineage only when it names it and this ledger covers it.
/// It proves coverage at its position, never that nothing newer exists.
fn receipt_covers(o: &Owned, l: &Ledger, r: &Receipt) -> bool {
    r.vault_id == o.id.vault_id
        && r.lineage_id.as_deref() == Some(o.id.lineage_id.as_str())
        && l.contains_receipt(r)
}

/// The receipt of this vault's ledger, naming its lineage (`ledger status`, `lineage status`).
pub fn receipt_of(l: &Ledger, lineage: Option<&str>) -> Receipt {
    Receipt {
        lineage_id: lineage.map(str::to_string),
        ..l.receipt()
    }
}

// ------------------------------------------------------------------------------- select

/// `lineage select`: make this vault's lineage the one in use, for a vault that has no authority
/// reference (one upgraded from before schema 20). Refused when a reference names another lineage
/// (that is an adoption) and, when other lineages of this vault are anchored or this lineage was
/// selected before (the reference was lost), without a receipt for THIS lineage that the ledger
/// covers.
pub fn select(dir: &Path, evidence: Option<&Receipt>) -> Result<Assessment, StoreError> {
    let o = own(dir)?;
    let _l = ledger::lock(dir)?;
    let mut l = read_ledger(dir, &o.id.vault_id)?;
    let a = anchor::assess(&o.conn, &l)?;
    if let Some(e) = a.refusal(false) {
        return Err(e);
    }
    let root = anchor::resolve(&a.locations[0])?;
    match anchor::read_authority(&root, &o.id.vault_id) {
        Ok(Some(x)) if x.lineage_id == o.id.lineage_id => return Ok(a),
        Ok(Some(x)) => {
            return Err(blocked(
                "AUTHORITY_CONFLICT",
                format!(
                    "lineage {} is already the one in use: replacing it is an explicit adoption (`lineage adopt`)",
                    x.lineage_id
                ),
            ));
        }
        Err(e) => {
            return Err(blocked(
                "AUTHORITY_INVALID",
                format!("the authority reference is unreadable ({e}); it is not overwritten"),
            ));
        }
        Ok(None) => {}
    }
    if matches!(a.authority, AuthorityState::Lost(_))
        && !evidence.is_some_and(|r| receipt_covers(&o, &l, r))
    {
        return Err(blocked(
            "EVIDENCE_REQUIRED",
            "other lineages of this vault are known here, or this lineage was selected before: selecting it needs an owner receipt that names this lineage and that its ledger covers (`--receipt`)",
        ));
    }
    anchor::write_authority(&root, &authority_of(&o, "select", None))?;
    record(
        &o,
        &mut l,
        vec![Body::Selected(ledger::Selected {
            lineage_id: o.id.lineage_id.clone(),
            basis: "select".into(),
            at_us: now_us(),
        })],
    )?;
    anchor::assess(&o.conn, &l)
}

// ------------------------------------------------------------------------------- re-establish

/// Independent evidence for re-establishing a lost or invalid anchor.
pub enum Evidence {
    /// An owner receipt naming this lineage (`ledger status --json` / `lineage status --json`).
    Receipt(Receipt),
    /// A copy of this establishment's anchor file kept elsewhere.
    AnchorCopy(PathBuf),
}

/// `lineage reestablish`: a new anchor (new `anchor_id`) at every location for a DEGRADED anchor
/// (the existing anchor, still on the chain, is the evidence) or a LOST or INVALID one (only with
/// a receipt for this lineage or a copy of the anchor that the ledger covers). Never for a
/// rolled-back ledger, and there is no flag that trusts the current ledger instead.
pub fn reestablish(
    dir: &Path,
    lineage: &str,
    evidence: Option<Evidence>,
) -> Result<Assessment, StoreError> {
    let o = own(dir)?;
    if o.id.lineage_id != lineage {
        return Err(StoreError::Invalid(format!(
            "this vault continues lineage {}, not {lineage}",
            o.id.lineage_id
        )));
    }
    let _l = ledger::lock(dir)?;
    let mut l = read_ledger(dir, &o.id.vault_id)?;
    let a = anchor::assess(&o.conn, &l)?;
    let current = a.anchor_id.clone().unwrap_or_default();
    let (kind, seq) = match &a.state {
        AnchorState::Consistent => {
            return Err(StoreError::Invalid(
                "the anchor is consistent: there is nothing to re-establish".into(),
            ));
        }
        AnchorState::Unestablished => {
            return Err(StoreError::Invalid(
                "no anchor was ever established: start the vault once".into(),
            ));
        }
        AnchorState::RolledBack(d) => {
            return Err(blocked(
                "LEDGER_ROLLED_BACK",
                format!(
                    "{d}. Re-establishing never trusts a rolled-back ledger: bring back the vault directory or ledger that contains the anchored position"
                ),
            ));
        }
        AnchorState::Degraded(_) => ("existing_anchor", a.anchor_seq.unwrap_or(0)),
        AnchorState::Lost(_) | AnchorState::Invalid(_) => match evidence {
            Some(Evidence::Receipt(r)) if receipt_covers(&o, &l, &r) => ("receipt", r.seq),
            Some(Evidence::AnchorCopy(p)) => {
                let r: AnchorRecord = serde_json::from_slice(
                    &std::fs::read(&p).map_err(|e| StoreError::Invalid(e.to_string()))?,
                )
                .map_err(|e| StoreError::Invalid(format!("not an anchor: {e}")))?;
                let ok = r.format == ANCHOR_FORMAT
                    && r.vault_id == o.id.vault_id
                    && r.lineage_id == o.id.lineage_id
                    && r.anchor_id == current
                    && l.contains_receipt(&Receipt {
                        vault_id: r.vault_id.clone(),
                        seq: r.ledger_seq,
                        head: r.ledger_head.clone(),
                        lineage_id: None,
                    });
                if !ok {
                    return Err(blocked(
                        "EVIDENCE_REJECTED",
                        "the anchor copy is not this establishment's anchor, or this ledger does not contain its position",
                    ));
                }
                ("anchor_copy", r.ledger_seq)
            }
            Some(Evidence::Receipt(_)) => {
                return Err(blocked(
                    "EVIDENCE_REJECTED",
                    "the receipt does not name this lineage, or this ledger does not cover it",
                ));
            }
            None => {
                return Err(blocked(
                    "EVIDENCE_REQUIRED",
                    "the anchor is lost or invalid: re-establishing it needs independent evidence (`--receipt` for this lineage, or `--anchor-copy`); the current ledger alone is never trusted",
                ));
            }
        },
    };
    let anchor_id = new_id("anc");
    for loc in &a.locations {
        anchor::write_fresh(dir, loc, &o.id, &anchor_id, &l)?;
    }
    let mut bodies = vec![Body::Reestablished(ledger::Reestablished {
        lineage_id: o.id.lineage_id.clone(),
        anchor_id: anchor_id.clone(),
        location: a.locations[0].clone(),
        evidence: kind.into(),
        evidence_seq: seq,
        at_us: now_us(),
    })];
    for loc in a.locations.iter().skip(1) {
        bodies.push(Body::AnchorLocation(ledger::AnchorLocation {
            lineage_id: o.id.lineage_id.clone(),
            anchor_id: anchor_id.clone(),
            location: loc.clone(),
            at_us: now_us(),
        }));
    }
    record(&o, &mut l, bodies)?;
    anchor::assess(&o.conn, &l)
}

// ------------------------------------------------------------------------------- extra location

/// `lineage add-anchor PATH`: an additional, owner-chosen anchor location (another volume, a
/// removable or separately backed-up folder). Refused inside the vault directory under any
/// spelling. Every later advancement writes it too; its loss or rollback is detected like the
/// default one's. A different path is not proof of a different device.
pub fn add_location(dir: &Path, location: &Path) -> Result<Assessment, StoreError> {
    let o = own(dir)?;
    anchor::check_safe_location(location, dir)?;
    let _l = ledger::lock(dir)?;
    let mut l = read_ledger(dir, &o.id.vault_id)?;
    let a = anchor::assess(&o.conn, &l)?;
    if let Some(e) = a.refusal(false) {
        return Err(e);
    }
    let loc = location.to_string_lossy().to_string();
    let same = |x: &str| {
        anchor::resolve(x)
            .ok()
            .and_then(|p| std::path::absolute(p).ok())
            == std::path::absolute(location).ok()
    };
    if a.locations.iter().any(|x| same(x)) {
        return Ok(a);
    }
    let anchor_id = a.anchor_id.clone().expect("consistent");
    anchor::write_fresh(dir, &loc, &o.id, &anchor_id, &l)?;
    record(
        &o,
        &mut l,
        vec![Body::AnchorLocation(ledger::AnchorLocation {
            lineage_id: o.id.lineage_id.clone(),
            anchor_id,
            location: loc,
            at_us: now_us(),
        })],
    )?;
    anchor::assess(&o.conn, &l)
}

// ------------------------------------------------------------------------------- adoption

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Adoption {
    pub lineage_id: String,
    pub from_lineage_id: String,
    /// The superseded authority's ledger position whose obligations were taken over.
    pub from_seq: u64,
    pub from_head: String,
    /// Obligations only the superseded authority knew, recorded in the adopted lineage.
    pub imported: u64,
    /// Obligations applied to the adopted vault's records by this adoption.
    pub applied: u64,
    pub retired_operations: u64,
    /// The adopted lineage was already the one in use (a repeat): nothing was changed.
    pub already: bool,
}

/// `lineage adopt --from CURRENT`: make the restored lineage in `candidate` the one in use instead
/// of the authority in `current`. Both daemons must be stopped. Verified first: `current` is the
/// authority with a consistent anchor; `candidate` has a consistent anchor and is a DIRECT child
/// restore of it whose restore boundary is on its ledger chain (any other relation is
/// `LINEAGE_DIVERGED`: diverged histories are never merged). Then every redaction obligation the
/// authority knows and the candidate lacks is recorded (`prepared`, anchored) and applied to the
/// candidate with its exact recorded scope, the authority's operation identities are retired in
/// the candidate, and an `adopted` record is anchored. The authority reference changes LAST.
/// Interrupted anywhere, the authority is unchanged and a repeat completes it; the candidate's own
/// start-up completes any recorded obligation either way.
pub fn adopt(candidate: &Path, current: &Path) -> Result<Adoption, StoreError> {
    if std::path::absolute(candidate).ok() == std::path::absolute(current).ok() {
        return Err(StoreError::Invalid(
            "the candidate and the vault in use are the same directory".into(),
        ));
    }
    let c = own(candidate)?;
    let cur = own(current)?;
    if c.id.vault_id != cur.id.vault_id {
        return Err(blocked(
            "LINEAGE_DIVERGED",
            "the two directories are different vaults",
        ));
    }
    // the authority side, read in one boundary under its ledger lock
    let (cur_ledger, cur_assess) = {
        let _l = ledger::lock(current)?;
        let l = read_ledger(current, &cur.id.vault_id)?;
        let a = anchor::assess(&cur.conn, &l)?;
        (l, a)
    };
    let c_lock = ledger::lock(candidate)?;
    let mut l = read_ledger(candidate, &c.id.vault_id)?;
    let ca = anchor::assess(&c.conn, &l)?;
    let adopted_from = |l: &Ledger| {
        l.records.iter().any(|r| {
            matches!(&r.body, Body::Adopted(x) if x.lineage_id == c.id.lineage_id && x.from_lineage_id == cur.id.lineage_id)
        })
    };
    if ca.authority == AuthorityState::Authoritative && adopted_from(&l) {
        return Ok(Adoption {
            lineage_id: c.id.lineage_id.clone(),
            from_lineage_id: cur.id.lineage_id.clone(),
            from_seq: cur_ledger.seq(),
            from_head: cur_ledger.head(),
            imported: 0,
            applied: 0,
            retired_operations: 0,
            already: true,
        });
    }
    if let Some(e) = cur_assess.refusal(true) {
        return Err(e);
    }
    if let Some(e) = ca.refusal(false) {
        return Err(e);
    }
    let boundary_on_chain = match (&c.id.source_seq, &c.id.source_head) {
        (Some(seq), Some(head)) => cur_ledger.contains_receipt(&Receipt {
            vault_id: c.id.vault_id.clone(),
            seq: *seq,
            head: head.clone(),
            lineage_id: None,
        }),
        _ => false,
    };
    if c.id.parent_lineage_id.as_deref() != Some(cur.id.lineage_id.as_str()) || !boundary_on_chain {
        return Err(blocked(
            "LINEAGE_DIVERGED",
            "the candidate is not a restore of the lineage in use at a position on its ledger chain: only a direct, verified child can be adopted; diverged histories are never merged",
        ));
    }
    let theirs = cur_ledger.obligations()?;
    let ours = l.obligations()?;
    if let Some(x) = theirs
        .values()
        .find(|x| ours.get(&x.id).is_some_and(|o| !o.same_as(x)))
    {
        return Err(blocked(
            "LINEAGE_DIVERGED",
            format!("the two lineages disagree about redaction {}", x.id),
        ));
    }
    let mut missing: Vec<_> = theirs
        .values()
        .filter(|x| !ours.contains_key(&x.id))
        .cloned()
        .collect();
    missing.sort_by(|a, b| (a.at_us, &a.id).cmp(&(b.at_us, &b.id)));
    let imported = missing.len() as u64;
    // 1. the obligations become durable (and anchored) in the candidate before anything else
    if !missing.is_empty() {
        for m in &missing {
            l.append(Body::Prepared(m.clone()));
        }
        ledger::write_ledger(candidate, &l)?;
        anchor::advance(&c.conn, candidate, &mut l);
    }
    if anchor::hit(candidate, AnchorFault::AdoptAfterPrepared) {
        return Err(StoreError::Internal(
            "injected fault: adoption after prepared".into(),
        ));
    }
    // 2. every obligation of the candidate without a row is applied (exact recorded scope), and
    //    the authority's operation identities are retired, in ONE transaction
    let cfg = crate::config::VaultConfig::load(&c.paths.config())?.search_config()?;
    let (mut applied, mut retired) = (0u64, 0u64);
    {
        let tx = c.conn.unchecked_transaction().map_err(db_err)?;
        let owner: String = tx
            .query_row(
                "SELECT id FROM principals WHERE is_admin = 1 ORDER BY (name = 'owner') DESC, created_at_us LIMIT 1",
                [],
                |r| r.get(0),
            )
            .map_err(db_err)?;
        for e in l.obligations()?.values() {
            let skip: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM redactions WHERE id = ?1)
                         OR NOT EXISTS(SELECT 1 FROM workspaces WHERE id = ?2)",
                    params![e.id, e.workspace_id],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            if skip {
                continue;
            }
            let known: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM principals WHERE id = ?1)",
                    [&e.by],
                    |r| r.get(0),
                )
                .map_err(db_err)?;
            crate::redact::replay(
                &tx,
                &e.workspace_id,
                &e.id,
                e.spec.clone(),
                if known { &e.by } else { &owner },
                e.at_us,
                cfg,
            )?;
            applied += 1;
        }
        let ops: Vec<(String, String, String)> = cur
            .conn
            .prepare("SELECT workspace_id, principal_id, operation_id FROM logical_operations UNION SELECT workspace_id, principal_id, operation_id FROM operation_tombstones")
            .map_err(db_err)?
            .query_map([], |x| Ok((x.get(0)?, x.get(1)?, x.get(2)?)))
            .map_err(db_err)?
            .collect::<Result<_, _>>()
            .map_err(db_err)?;
        for (ws, pr, op) in ops {
            retired += tx
                .execute(
                    "INSERT OR IGNORE INTO operation_tombstones(workspace_id, principal_id, operation_id, source_lineage_id, at_us)
                     SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS (SELECT 1 FROM logical_operations WHERE workspace_id = ?1 AND principal_id = ?2 AND operation_id = ?3)",
                    params![ws, pr, op, cur.id.lineage_id, now_us()],
                )
                .map_err(db_err)? as u64;
        }
        tx.commit().map_err(db_err)?;
    }
    // 3. the completions, then the adoption itself, recorded and anchored
    let r = ledger::refresh_locked(&c.conn, &c.paths, &c_lock)?;
    l = r.ledger;
    let at_us = now_us();
    let already_recorded = l.records.iter().any(|r| {
        matches!(&r.body, Body::Adopted(x) if x.lineage_id == c.id.lineage_id && x.from_lineage_id == cur.id.lineage_id && x.from_head == cur_ledger.head())
    });
    if !already_recorded {
        record(
            &c,
            &mut l,
            vec![Body::Adopted(ledger::Adopted {
                lineage_id: c.id.lineage_id.clone(),
                from_lineage_id: cur.id.lineage_id.clone(),
                from_seq: cur_ledger.seq(),
                from_head: cur_ledger.head(),
                imported,
                at_us,
            })],
        )?;
    }
    let after = anchor::assess(&c.conn, &l)?;
    if let Some(e) = after.refusal(false) {
        // the privacy actions are done; authority does not move without durable evidence
        return Err(e);
    }
    if anchor::hit(candidate, AnchorFault::AdoptBeforeAuthority) {
        return Err(StoreError::Internal(
            "injected fault: adoption before the authority switch".into(),
        ));
    }
    // 4. LAST: the vault-level authority reference names the adopted lineage
    let root = anchor::resolve(&after.locations[0])?;
    anchor::write_authority(
        &root,
        &authority_of(&c, "adopt", Some(cur.id.lineage_id.clone())),
    )?;
    record(
        &c,
        &mut l,
        vec![Body::Selected(ledger::Selected {
            lineage_id: c.id.lineage_id.clone(),
            basis: "adopt".into(),
            at_us: now_us(),
        })],
    )?;
    drop(c_lock);
    Ok(Adoption {
        lineage_id: c.id.lineage_id.clone(),
        from_lineage_id: cur.id.lineage_id.clone(),
        from_seq: cur_ledger.seq(),
        from_head: cur_ledger.head(),
        imported,
        applied,
        retired_operations: retired,
        already: false,
    })
}

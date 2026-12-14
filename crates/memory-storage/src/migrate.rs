//! Versioned, checksummed SQL migrations. Applied in order inside transactions; the checksum of
//! every applied migration is verified on each open; a database from a newer build is refused
//! (no in-place downgrade).

use memory_core::StoreError;
use memory_core::ids::sha256_hex;
use rusqlite::{Connection, TransactionBehavior, params};

/// `(version, name, sql)`. Applied migrations are immutable: their checksum is verified on every
/// open and a changed file is refused, never silently re-applied or rewritten.
pub type Migration = (u32, &'static str, &'static str);

pub const MIGRATIONS: &[Migration] = &[
    (1, "initial", include_str!("../migrations/0001_initial.sql")),
    (
        2,
        "principal_revocation",
        include_str!("../migrations/0002_principal_revocation.sql"),
    ),
    (
        3,
        "version_evidence_dependency",
        include_str!("../migrations/0003_version_evidence_dependency.sql"),
    ),
    (
        4,
        "events_sessions_context",
        include_str!("../migrations/0004_events_sessions_context.sql"),
    ),
    (
        5,
        "token_expiry",
        include_str!("../migrations/0005_token_expiry.sql"),
    ),
    (
        6,
        "session_purge",
        include_str!("../migrations/0006_session_purge.sql"),
    ),
    (
        7,
        "redaction",
        include_str!("../migrations/0007_redaction.sql"),
    ),
    (
        8,
        "memory_candidates",
        include_str!("../migrations/0008_memory_candidates.sql"),
    ),
    (
        9,
        "ranking_metadata",
        include_str!("../migrations/0009_ranking_metadata.sql"),
    ),
    (
        10,
        "embedding_index",
        include_str!("../migrations/0010_embedding_index.sql"),
    ),
    (
        11,
        "vector_segments",
        include_str!("../migrations/0011_vector_segments.sql"),
    ),
    (
        12,
        "eligibility_generations",
        include_str!("../migrations/0012_eligibility_generations.sql"),
    ),
    (
        13,
        "context_listing_indexes",
        include_str!("../migrations/0013_context_listing_indexes.sql"),
    ),
    (
        14,
        "redaction_completion",
        include_str!("../migrations/0014_redaction_completion.sql"),
    ),
    (
        15,
        "relation_asof_indexes",
        include_str!("../migrations/0015_relation_asof_indexes.sql"),
    ),
    (
        16,
        "validity_marks_asof_index",
        include_str!("../migrations/0016_validity_marks_asof_index.sql"),
    ),
    (
        17,
        "branches",
        include_str!("../migrations/0017_branches.sql"),
    ),
    (
        18,
        "branch_overlay",
        include_str!("../migrations/0018_branch_overlay.sql"),
    ),
    (
        19,
        "operation_consent",
        include_str!("../migrations/0019_operation_consent.sql"),
    ),
    (
        20,
        "lineage_anchor",
        include_str!("../migrations/0020_lineage_anchor.sql"),
    ),
];

pub fn latest() -> u32 {
    MIGRATIONS.last().map_or(0, |m| m.0)
}

fn checksum(sql: &str) -> String {
    // line endings are normalised so a Windows checkout does not change the checksum
    sha256_hex(sql.replace("\r\n", "\n").as_bytes())
}

pub fn db_err(e: rusqlite::Error) -> StoreError {
    StoreError::Internal(e.to_string())
}

pub fn current_version(conn: &Connection) -> Result<u32, StoreError> {
    let exists: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='schema_migrations')", [], |r| r.get(0)).map_err(db_err)?;
    if !exists {
        return Ok(0);
    }
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |r| r.get::<_, i64>(0),
    )
    .map(|v| v as u32)
    .map_err(db_err)
}

fn verify_applied(conn: &Connection, migs: &[Migration]) -> Result<Vec<u32>, StoreError> {
    let applied: Vec<(u32, String)> = {
        let mut st = conn
            .prepare("SELECT version, checksum FROM schema_migrations ORDER BY version")
            .map_err(db_err)?;
        st.query_map([], |r| {
            Ok((r.get::<_, i64>(0)? as u32, r.get::<_, String>(1)?))
        })
        .map_err(db_err)?
        .collect::<Result<_, _>>()
        .map_err(db_err)?
    };
    let latest = migs.last().map_or(0, |m| m.0);
    for (v, sum) in &applied {
        match migs.iter().find(|m| m.0 == *v) {
            None => {
                return Err(StoreError::Invalid(format!(
                    "the vault schema (version {v}) is newer than this build supports (latest {latest}): upgrade the software; downgrading in place is not supported"
                )));
            }
            Some(m) if checksum(m.2) != *sum => {
                return Err(StoreError::Invalid(format!(
                    "migration {v} ({}) does not match the checksum recorded in the vault: refusing to continue",
                    m.1
                )));
            }
            Some(_) => {}
        }
    }
    Ok(applied.into_iter().map(|(v, _)| v).collect())
}

/// Versions that `apply` would run, after verifying every already-applied migration.
pub fn pending(conn: &Connection, migs: &[Migration]) -> Result<Vec<u32>, StoreError> {
    let applied = if current_version(conn)? == 0 {
        Vec::new()
    } else {
        verify_applied(conn, migs)?
    };
    Ok(migs
        .iter()
        .map(|m| m.0)
        .filter(|v| !applied.contains(v))
        .collect())
}

/// Apply pending migrations; returns the schema version after migrating.
pub fn apply(conn: &mut Connection) -> Result<u32, StoreError> {
    apply_with(conn, MIGRATIONS)
}

/// All pending migrations run in ONE immediate transaction: either the vault reaches the final
/// version or it stays exactly as it was (SQLite DDL is transactional).
pub fn apply_with(conn: &mut Connection, migs: &[Migration]) -> Result<u32, StoreError> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, checksum TEXT NOT NULL, applied_at_us INTEGER NOT NULL)").map_err(db_err)?;
    let applied = verify_applied(conn, migs)?;
    let todo: Vec<&Migration> = migs.iter().filter(|m| !applied.contains(&m.0)).collect();
    if todo.is_empty() {
        return current_version(conn);
    }
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(db_err)?;
    for (v, name, sql) in todo {
        tx.execute_batch(sql)
            .map_err(|e| StoreError::Internal(format!("migration {v} ({name}) failed: {e}")))?;
        // data that SQL cannot derive, in the same transaction
        if *name == "ranking_metadata" {
            crate::rank::backfill_lengths(&tx)?;
        }
        tx.execute("INSERT INTO schema_migrations(version, name, checksum, applied_at_us) VALUES (?1,?2,?3,?4)", params![*v as i64, name, checksum(sql), memory_core::time::now_us()]).map_err(db_err)?;
    }
    tx.commit().map_err(db_err)?;
    current_version(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once_and_are_verified() {
        let mut c = Connection::open_in_memory().unwrap();
        assert_eq!(current_version(&c).unwrap(), 0);
        assert_eq!(apply(&mut c).unwrap(), latest());
        assert_eq!(apply(&mut c).unwrap(), latest(), "idempotent");
        let n: i64 = c
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n as usize, MIGRATIONS.len());
    }

    #[test]
    fn the_segment_migration_backfills_coverage_and_moves_generations() {
        let mut c = Connection::open_in_memory().unwrap();
        apply_with(&mut c, &MIGRATIONS[..10]).unwrap();
        // version 10 rows: no chunk_count, no generations
        for (mem, chunk) in [("m1", 0), ("m1", 1), ("m1", 2), ("m2", 0)] {
            c.execute(
                "INSERT INTO memory_vectors(workspace_id, memory_id, revision, space_id, chunk, vector) VALUES ('w', ?1, 1, 's', ?2, x'00')",
                params![mem, chunk],
            )
            .unwrap();
        }
        assert_eq!(apply(&mut c).unwrap(), latest());
        let count = |mem: &str| -> i64 {
            c.query_row(
                "SELECT MIN(chunk_count) FROM memory_vectors WHERE memory_id = ?1",
                [mem],
                |r| r.get(0),
            )
            .unwrap()
        };
        assert_eq!(
            (count("m1"), count("m2")),
            (3, 1),
            "backfilled with the observed count"
        );
        let (generation, epoch): (i64, String) = c
            .query_row(
                "SELECT generation, epoch FROM vector_generations WHERE workspace_id = 'w' AND space_id = 's'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((generation, epoch.len()), (1, 32));
        // every vector change moves the generation inside its own transaction, epoch unchanged
        c.execute("DELETE FROM memory_vectors WHERE memory_id = 'm2'", [])
            .unwrap();
        c.execute(
            "UPDATE memory_vectors SET vector = x'01' WHERE memory_id = 'm1' AND chunk = 0",
            [],
        )
        .unwrap();
        c.execute(
            "INSERT INTO memory_vectors(workspace_id, memory_id, revision, space_id, chunk, vector, chunk_count) VALUES ('w', 'm3', 1, 's', 0, x'00', 1)",
            [],
        )
        .unwrap();
        let (g2, e2): (i64, String) = c
            .query_row(
                "SELECT generation, epoch FROM vector_generations WHERE workspace_id = 'w' AND space_id = 's'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((g2, e2), (4, epoch));
        // a rolled-back change leaves no trace
        {
            let tx = c.transaction().unwrap();
            tx.execute("DELETE FROM memory_vectors", []).unwrap();
        }
        let g3: i64 = c
            .query_row("SELECT generation FROM vector_generations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(g3, 4);
    }

    #[test]
    fn the_purge_migration_upgrades_and_keeps_checkpoints_immutable() {
        let mut c = Connection::open_in_memory().unwrap();
        apply_with(&mut c, &MIGRATIONS[..5]).unwrap();
        let mut broken = MIGRATIONS[..5].to_vec();
        broken.push((
            6,
            "broken",
            "CREATE TABLE leftover(x); SELECT * FROM missing;",
        ));
        assert!(apply_with(&mut c, &broken).is_err());
        assert_eq!(current_version(&c).unwrap(), 5);
        assert_eq!(apply(&mut c).unwrap(), latest());
        let count: i64 = c
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('purged_sessions', 'checkpoints_immutable_update', 'events_not_into_purged', 'checkpoints_not_into_purged')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 4);
    }

    /// A session that existed before migration 7 gets no conversation: none is invented.
    #[test]
    fn sessions_from_before_migration_7_keep_an_unknown_conversation() {
        let mut c = Connection::open_in_memory().unwrap();
        apply_with(&mut c, &MIGRATIONS[..6]).unwrap();
        c.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO sessions VALUES ('w', 's', 'p', NULL, 'x', 'active', 1, 0, 0, 0, 0, 0);",
        )
        .unwrap();
        assert_eq!(apply(&mut c).unwrap(), latest());
        let conversation: Option<String> = c
            .query_row(
                "SELECT conversation_ref FROM sessions WHERE id = 's'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(conversation, None);
    }

    #[test]
    fn tampered_and_newer_schemas_are_refused() {
        let mut c = Connection::open_in_memory().unwrap();
        apply(&mut c).unwrap();
        c.execute(
            "UPDATE schema_migrations SET checksum = 'x' WHERE version = 1",
            [],
        )
        .unwrap();
        assert!(matches!(apply(&mut c), Err(StoreError::Invalid(m)) if m.contains("checksum")));
        let mut c = Connection::open_in_memory().unwrap();
        apply(&mut c).unwrap();
        c.execute(
            "INSERT INTO schema_migrations VALUES (99, 'future', 'x', 0)",
            [],
        )
        .unwrap();
        assert!(matches!(apply(&mut c), Err(StoreError::Invalid(m)) if m.contains("newer")));
    }

    /// Checksums of released migrations: identical on every operating system and for either line
    /// ending. A difference means existing vaults would be refused.
    #[test]
    fn checksums_do_not_depend_on_platform_or_line_endings() {
        let released = [
            "c677ade0048954d3d033dc19f58ef0962264637ef11c940ea9e85f035c8c2329",
            "0e318e56acfb9f04c1aed791f3e150c56ee4a01b943be6c23540159d987aa3f0",
            "64fa081f97aaa2d1d9460cbedf0d74a4aea9caeb1968131a46cc62bf9842ede1",
            "10b7e9d3fea0ebc89a5111d477e35832a9462cf18de7cb955454e5bbc189b810",
            "22941263ba0010d8618df3263fdf1acef0a04ee1a51c919cf1a8b77865c00584",
            "da3478ed4f72b253710165aa072897ef9411ad37131bba88f83c60e815f2aa56",
            "5094155fa71029505177532cdc6312f37806567f8c59a3d6cf8049c3d861c519",
            "47f757b47ed978b496f45ff6821a53c4411e6dc80ec97389fb4e181661155f75",
            "e6de9592bf280c14bd3b433d04ccba739f5805460d4d53e5fa0c03b5f240ffb1",
            "7f0ca4bf7a33a52d892362d681791b2d5816d716c2a4feb8e28b20e4d82ea7fc",
            "2fa9389c0d0cc2d06cc178f16eb5b5a248043f89de9ecfc4c0177d99c8c84f28",
            "9dcfa29f43e844e09e95fb742174563ce7f77685156662f91f14f808495b8c39",
            "c3ecec4eb58d468bf6dae1ba190fa143474d10ea9b5eee3c5b3f0b3fad28920e",
            "a727b177823123c2a0287eb78ccd77ff2971fb9cd29aecba786a1b735e9d798a",
            "3a4071aea3fe581984c783dcd0c3526dc14b4fe5433b8e301b4eb2948b45ec21",
            "4f8c934cca6ee64c8ab37b471dbe2aec1206fd533c005bfad7931031e70ba979",
            "4cc1f38504c99b3bbd746ed4b74c40ae102feaa52642ff85c9cfca1ebabdae2b",
            "9dbdf2aa35aed759d6cf928fdbb82d37aa665a7fef81321d3ba15e055abbd265",
            "16cf28e05573e3fc3dff57d327562deda814b41c4e72efc065bca1d9d3a2faf9",
            "da643c9016d86580646744894e93f172e52957d0a95bed23ad9dd1d4889a7292",
        ];
        assert_eq!(released.len(), MIGRATIONS.len());
        for ((version, _, sql), expected) in MIGRATIONS.iter().zip(released) {
            let lf = sql.replace("\r\n", "\n");
            assert_eq!(checksum(&lf), expected, "migration {version} (LF)");
            let crlf = lf.replace('\n', "\r\n");
            assert_eq!(checksum(&crlf), expected, "migration {version} (CRLF)");
        }
    }
}

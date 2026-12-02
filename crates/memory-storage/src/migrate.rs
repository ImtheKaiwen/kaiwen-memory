//! Versioned, checksummed SQL migrations. Applied in order inside transactions; the checksum of
//! every applied migration is verified on each open; a database from a newer build is refused
//! (no in-place downgrade).

use memory_core::StoreError;
use memory_core::ids::sha256_hex;
use rusqlite::{Connection, TransactionBehavior, params};

pub const MIGRATIONS: &[(u32, &str, &str)] =
    &[(1, "initial", include_str!("../migrations/0001_initial.sql"))];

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

/// Apply pending migrations; returns the schema version after migrating.
pub fn apply(conn: &mut Connection) -> Result<u32, StoreError> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, checksum TEXT NOT NULL, applied_at_us INTEGER NOT NULL)").map_err(db_err)?;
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
    for (v, sum) in &applied {
        match MIGRATIONS.iter().find(|m| m.0 == *v) {
            None => {
                return Err(StoreError::Invalid(format!(
                    "the vault schema (version {v}) is newer than this build supports (latest {}): upgrade the software; downgrading in place is not supported",
                    latest()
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
    for (v, name, sql) in MIGRATIONS {
        if applied.iter().any(|(a, _)| a == v) {
            continue;
        }
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(db_err)?;
        tx.execute_batch(sql).map_err(db_err)?;
        tx.execute("INSERT INTO schema_migrations(version, name, checksum, applied_at_us) VALUES (?1,?2,?3,?4)", params![*v as i64, name, checksum(sql), memory_core::time::now_us()]).map_err(db_err)?;
        tx.commit().map_err(db_err)?;
    }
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
}

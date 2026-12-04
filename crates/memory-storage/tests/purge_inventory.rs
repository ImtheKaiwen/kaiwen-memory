//! ADR-0033 step 1: where does written content persist? SYNTHETIC markers go through the write
//! paths, then every column of every table is searched. The expected lists are the evidence: a
//! change in what is stored, or in what session purge removes, must be reflected here.

use memory_core::context::Profile;
use memory_core::event::*;
use memory_core::model::*;
use memory_core::{
    CheckpointInput, CompileInput, EventInput, Limits, MemoryPatch, MemoryService, NewMemory,
};
use memory_storage::{InitOptions, SqliteStore, StoreOptions, VaultConfig, init_vault};
use rusqlite::types::Value as Sql;
use serde_json::json;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

const MARKERS: [&str; 8] = [
    "zzevent",
    "zztitle",
    "zzcontent",
    "zzmessage",
    "zznote",
    "zzcheckpoint",
    "zzquery",
    "zztag",
];

/// `marker table.column` for every column whose value contains a marker (full-text shadow tables
/// hold tokens in binary form and are found the same way).
fn inventory(db: &Path) -> BTreeSet<String> {
    let c = rusqlite::Connection::open(db).unwrap();
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut found = BTreeSet::new();
    for table in tables {
        let Ok(mut st) = c.prepare(&format!("SELECT * FROM \"{table}\"")) else {
            continue;
        };
        let columns: Vec<String> = st.column_names().map(str::to_string).collect();
        let mut rows = st.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for (i, column) in columns.iter().enumerate() {
                let bytes = match row.get::<_, Sql>(i).unwrap() {
                    Sql::Text(t) => t.into_bytes(),
                    Sql::Blob(b) => b,
                    _ => continue,
                };
                let bytes = bytes.to_ascii_lowercase();
                for m in MARKERS {
                    if bytes.windows(m.len()).any(|w| w == m.as_bytes()) {
                        // one name per full-text index family
                        let table = if table.contains("fts") {
                            "<search index>"
                        } else {
                            &table
                        };
                        let column = if table == "<search index>" {
                            "*"
                        } else {
                            column
                        };
                        found.insert(format!("{m} {table}.{column}"));
                    }
                }
            }
        }
    }
    found
}

#[test]
fn inventory_of_persistent_copies_before_and_after_session_purge() {
    let dir = TempDir::new().unwrap();
    let cfg = VaultConfig::default();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: cfg.clone(),
            ..Default::default()
        },
    )
    .unwrap();
    let store = Arc::new(SqliteStore::open(StoreOptions::new(dir.path(), &cfg).unwrap()).unwrap());
    let svc = MemoryService::new(store, Limits::default(), cfg.search_config().unwrap());
    let owner = svc.authenticate(&init.owner_token).unwrap();
    let ws = svc.create_workspace(&owner, "synthetic").unwrap().id;
    let session = svc
        .create_session(&owner, &ws, None, "synthetic-client")
        .unwrap();

    let event = svc
        .submit_events(
            &owner,
            &ws,
            vec![EventInput {
                protocol: PROTOCOL.into(),
                idempotency_key: "k1".into(),
                event_type: EventType::UserMessageCaptured,
                session_id: Some(session.id.clone()),
                project_id: None,
                client_type: "synthetic-client".into(),
                client_version: None,
                event_ts: None,
                source_kind: "test".into(),
                source_ref: "synthetic".into(),
                source_offset: None,
                privacy: None,
                payload: json!({"text": "zzevent text"}),
            }],
        )
        .unwrap()[0]
        .event_id
        .clone();
    svc.process_pending(Some(&ws), 10).unwrap();

    // a memory derived from the session, with an idempotency key so its result is stored
    let memory = svc
        .create_memory_from(
            &owner,
            &ws,
            NewMemory {
                title: "zztitle".into(),
                content: "zzcontent body".into(),
                message: Some("zzmessage".into()),
                evidence: vec![Evidence {
                    kind: "transcript".into(),
                    reference: format!("event:{event}"),
                    note: Some("zznote".into()),
                }],
                ..Default::default()
            },
            Some("op-1"),
            Some(&session.id),
        )
        .unwrap()
        .value
        .id;
    svc.update_memory(
        &owner,
        &ws,
        &memory,
        MemoryPatch {
            expected_revision: 1,
            content: Some("zzcontent second".into()),
            ..Default::default()
        },
        Some("op-2"),
    )
    .unwrap();
    svc.create_checkpoint(
        &owner,
        &ws,
        &session.id,
        CheckpointInput {
            body: CheckpointBody {
                task: "zzcheckpoint".into(),
                next_action: Some("continue".into()),
                ..Default::default()
            },
            trigger: CheckpointTrigger::Manual,
            privacy: None,
        },
    )
    .unwrap();
    svc.compile_context(
        &owner,
        &ws,
        CompileInput {
            session_id: session.id.clone(),
            query: Some("zzquery zzcontent".into()),
            project_id: None,
            profile: Profile::Task,
            budget_tokens: None,
            max_bytes: None,
            destination: None,
            include_historical: false,
            base_context_id: None,
        },
    )
    .unwrap();
    svc.create_tag(&owner, &ws, "zztag", None, Some("zztag message".into()))
        .unwrap();

    let db = dir.path().join("vault.db");
    let before = inventory(&db);
    svc.purge_session(&owner, &ws, &session.id, false).unwrap();
    let after = inventory(&db);
    let removed: Vec<&String> = before.difference(&after).collect();
    assert_eq!(
        removed,
        [
            "zzcheckpoint checkpoints.body_json",
            "zzevent events.payload_json"
        ],
        "what session purge removes today"
    );
    // KNOWN GAP (ADR-0033, not implemented): these survive session purge
    assert_eq!(
        after.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "zzcontent <search index>.*",
            "zzcontent current_state.content",
            "zzcontent memory_revisions.content",
            "zzcontent operations.result_json",
            "zzmessage commits.message",
            "zzmessage operations.result_json",
            "zznote current_state.evidence_json",
            "zznote evidence.note",
            "zznote memory_revisions.evidence_json",
            "zznote operations.result_json",
            "zztag tags.message",
            "zztag tags.name",
            "zztitle <search index>.*",
            "zztitle current_state.title",
            "zztitle memory_revisions.title",
            "zztitle operations.result_json",
        ]
    );
    // the compile query is not stored anywhere
    assert!(!before.iter().any(|f| f.starts_with("zzquery")));
}

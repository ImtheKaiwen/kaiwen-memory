//! Canonical event contract, adapters, lifecycle table, redaction and capability matrix.

use kaiwen_integration_spike::adapters::{
    Client, Ctx, Lifecycle, MapError, Mapped, lifecycle, map_hook, project_hint,
};
use kaiwen_integration_spike::event::{Event, EventError, EventType, PROTOCOL, Privacy};
use kaiwen_integration_spike::matrix::{
    SOURCES, SURFACES, Support, manifest, render_markdown, rows,
};
use kaiwen_integration_spike::redact::redact;
use serde_json::{Value, json};

const CLAUDE: &str = include_str!("../fixtures/claude_hooks.json");
const CODEX: &str = include_str!("../fixtures/codex_hooks.json");
const AGY: &str = include_str!("../fixtures/antigravity_hooks.json");

fn ctx() -> Ctx {
    Ctx {
        principal: "local-user".into(),
        workspace: "ws-demo".into(),
        project: "kaiwen-demo".into(),
        ingested_ts: "2026-12-03T10:00:00Z".into(),
        client_version: Some("synthetic-1.0".into()),
        capture_tool_bodies: false,
    }
}

fn fixtures(c: Client) -> Vec<Value> {
    let s = match c {
        Client::ClaudeCode => CLAUDE,
        Client::Codex => CODEX,
        Client::Antigravity => AGY,
    };
    serde_json::from_str(s).unwrap()
}

fn all_events(c: Client) -> Vec<Event> {
    fixtures(c)
        .iter()
        .flat_map(|f| match map_hook(c, f, &ctx()).unwrap() {
            Mapped::Events(e) => e,
            _ => vec![],
        })
        .collect()
}

#[test]
fn envelope_contains_every_required_field_and_round_trips() {
    for c in Client::ALL {
        for e in all_events(c) {
            let j = e.to_json();
            for k in [
                "protocol",
                "event_id",
                "client",
                "principal_id",
                "workspace",
                "project",
                "session_id",
                "turn_id",
                "event_type",
                "event_ts",
                "ingested_ts",
                "source",
                "privacy",
                "idempotency_key",
                "payload",
            ] {
                assert!(
                    j.get(k).is_some(),
                    "{k} missing from {c:?}/{:?}",
                    e.event_type
                );
            }
            assert_eq!(j["protocol"], PROTOCOL);
            assert!(j["client"].get("type").is_some() && j["client"].get("version").is_some());
            assert!(j["source"].get("kind").is_some() && j["source"].get("ref").is_some());
            assert_eq!(Event::from_json(&j).unwrap(), e, "round trip");
        }
    }
}

#[test]
fn strict_validation_rejects_bad_envelopes() {
    let good = all_events(Client::ClaudeCode).remove(0).to_json();
    let mut v = good.clone();
    v["protocol"] = json!("kaiwen.event/9.9");
    assert!(matches!(
        Event::from_json(&v),
        Err(EventError::UnsupportedProtocol(_))
    ));
    let mut v = good.clone();
    v["event_type"] = json!("SOMETHING_ELSE");
    assert!(matches!(Event::from_json(&v), Err(EventError::Invalid(_))));
    let mut v = good.clone();
    v["event_ts"] = json!("yesterday");
    assert!(Event::from_json(&v).is_err());
    let mut v = good.clone();
    v["payload"] = json!("not an object");
    assert!(Event::from_json(&v).is_err());
    let mut v = good.clone();
    v["payload"] = json!({"text": "x".repeat(300_000)});
    assert!(Event::from_json(&v).is_err(), "oversized payload");
    let mut v = good.clone();
    v["privacy"] = json!("public");
    assert!(Event::from_json(&v).is_err());
    let mut v = good.clone();
    v["workspace"] = json!("");
    assert!(Event::from_json(&v).is_err());
    // unknown extra top-level fields are tolerated within a protocol version
    let mut v = good;
    v["future_field"] = json!(1);
    assert!(Event::from_json(&v).is_ok());
}

#[test]
fn all_fixtures_map_to_canonical_events_only() {
    for c in Client::ALL {
        let mut ignored = 0;
        for f in fixtures(c) {
            match map_hook(c, &f, &ctx()).unwrap() {
                Mapped::Events(es) => {
                    assert!(!es.is_empty());
                    for e in es {
                        assert!(EventType::ALL.contains(&e.event_type));
                        assert_eq!(
                            e.privacy,
                            Privacy::LocalOnly,
                            "captured data defaults to local-only"
                        );
                        assert_eq!(e.workspace, "ws-demo");
                        e.validate().unwrap();
                    }
                }
                Mapped::Ignored { .. } => ignored += 1,
                Mapped::Unsupported { .. } => {
                    panic!("adapters never fabricate or report unsupported natives")
                }
            }
        }
        assert!(
            ignored >= 1,
            "{c:?}: non-lifecycle native events must be ignored, not mapped"
        );
    }
}

#[test]
fn claude_and_codex_share_one_mapping_path() {
    // Equivalent native payloads give equivalent canonical events: no per-client business logic.
    let prompt = "aynı istem";
    let cc = json!({"session_id": "s", "prompt_id": "p1", "hook_event_name": "UserPromptSubmit", "prompt": prompt});
    let cx = json!({"session_id": "s", "turn_id": "p1", "hook_event_name": "UserPromptSubmit", "prompt": prompt});
    let (Mapped::Events(a), Mapped::Events(b)) = (
        map_hook(Client::ClaudeCode, &cc, &ctx()).unwrap(),
        map_hook(Client::Codex, &cx, &ctx()).unwrap(),
    ) else {
        panic!()
    };
    assert_eq!(a[0].event_type, b[0].event_type);
    assert_eq!(a[0].payload["text"], b[0].payload["text"]);
    assert_ne!(
        a[0].event_id, b[0].event_id,
        "client is part of the identity"
    );
    assert_eq!(a[0].client_type, "claude-code");
    assert_eq!(b[0].client_type, "codex");
}

#[test]
fn lifecycle_table_is_complete_and_unsupported_events_have_fallbacks() {
    for c in Client::ALL {
        for et in EventType::ALL {
            if let Lifecycle::Unsupported { fallback } = lifecycle(c, et) {
                assert!(fallback.len() > 20, "{c:?}/{et:?} needs a real fallback");
            }
        }
    }
    let unsupported = |c| {
        EventType::ALL
            .into_iter()
            .filter(|et| matches!(lifecycle(c, *et), Lifecycle::Unsupported { .. }))
            .collect::<Vec<_>>()
    };
    assert!(unsupported(Client::ClaudeCode).is_empty() && unsupported(Client::Codex).is_empty());
    assert_eq!(
        unsupported(Client::Antigravity),
        [
            EventType::SessionResumed,
            EventType::AssistantMessageCaptured,
            EventType::ContextCompactionStarted,
            EventType::ContextCompactionCompleted,
            EventType::SessionEnded
        ]
    );
    assert!(
        matches!(
            lifecycle(Client::ClaudeCode, EventType::CheckpointRequested),
            Lifecycle::Derived(_)
        ),
        "checkpoints are policy-derived everywhere"
    );
    // the adapters honour the table: Antigravity fixtures never yield an unsupported event type
    let produced: Vec<EventType> = all_events(Client::Antigravity)
        .iter()
        .map(|e| e.event_type)
        .collect();
    for et in unsupported(Client::Antigravity) {
        assert!(
            !produced.contains(&et),
            "{et:?} must not be fabricated for Antigravity"
        );
    }
}

#[test]
fn claude_lifecycle_mapping_matches_documented_sources() {
    let evs = all_events(Client::ClaudeCode);
    let types: Vec<EventType> = evs.iter().map(|e| e.event_type).collect();
    use EventType::*;
    assert_eq!(
        types,
        [
            SessionStarted,
            SessionResumed,
            ContextCompactionCompleted,
            SessionStarted,
            UserMessageCaptured,
            ToolResultCaptured,
            AssistantMessageCaptured,
            ContextCompactionStarted,
            CheckpointRequested,
            ContextCompactionCompleted,
            SessionEnded,
            CheckpointRequested
        ]
    );
    assert_eq!(
        evs[3].payload["new_context_epoch"], true,
        "/clear starts a new context epoch"
    );
    assert_eq!(
        evs[8].payload["derived"], true,
        "checkpoint is derived, never presented as a native event"
    );
    assert_eq!(evs[8].source.kind, "derived");
    assert_eq!(evs[4].turn_id.as_deref(), Some("p-0001"));
}

#[test]
fn codex_lifecycle_mapping_uses_turn_ids() {
    let evs = all_events(Client::Codex);
    use EventType::*;
    let types: Vec<EventType> = evs.iter().map(|e| e.event_type).collect();
    assert_eq!(
        types,
        [
            SessionStarted,
            SessionResumed,
            ContextCompactionCompleted,
            UserMessageCaptured,
            ToolResultCaptured,
            AssistantMessageCaptured,
            ContextCompactionStarted,
            CheckpointRequested,
            ContextCompactionCompleted,
            SessionEnded,
            CheckpointRequested
        ]
    );
    assert_eq!(evs[3].turn_id.as_deref(), Some("t-0001"));
    assert_eq!(
        evs[5].payload["text"],
        "Done: the writer owns the connection."
    );
}

#[test]
fn antigravity_user_message_is_provisional_and_deduplicated_per_turn() {
    let evs = all_events(Client::Antigravity);
    use EventType::*;
    let types: Vec<EventType> = evs.iter().map(|e| e.event_type).collect();
    assert_eq!(
        types,
        [
            SessionStarted,
            UserMessageCaptured,
            ToolResultCaptured,
            CheckpointRequested
        ]
    );
    assert_eq!(evs[1].payload["provisional"], true);
    let fx = fixtures(Client::Antigravity);
    // invocationNum 1 repeats lastUserInput but must not create a second user message
    assert!(matches!(
        map_hook(Client::Antigravity, &fx[2], &ctx()).unwrap(),
        Mapped::Ignored { .. }
    ));
    // the same payload delivered twice yields the same id (dedupe); a new turn with the same text does not
    let again = map_hook(Client::Antigravity, &fx[1], &ctx()).unwrap();
    let Mapped::Events(a) = again else { panic!() };
    assert_eq!(a[0].event_id, evs[1].event_id);
    let mut next_turn = fx[1].clone();
    next_turn["initialNumSteps"] = json!(40);
    let Mapped::Events(b) = map_hook(Client::Antigravity, &next_turn, &ctx()).unwrap() else {
        panic!()
    };
    assert_ne!(
        b[0].event_id, evs[1].event_id,
        "identical prompts in different turns stay distinct"
    );
    // Stop while background tasks run is not a checkpoint trigger
    assert!(matches!(
        map_hook(Client::Antigravity, &fx[6], &ctx()).unwrap(),
        Mapped::Ignored { .. }
    ));
}

#[test]
fn turkish_text_survives_adapters_unchanged() {
    let evs = all_events(Client::ClaudeCode);
    assert_eq!(
        evs[4].payload["text"],
        "İstanbul ofisindeki veritabanı kararını hatırla: ışık, çağrı, şifre değil."
    );
    let agy = all_events(Client::Antigravity);
    assert_eq!(agy[1].payload["text"], "Veritabanı yedeklemesini doğrula");
}

fn fake_secrets() -> Vec<(String, &'static str)> {
    // assembled at runtime so that no secret-looking literal sits in the repository
    vec![
        (format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP"), "aws_key"),
        (
            format!("{}{}", "sk-", "abcdefghijklmnopqrstuvwx"),
            "api_key",
        ),
        (
            format!("{}{}", "ghp_", "abcdefghijklmnopqrstuvwxyz0123456789"),
            "github_token",
        ),
        (
            format!("Authorization: Bearer {}", "abcdefghijklmnop1234567890"),
            "bearer",
        ),
        (format!("password = {}", "hunter2hunter2"), "assignment"),
        (
            format!(
                "{}.{}.{}",
                "eyJhbGciOiJIUzI1NiJ9", "eyJzdWIiOiIxMjM0NTY3ODkwIn0", "abcdefghijklmnop"
            ),
            "jwt",
        ),
        (
            format!(
                "-----BEGIN {} KEY-----\nMIIBVQIBADANBgkqhkiG9w0BAQEFAASC\n-----END {} KEY-----",
                "RSA PRIVATE", "RSA PRIVATE"
            ),
            "private_key",
        ),
    ]
}

#[test]
fn secrets_are_redacted_before_they_reach_an_event() {
    for (secret, kind) in fake_secrets() {
        let prompt = format!("please deploy with {secret} now, günaydın");
        let native = json!({"session_id": "s", "prompt_id": "p", "hook_event_name": "UserPromptSubmit", "prompt": prompt});
        let Mapped::Events(es) = map_hook(Client::ClaudeCode, &native, &ctx()).unwrap() else {
            panic!()
        };
        let serialized = es[0].to_json().to_string();
        let marker_body: String = secret
            .chars()
            .filter(|c| c.is_alphanumeric())
            .take(14)
            .collect();
        let needle: String = secret
            .split_whitespace()
            .last()
            .unwrap()
            .chars()
            .take(14)
            .collect();
        assert!(
            !serialized.contains(&needle) && !serialized.contains(&marker_body),
            "{kind}: secret leaked"
        );
        assert!(
            serialized.contains("günaydın"),
            "surrounding Turkish text must survive"
        );
        assert!(
            es[0].payload["redactions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|k| k == kind),
            "{kind} not reported"
        );
    }
    // direct unit checks, including no false positives on ordinary prose
    let (t, k) = redact("the token budget is large; token: 500; yazıcı kuyruğu şifre");
    assert_eq!(
        t,
        "the token budget is large; token: 500; yazıcı kuyruğu şifre"
    );
    assert!(k.is_empty());
    let (t, _) = redact(&format!(
        "see {} and {}",
        fake_secrets()[0].0,
        fake_secrets()[0].0
    ));
    assert_eq!(t.matches("[REDACTED:aws_key]").count(), 2);
}

#[test]
fn tool_bodies_are_off_by_default_and_redacted_when_enabled() {
    let native = json!({"session_id": "s", "hook_event_name": "PostToolUse", "tool_name": "Bash", "tool_input": {"command": "env"}, "tool_response": {"stdout": format!("TOKEN={} done", "abcdefghijklmnop1234")}, "tool_use_id": "t1"});
    let Mapped::Events(off) = map_hook(Client::ClaudeCode, &native, &ctx()).unwrap() else {
        panic!()
    };
    assert!(off[0].payload.get("output_excerpt").is_none());
    assert!(off[0].payload["output_bytes"].as_u64().unwrap() > 0);
    let mut c = ctx();
    c.capture_tool_bodies = true;
    let Mapped::Events(on) = map_hook(Client::ClaudeCode, &native, &c).unwrap() else {
        panic!()
    };
    let s = on[0].payload.to_string();
    assert!(s.contains("output_excerpt") && !s.contains("abcdefghijklmnop1234"));
}

#[test]
fn client_supplied_paths_never_choose_the_workspace() {
    let mut f = fixtures(Client::ClaudeCode).remove(4);
    f["cwd"] = json!("C:/Projects/Other Workspace/secret-project");
    let Mapped::Events(es) = map_hook(Client::ClaudeCode, &f, &ctx()).unwrap() else {
        panic!()
    };
    assert_eq!(es[0].workspace, "ws-demo");
    assert_eq!(es[0].project, "kaiwen-demo");
    assert_eq!(
        project_hint(Client::ClaudeCode, &f).as_deref(),
        Some("C:/Projects/Other Workspace/secret-project"),
        "available only as a hint"
    );
}

#[test]
fn malformed_native_payloads_are_errors_not_panics() {
    for c in Client::ALL {
        for bad in [
            json!(null),
            json!([]),
            json!("x"),
            json!({}),
            json!({"hook_event_name": "SessionStart"}),
            json!({"hookEventName": "SessionStart"}),
        ] {
            assert!(
                matches!(map_hook(c, &bad, &ctx()), Err(MapError::MissingField(_))),
                "{c:?} {bad}"
            );
        }
    }
    let no_prompt = json!({"session_id": "s", "hook_event_name": "UserPromptSubmit"});
    assert_eq!(
        map_hook(Client::ClaudeCode, &no_prompt, &ctx()),
        Err(MapError::MissingField("prompt"))
    );
    // unknown native events are ignored, never guessed
    let odd = json!({"session_id": "s", "hook_event_name": "BrandNewEvent"});
    assert!(matches!(
        map_hook(Client::Codex, &odd, &ctx()).unwrap(),
        Mapped::Ignored { .. }
    ));
}

#[test]
fn capability_matrix_is_honest_about_what_was_verified() {
    let rows = rows();
    assert_eq!(rows.len(), 18);
    for r in &rows {
        assert_eq!(r.cells.len(), SURFACES.len());
    }
    // only presence is runtime-verified; no hook/skill/MCP capability may claim runtime verification
    for r in rows.iter().skip(1) {
        for c in &r.cells {
            assert_ne!(
                c.0,
                Support::VerifiedRuntime,
                "{} claims runtime verification without a passing runtime test",
                r.capability
            );
        }
    }
    assert!(
        rows[0]
            .cells
            .iter()
            .any(|c| c.0 == Support::VerifiedRuntime)
    );
    for i in 0..SURFACES.len() {
        let m = manifest(i);
        for cap in m["capabilities"].as_array().unwrap() {
            assert_eq!(
                cap["usable"], false,
                "capability flags default to false until verified at runtime"
            );
        }
    }
    let md = render_markdown();
    assert!(md.contains("Antigravity IDE") && md.contains("UNSUPP") && md.contains("DOC"));
    assert_eq!(SOURCES.len(), 14);
    // the matrix agrees with the lifecycle table for unsupported Antigravity events
    let find = |name: &str| rows.iter().find(|r| r.capability == name).unwrap();
    for idx in [4, 5, 6] {
        assert_eq!(find("Pre-compaction").cells[idx].0, Support::Unsupported);
        assert_eq!(find("Session shutdown").cells[idx].0, Support::Unsupported);
    }
    assert_eq!(
        find("Session shutdown").cells[0].0,
        Support::VerifiedDocumentation
    );
}

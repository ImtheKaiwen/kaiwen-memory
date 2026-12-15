//! WP-06C.1: the generated API catalogue agrees with the generated OpenAPI contract, with the
//! daemon's actual router, and with every error code the code can emit.

use memory_core::ServiceError;
use memory_protocol::catalogue::{ERRORS, ErrorRetry, OPERATIONS, Retry, Surface, catalogue_json};
use memory_protocol::{http_status, openapi_json};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn doc() -> Value {
    serde_json::from_str(&openapi_json()).unwrap()
}

/// (METHOD, path with every parameter as `*`) of the OpenAPI document.
fn contract_routes() -> BTreeSet<(String, String)> {
    let d = doc();
    let mut out = BTreeSet::new();
    for (path, item) in d["paths"].as_object().unwrap() {
        for method in item.as_object().unwrap().keys() {
            let p: Vec<&str> = path
                .split('/')
                .filter(|s| !s.is_empty())
                .map(|s| if s.starts_with('{') { "*" } else { s })
                .collect();
            out.insert((method.to_uppercase(), format!("/{}", p.join("/"))));
        }
    }
    out
}

/// One match arm of the daemon's router: (METHOD, path pattern, arm body).
fn router_arms() -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (file, prefix) in [
        ("crates/memory-daemon/src/lib.rs", ""),
        ("crates/memory-daemon/src/routes_m3.rs", "v1/workspaces/*/"),
    ] {
        let src = std::fs::read_to_string(root().join(file)).unwrap();
        let lines: Vec<&str> = src.lines().collect();
        let starts: Vec<usize> = (0..lines.len())
            .filter(|&i| {
                let t = lines[i].trim_start();
                t.starts_with("(\"")
                    && t.contains("\", [")
                    && (t.contains("]) =>") || t.contains("]) => ("))
            })
            .collect();
        for (k, &i) in starts.iter().enumerate() {
            let t = lines[i].trim_start();
            let method = t[2..].split('"').next().unwrap().to_string();
            let inner = &t[t.find('[').unwrap() + 1..t.find(']').unwrap()];
            let end = starts
                .get(k + 1)
                .copied()
                .unwrap_or(lines.len().min(i + 60));
            let body = lines[i..end].join("\n");
            // `action @ ("pause" | "resume")` expands into two literal routes
            let mut variants = vec![String::new()];
            for seg in inner.split(", ") {
                let seg = seg.trim();
                let alts: Vec<String> = if let Some(a) = seg.split_once('@') {
                    a.1.trim()
                        .trim_matches(|c| c == '(' || c == ')')
                        .split('|')
                        .map(|x| x.trim().trim_matches('"').to_string())
                        .collect()
                } else if seg.starts_with('"') {
                    vec![seg.trim_matches('"').to_string()]
                } else {
                    vec!["*".to_string()]
                };
                variants = variants
                    .iter()
                    .flat_map(|v| alts.iter().map(move |a| format!("{v}/{a}")))
                    .collect();
            }
            for v in variants {
                let v = v.trim_start_matches('/');
                out.push((method.clone(), format!("/{prefix}{v}"), body.clone()));
            }
        }
    }
    out
}

#[test]
fn the_checked_in_catalogue_matches_the_code() {
    let on_disk = std::fs::read_to_string(root().join("contracts/api-catalogue.json"))
        .unwrap_or_default()
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk,
        catalogue_json(),
        "contracts/api-catalogue.json is stale: run `cargo run -p memory-protocol --bin gen-openapi`"
    );
}

#[test]
fn every_operation_has_exactly_one_catalogue_entry() {
    let d = doc();
    let mut ids = BTreeSet::new();
    for item in d["paths"].as_object().unwrap().values() {
        for op in item.as_object().unwrap().values() {
            assert!(ids.insert(op["operationId"].as_str().unwrap().to_string()));
        }
    }
    let table: BTreeSet<String> = OPERATIONS.iter().map(|o| o.0.to_string()).collect();
    assert_eq!(table.len(), OPERATIONS.len(), "duplicate catalogue entry");
    assert_eq!(ids, table);
    assert_eq!(ids.len(), 77, "the audited v1 surface");
}

#[test]
fn the_contract_version_constant_is_the_documented_one() {
    assert_eq!(
        doc()["info"]["version"],
        memory_protocol::openapi::CONTRACT_VERSION
    );
    let paths = doc();
    for p in paths["paths"].as_object().unwrap().keys() {
        assert!(p.starts_with(&format!("/{}/", memory_protocol::API_VERSION)));
    }
}

#[test]
fn the_daemon_router_serves_exactly_the_contract() {
    let mut arms: BTreeSet<(String, String)> =
        router_arms().into_iter().map(|(m, p, _)| (m, p)).collect();
    // health is answered before the route match (it is the one route without a principal)
    let lib = std::fs::read_to_string(root().join("crates/memory-daemon/src/lib.rs")).unwrap();
    if lib.contains(r#"method == "GET" && path == "/v1/health""#) {
        arms.insert(("GET".into(), "/v1/health".into()));
    }
    let contract = contract_routes();
    let missing: Vec<_> = contract.difference(&arms).collect();
    let extra: Vec<_> = arms.difference(&contract).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "documented but not routed: {missing:?}; routed but not documented: {extra:?}"
    );
}

#[test]
fn the_idempotency_key_claim_matches_what_the_router_passes_on() {
    let d = doc();
    let mut documented = BTreeSet::new();
    for (path, item) in d["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let takes = op["parameters"]
                .as_array()
                .is_some_and(|a| a.iter().any(|p| p["name"] == "Idempotency-Key"));
            if takes {
                let p: Vec<&str> = path
                    .split('/')
                    .filter(|s| !s.is_empty())
                    .map(|s| if s.starts_with('{') { "*" } else { s })
                    .collect();
                documented.insert((method.to_uppercase(), format!("/{}", p.join("/"))));
            }
            let id = op["operationId"].as_str().unwrap();
            let retry = OPERATIONS.iter().find(|o| o.0 == id).unwrap().2;
            assert_eq!(
                takes,
                retry == Retry::SameIdempotencyKey,
                "{id}: retry class and Idempotency-Key disagree"
            );
        }
    }
    let passed: BTreeSet<(String, String)> = router_arms()
        .into_iter()
        .filter(|(_, _, body)| body.contains("idem"))
        .map(|(m, p, _)| (m, p))
        .collect();
    assert_eq!(documented, passed);
}

#[test]
fn read_operations_are_the_only_safe_ones() {
    for (id, _, retry) in OPERATIONS {
        let op = doc()["paths"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|i| i.as_object().unwrap().iter())
            .find(|(_, o)| o["operationId"] == *id)
            .map(|(m, _)| m.clone())
            .unwrap();
        if *retry == Retry::Safe {
            assert!(
                op == "get" || ["search", "impact"].contains(id),
                "{id} is marked safe but is a {op}"
            );
        }
    }
}

fn service_error(code: &'static str) -> ServiceError {
    match code {
        "INVALID_ARGUMENT" => ServiceError::invalid("x", "y"),
        "UNAUTHENTICATED" => ServiceError::Unauthenticated,
        "FORBIDDEN" => ServiceError::Forbidden("x".into()),
        "NOT_FOUND" => ServiceError::NotFound,
        "CONFLICT" => ServiceError::Conflict {
            memory_id: "m".into(),
            expected: 1,
            actual: 2,
        },
        "ALREADY_EXISTS" => ServiceError::AlreadyExists("x".into()),
        "IDEMPOTENCY_MISMATCH" => ServiceError::IdempotencyMismatch,
        "QUEUE_FULL" => ServiceError::QueueFull,
        "TIMEOUT" => ServiceError::Timeout,
        "PAYLOAD_TOO_LARGE" => ServiceError::PayloadTooLarge("x".into()),
        "INTERNAL" => ServiceError::Internal("x".into()),
        other => ServiceError::Blocked {
            code: other,
            message: String::new(),
            items: Vec::new(),
        },
    }
}

#[test]
fn every_catalogued_status_is_the_status_the_daemon_sends() {
    // transport codes: this table restates `memory-daemon`'s mapping (the protocol crate cannot
    // depend on the daemon); the conformance probes check the real statuses of 404/405/415/400
    let transport = [
        ("RATE_LIMITED", 429),
        ("REQUEST_TIMEOUT", 408),
        ("HEADERS_TOO_LARGE", 431),
        ("NOT_IMPLEMENTED", 501),
        ("METHOD_NOT_ALLOWED", 405),
        ("UNSUPPORTED_MEDIA_TYPE", 415),
    ];
    let mut seen = BTreeSet::new();
    for (code, status, retry, unknown, surface, _) in ERRORS {
        assert!(seen.insert(*code), "{code} listed twice");
        if *surface == Surface::Transport {
            let t = transport.iter().find(|t| t.0 == *code).expect(code);
            assert_eq!(t.1, *status, "{code}");
        } else {
            assert_eq!(http_status(&service_error(code)), *status, "{code}");
            assert_eq!(service_error(code).code(), *code);
        }
        assert_eq!(*unknown, *retry == ErrorRetry::IfIdempotent, "{code}");
    }
}

/// Every error code the daemon, the service and the store can emit is catalogued. Codes of the MCP
/// adapter (`memory-agent`) are tool results of that surface, not HTTP responses.
#[test]
fn every_emitted_error_code_is_catalogued() {
    // names of event kinds and of indexing status reasons, which share the spelling of codes
    let not_errors = [
        "ASSISTANT_MESSAGE_CAPTURED",
        "USER_MESSAGE_CAPTURED",
        "TOOL_RESULT_CAPTURED",
        "SESSION_STARTED",
        "SESSION_RESUMED",
        "CHECKPOINT_REQUESTED",
        "CONTEXT_COMPACTION_STARTED",
        "CONTEXT_COMPACTION_COMPLETED",
        "SPACE_NOT_FOUND",
        "SPACE_MISMATCH",
        "STORE_ERROR",
        "SCHEDULER_START_FAILED",
        // an environment variable name
        "KAIWEN_ANCHOR_DIR",
    ];
    let markers = [
        "blocked(",
        "code:",
        "raw(",
        "simple_error(",
        "refuse(",
        "=>",
        ": &str =",
    ];
    let mut emitted = BTreeSet::new();
    for dir in [
        "crates/memory-core/src",
        "crates/memory-storage/src",
        "crates/memory-protocol/src",
        "crates/memory-daemon/src",
    ] {
        let mut stack = vec![root().join(dir)];
        let mut files = Vec::new();
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    files.push(p);
                }
            }
        }
        for p in files {
            let s = std::fs::read_to_string(&p).unwrap();
            for m in markers {
                let mut from = 0;
                while let Some(i) = s[from..].find(m) {
                    let mut j = from + i + m.len();
                    // `raw(403, "X"`: skip a status number
                    let rest = &s[j..];
                    let skip = rest.len() - rest.trim_start().len();
                    j += skip;
                    if m == "raw(" {
                        let digits = s[j..].chars().take_while(|c| c.is_ascii_digit()).count();
                        j += digits;
                        let rest = &s[j..];
                        j += rest.len() - rest.trim_start_matches([',', ' ', '\n', '\r']).len();
                    }
                    if s[j..].starts_with('"') {
                        let tok: String = s[j + 1..]
                            .chars()
                            .take_while(|c| {
                                c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_'
                            })
                            .collect();
                        if tok.len() >= 3
                            && s[j + 1 + tok.len()..].starts_with('"')
                            && (tok.contains('_') || tok.len() >= 6)
                        {
                            emitted.insert(tok);
                        }
                    }
                    from += i + m.len();
                }
            }
        }
    }
    let catalogued: BTreeSet<&str> = ERRORS.iter().map(|e| e.0).collect();
    let missing: Vec<&String> = emitted
        .iter()
        .filter(|c| !catalogued.contains(c.as_str()) && !not_errors.contains(&c.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "emitted but not catalogued: {missing:?}"
    );
    assert!(
        emitted.len() > 60,
        "the scan found too little: {}",
        emitted.len()
    );
}

// ---------------------------------------------------------------- contract 1.2.0 documentation

#[test]
fn the_evidence_kind_enum_is_the_one_the_daemon_validates() {
    let d = doc();
    let schemas = &d["components"]["schemas"];
    let documented: Vec<&str> = schemas["EvidenceKindDto"]["enum"]
        .as_array()
        .expect("EvidenceKindDto is an enum")
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    let validated: Vec<&str> = memory_core::validity::EvidenceKind::ALL
        .iter()
        .map(|k| k.as_str())
        .collect();
    assert_eq!(documented, validated);
    for (schema, field) in [("EvidenceRequest", "kind"), ("EvidenceRecordDto", "kind")] {
        let p = &schemas[schema]["properties"][field];
        assert!(
            p.to_string().contains("EvidenceKindDto"),
            "{schema}.{field}: {p}"
        );
    }
    // inline evidence of a memory body is free text and stays a string
    assert_eq!(
        schemas["EvidenceDto"]["properties"]["kind"]["type"],
        "string"
    );
}

#[test]
fn the_operation_header_is_documented_on_exactly_the_routes_that_take_it() {
    let d = doc();
    let mut with = BTreeSet::new();
    for (path, item) in d["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let has = op["parameters"].as_array().is_some_and(|ps| {
                ps.iter().any(|p| {
                    p["name"] == "Kaiwen-Operation" && p["in"] == "header" && p["required"] != true
                })
            });
            if has {
                with.insert(format!("{} {path}", method.to_uppercase()));
            }
        }
    }
    // mirrors `takes` in `memory-daemon/src/lib.rs` (guard, step 4)
    let expected: BTreeSet<String> = [
        "POST /v1/workspaces/{workspace_id}/memories",
        "PATCH /v1/workspaces/{workspace_id}/memories/{memory_id}",
        "POST /v1/workspaces/{workspace_id}/relations",
        "POST /v1/workspaces/{workspace_id}/checkpoints",
        "POST /v1/workspaces/{workspace_id}/events",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(with, expected);
}

#[test]
fn retry_after_is_documented_on_every_429_and_503_as_an_optional_integer() {
    let d = doc();
    let (mut n429, mut n503) = (0, 0);
    for item in d["paths"].as_object().unwrap().values() {
        for op in item.as_object().unwrap().values() {
            for (code, count) in [("429", &mut n429), ("503", &mut n503)] {
                let Some(r) = op["responses"].get(code) else {
                    continue;
                };
                *count += 1;
                let h = &r["headers"]["Retry-After"];
                assert_eq!(h["schema"]["type"], "integer", "{code}: {r}");
                assert_eq!(h["schema"]["minimum"], 1);
            }
        }
    }
    // every operation has a 503 (connection limit); every authenticated one a 429 (rate limit)
    assert_eq!(n503, 77);
    assert_eq!(n429, 77 - 1, "all but health");
}

#[test]
fn a_last_page_always_carries_next_cursor_as_null() {
    let d = doc();
    for schema in ["MemoryPageDto", "SearchPageDto", "CommitPageDto"] {
        let s = &d["components"]["schemas"][schema];
        assert!(
            s["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r == "next_cursor"),
            "{schema} must require next_cursor"
        );
        let t = s["properties"]["next_cursor"]["type"].to_string();
        assert!(t.contains("string") && t.contains("null"), "{schema}: {t}");
    }
    // serialization: the key is written, as null (no `skip_serializing_if`)
    let last = memory_protocol::MemoryPageDto {
        items: vec![],
        next_cursor: None,
    };
    let v = serde_json::to_value(&last).unwrap();
    assert!(v.as_object().unwrap().contains_key("next_cursor") && v["next_cursor"].is_null());
}

#[test]
fn the_unbounded_lists_are_exactly_those_without_cursor_or_limit() {
    let c: Value = serde_json::from_str(&catalogue_json()).unwrap();
    let mut found: Vec<&str> = c["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| {
            o["method"] == "GET"
                && o["operation_id"].as_str().unwrap().starts_with("list_")
                && o["cursor_pagination"] == false
                && o["bounded_limit"] == false
        })
        .map(|o| o["operation_id"].as_str().unwrap())
        .collect();
    found.sort();
    let mut listed: Vec<&str> = memory_protocol::catalogue::UNBOUNDED_LISTS.to_vec();
    listed.sort();
    assert_eq!(found, listed);
    assert_eq!(
        c["pagination"]["unbounded_lists"].as_array().unwrap().len(),
        7
    );
}

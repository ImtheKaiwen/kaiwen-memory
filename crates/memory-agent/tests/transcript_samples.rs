//! Manual check of the transcript parser against transcripts the owner explicitly authorized
//! (the synthetic live-test conversations). Ignored by default; nothing is scanned: only the
//! `.jsonl` files directly inside the named directory are read. Prints counts, never text.
//!
//! KAIWEN_TRANSCRIPT_SAMPLES=<dir> KAIWEN_TRANSCRIPT_PROJECT=<project dir> \
//! cargo test -p memory-agent --test transcript_samples -- --ignored --nocapture

use memory_agent::transcript::Source;
use memory_agent::{ClientKind, Profile, Root};
use serde_json::{Value, json};
use std::path::PathBuf;

#[test]
#[ignore = "needs explicitly authorized sample transcripts"]
fn authorized_samples_yield_every_assistant_text_once_and_nothing_else() {
    let var = |n: &str| PathBuf::from(std::env::var_os(n).unwrap_or_else(|| panic!("set {n}")));
    let samples = var("KAIWEN_TRANSCRIPT_SAMPLES");
    let project = std::fs::canonicalize(var("KAIWEN_TRANSCRIPT_PROJECT")).unwrap();
    let root = Root {
        dir: project,
        workspace_id: "ws_sample".into(),
        project_id: None,
        transcripts_since: Some("2000-01-01T00:00:00Z".into()),
    };
    let mut checked = 0;
    for path in std::fs::read_dir(&samples)
        .unwrap()
        .flatten()
        .map(|e| e.path())
    {
        if path.extension().is_none_or(|e| e != "jsonl") {
            continue;
        }
        let lines: Vec<Value> = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let codex = lines[0]["type"] == "session_meta";
        let (client, native) = if codex {
            (ClientKind::Codex, lines[0]["payload"]["id"].clone())
        } else {
            let id = lines.iter().find_map(|l| l.get("sessionId")).unwrap();
            (ClientKind::ClaudeCode, id.clone())
        };
        // what the file holds as visible assistant text
        let mut expected = Vec::new();
        let mut hidden = 0;
        for l in &lines {
            let (role, content, kind) = if codex {
                let p = &l["payload"];
                if p["type"] == "reasoning" {
                    hidden += 1;
                }
                (&p["role"], &p["content"], "output_text")
            } else {
                (&l["type"], &l["message"]["content"], "text")
            };
            for b in content.as_array().into_iter().flatten() {
                hidden += usize::from(b["type"] == "thinking");
                if role == "assistant" && b["type"] == kind {
                    expected.push(b["text"].as_str().unwrap().to_string());
                }
            }
        }
        let profile = Profile {
            transcript_root: Some(samples.clone()),
            ..serde_json::from_value(json!({"principal_id": "pr_sample", "roots": []})).unwrap()
        };
        let profile = Profile {
            roots: vec![root.clone()],
            ..profile
        };
        let source = Source {
            client,
            profile: &profile,
            root: &root,
            native_session: native.as_str().unwrap(),
        };
        let batch = source.read(&path, None, false).unwrap().unwrap();
        let got: Vec<&str> = batch
            .records
            .iter()
            .map(|r| r.payload["text"].as_str().unwrap())
            .collect();
        println!(
            "{}: {} lines, {} assistant texts expected, {} captured, {hidden} reasoning blocks skipped",
            client.as_str(),
            lines.len(),
            expected.len(),
            got.len()
        );
        assert_eq!(got.len(), expected.len());
        // redaction may change a text; these synthetic ones hold no secret
        assert!(got.iter().zip(&expected).all(|(g, e)| g == e));
        // a second read from the saved cursor takes nothing again
        let again = source
            .read(&path, Some(&batch.cursor), batch.verified)
            .unwrap()
            .unwrap();
        assert!(again.records.is_empty());
        println!("native session id: {}", native.as_str().unwrap());
        checked += 1;
    }
    assert!(checked > 0);
}

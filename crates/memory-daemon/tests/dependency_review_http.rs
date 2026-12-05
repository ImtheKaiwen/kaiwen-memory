//! ADR-0038: records awaiting review are announced, never delivered as current, and never leak.
//! Reproduces the M4 live K5 failure with synthetic English fixtures. Real daemon, real HTTP.

use memory_daemon::client::Client;
use memory_daemon::{Daemon, DaemonOptions};
use memory_storage::{InitOptions, VaultConfig, init_vault};
use serde_json::{Value, json};
use tempfile::TempDir;

struct Fx {
    _dir: TempDir,
    daemon: Option<Daemon>,
    owner: Client,
    base: String,
    ws: String,
}

impl Drop for Fx {
    fn drop(&mut self) {
        if let Some(d) = self.daemon.take() {
            d.stop();
        }
    }
}

fn call(c: &Client, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
    let r = c.send(m, p, b.as_ref(), &[]).unwrap();
    (r.status, r.json())
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn fx() -> Fx {
    let dir = TempDir::new().unwrap();
    let init = init_vault(
        dir.path(),
        &InitOptions {
            config: VaultConfig::default(),
            ..Default::default()
        },
    )
    .unwrap();
    let daemon = Daemon::start(DaemonOptions::new(dir.path())).unwrap();
    let owner = Client::new(daemon.addr(), Some(init.owner_token));
    let (status, w) = call(&owner, "POST", "/v1/workspaces", Some(json!({"name": "w"})));
    assert!(status < 300, "{w}");
    let ws = s(&w["id"]);
    Fx {
        _dir: dir,
        daemon: Some(daemon),
        owner,
        base: format!("/v1/workspaces/{ws}"),
        ws,
    }
}

impl Fx {
    fn ok(&self, m: &str, path: &str, b: Option<Value>) -> Value {
        let (status, j) = call(&self.owner, m, &format!("{}{path}", self.base), b);
        assert!(status < 300, "{m} {path}: {status} {j}");
        j
    }
    fn mem(&self, title: &str, project: Option<&str>) -> String {
        s(&self.ok(
            "POST",
            "/memories",
            Some(
                json!({"title": title, "content": format!("{title} body"), "project_id": project}),
            ),
        )["memory"]["id"])
    }
    fn project(&self, name: &str) -> String {
        s(&self.ok("POST", "/projects", Some(json!({"name": name})))["id"])
    }
    fn depends(&self, dependent: &str, support: &str) {
        self.ok(
            "POST",
            "/relations",
            Some(json!({"kind": "depends_on", "src": dependent, "dst": support})),
        );
    }
    fn edit(&self, id: &str, content: &str) {
        let rev = self.get(id)["revision"].as_u64().unwrap();
        self.ok(
            "PATCH",
            &format!("/memories/{id}"),
            Some(json!({"expected_revision": rev, "content": content})),
        );
    }
    fn get(&self, id: &str) -> Value {
        self.ok("GET", &format!("/memories/{id}"), None)
    }
    fn search(&self, q: &str) -> Value {
        self.ok("POST", "/search", Some(json!({"query": q})))
    }
    fn session(&self) -> String {
        s(&self.ok("POST", "/sessions", Some(json!({"client_type": "owner"})))["id"])
    }
    /// A provider-bound agent; `shared` are the records its provider may receive.
    fn cloud_agent(&self, shared: &[&str]) -> Client {
        let (status, c) = call(
            &self.owner,
            "POST",
            "/v1/principals",
            Some(json!({"name": "cloud-agent", "kind": "agent"})),
        );
        assert!(status < 300, "{c}");
        let id = s(&c["principal"]["id"]);
        self.ok(
            "PUT",
            &format!("/grants/{id}"),
            Some(json!({"read": true, "write": true})),
        );
        self.ok(
            "PUT",
            "/sharing/providers",
            Some(json!({"name": "cloud", "level": "external"})),
        );
        self.ok(
            "PUT",
            "/sharing/bindings",
            Some(json!({"principal_id": id, "destination": "cloud"})),
        );
        for m in shared {
            self.label(m, "shareable");
        }
        Client::new(self.owner.addr, Some(s(&c["token"])))
    }
    fn label(&self, id: &str, privacy: &str) {
        self.ok(
            "PUT",
            &format!("/sharing/memories/{id}"),
            Some(json!({"privacy": privacy})),
        );
    }
}

fn read(c: &Client, f: &Fx, m: &str, path: &str, b: Option<Value>) -> Value {
    let (status, j) = call(c, m, &format!("{}{path}", f.base), b);
    assert!(status < 300, "{m} {path}: {status} {j}");
    j
}

fn hit<'a>(page: &'a Value, id: &str) -> Option<&'a Value> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["memory"])
        .find(|m| m["id"] == id)
}

fn listed(review: &Value) -> Vec<String> {
    review["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| s(&d["memory_id"]))
        .collect()
}

fn none() -> Value {
    json!({"needs_review_count": 0, "dependents": [], "complete": true})
}

#[test]
fn the_live_k5_case_is_announced_by_recall_get_and_context() {
    let f = fx();
    let decision = f.mem("Lantern dead-letter queue is HERON", None);
    let plan = f.mem("Lantern overflow test plan", None);
    f.depends(&plan, &decision);
    // a current memory with no affected dependent says so authoritatively
    assert_eq!(f.get(&decision)["dependency_review"], none());

    f.edit(&decision, "Lantern dead-letter queue is PLOVER");

    // current-only search is unchanged: the dependent is still absent...
    let page = f.search("Lantern");
    assert!(hit(&page, &plan).is_none(), "{page}");
    // ...but the record it depends on now says that something awaits review
    let review = &hit(&page, &decision).unwrap()["dependency_review"];
    assert_eq!(
        *review,
        json!({"needs_review_count": 1, "complete": true, "dependents":
               [{"memory_id": plan, "relation": "depends_on", "validity": "needs_review", "depth": 1}]})
    );
    let got = f.get(&decision);
    assert_eq!(got["dependency_review"], *review);
    // metadata only: no text of the unverified record
    assert!(!got.to_string().contains("overflow test plan"), "{got}");

    let ctx = f.ok(
        "POST",
        "/context",
        Some(json!({"session_id": f.session(), "query": "Lantern"})),
    );
    let text = s(&ctx["text"]);
    assert!(
        text.contains(&format!(
            "- REVIEW {decision}@2: dependents awaiting review"
        )),
        "{text}"
    );
    assert!(text.contains(&plan), "{text}");
    assert!(!text.contains("overflow test plan"), "{text}");
    assert!(!text.contains(&format!("[{plan}@")), "{text}");

    // the receipt carries the warning and the replay reproduces it exactly
    let id = s(&ctx["context_id"]);
    let receipt = f.ok("GET", &format!("/context/{id}"), None);
    assert!(receipt.to_string().contains(&plan), "{receipt}");
    let replay = f.ok("GET", &format!("/context/{id}/replay"), None);
    assert_eq!(replay["fidelity"], "exact", "{replay}");
    assert_eq!(replay["text"], ctx["text"]);

    // a delta after revalidation resends the entry without the warning
    let session = f.session();
    let base = f.ok(
        "POST",
        "/context",
        Some(json!({"session_id": session, "query": "Lantern"})),
    );
    let base_id = s(&base["context_id"]);
    for state in ["dispatched", "confirmed"] {
        f.ok(
            "POST",
            &format!("/context/{base_id}/delivery"),
            Some(json!({"state": state})),
        );
    }
    f.ok(
        "POST",
        &format!("/memories/{plan}/revalidate"),
        Some(json!({"expected_revision": 1})),
    );
    assert_eq!(f.get(&decision)["dependency_review"], none());
    let delta = f.ok(
        "POST",
        "/context",
        Some(json!({"session_id": session, "query": "Lantern", "base_context_id": base_id})),
    );
    let text = s(&delta["text"]);
    assert_eq!(delta["receipt"]["kind"], "delta", "{delta}");
    assert!(text.contains(&format!("[{decision}@2")), "{text}");
    assert!(!text.contains("REVIEW "), "{text}");
    let replay = f.ok(
        "GET",
        &format!("/context/{}/replay", s(&delta["context_id"])),
        None,
    );
    assert_eq!(replay["fidelity"], "exact", "{replay}");
}

#[test]
fn a_withheld_dependent_changes_nothing_a_bound_agent_can_observe() {
    let f = fx();
    let decision = f.mem("codec decision", None);
    let secret = f.mem("codec secret plan", None);
    let beyond = f.mem("codec shared beyond", None);
    // beyond depends on secret depends on decision: the only path runs through a withheld record
    f.depends(&secret, &decision);
    f.depends(&beyond, &secret);
    let agent = f.cloud_agent(&[&decision, &beyond]);
    f.edit(&decision, "codec changed");
    assert_eq!(f.get(&secret)["validity"], "needs_review");

    let got = read(&agent, &f, "GET", &format!("/memories/{decision}"), None);
    assert_eq!(got["dependency_review"], none(), "{got}");
    let page = read(
        &agent,
        &f,
        "POST",
        "/search",
        Some(json!({"query": "codec"})),
    );
    let (status, session) = call(
        &agent,
        "POST",
        &format!("{}/sessions", f.base),
        Some(json!({"client_type": "claude-code"})),
    );
    assert!(status < 300, "{session}");
    let ctx = read(
        &agent,
        &f,
        "POST",
        "/context",
        Some(json!({"session_id": session["id"], "query": "codec"})),
    );
    let receipt = read(
        &agent,
        &f,
        "GET",
        &format!("/context/{}", s(&ctx["context_id"])),
        None,
    );
    for seen in [&got, &page, &ctx, &receipt] {
        assert!(!seen.to_string().contains(&secret), "{seen}");
        assert!(!seen.to_string().contains("secret plan"), "{seen}");
    }
    assert!(!s(&ctx["text"]).contains("REVIEW "), "{ctx}");
    // the owner sees both
    assert_eq!(
        f.get(&decision)["dependency_review"]["needs_review_count"],
        2
    );

    // a policy change after compilation removes the warning from receipt and replay
    f.label(&secret, "shareable");
    let ctx = read(
        &agent,
        &f,
        "POST",
        "/context",
        Some(json!({"session_id": session["id"], "query": "codec"})),
    );
    assert!(s(&ctx["text"]).contains(&secret), "{ctx}");
    let id = s(&ctx["context_id"]);
    f.label(&secret, "local_only");
    let receipt = read(&agent, &f, "GET", &format!("/context/{id}"), None);
    assert!(!receipt.to_string().contains(&secret), "{receipt}");
    assert_eq!(receipt["redacted"], true, "{receipt}");
    let replay = read(&agent, &f, "GET", &format!("/context/{id}/replay"), None);
    assert!(!replay.to_string().contains(&secret), "{replay}");
    assert_ne!(replay["fidelity"], "exact", "{replay}");
}

#[test]
fn dependents_stay_inside_the_project_and_the_workspace() {
    let f = fx();
    let (a, b) = (f.project("alpha"), f.project("beta"));
    let decision = f.mem("codec decision", Some(&a));
    let near = f.mem("codec near", Some(&a));
    let global = f.mem("codec global", None);
    let far = f.mem("codec far", Some(&b));
    for d in [&near, &global, &far] {
        f.depends(d, &decision);
    }
    f.edit(&decision, "codec changed");
    let mut want = vec![near.clone(), global.clone()];
    want.sort();
    for review in [
        f.get(&decision)["dependency_review"].clone(),
        hit(
            &f.ok(
                "POST",
                "/search",
                Some(json!({"query": "codec", "project_id": a})),
            ),
            &decision,
        )
        .unwrap()["dependency_review"]
            .clone(),
    ] {
        assert_eq!(listed(&review), want, "{review}");
        assert_eq!(review["needs_review_count"], 2);
        assert_eq!(review["complete"], true);
    }
    let ctx = f.ok(
        "POST",
        "/context",
        Some(json!({"session_id": f.session(), "project_id": a, "query": "codec"})),
    );
    assert!(!ctx.to_string().contains(&far), "{ctx}");

    // another workspace can neither link to the record nor read its status
    let (_, other) = call(
        &f.owner,
        "POST",
        "/v1/workspaces",
        Some(json!({"name": "o"})),
    );
    let other = format!("/v1/workspaces/{}", s(&other["id"]));
    assert_ne!(other, format!("/v1/workspaces/{}", f.ws));
    let (_, stranger) = call(
        &f.owner,
        "POST",
        &format!("{other}/memories"),
        Some(json!({"title": "codec stranger", "content": "x"})),
    );
    let (status, _) = call(
        &f.owner,
        "POST",
        &format!("{other}/relations"),
        Some(json!({"kind": "depends_on", "src": stranger["memory"]["id"], "dst": decision})),
    );
    assert!(status >= 400);
    let (status, _) = call(
        &f.owner,
        "GET",
        &format!("{other}/memories/{decision}"),
        None,
    );
    assert_eq!(status, 404);
}

#[test]
fn multiple_and_transitive_dependents_are_listed_with_their_depth() {
    let f = fx();
    let root = f.mem("root", None);
    let (one, two, three) = (f.mem("one", None), f.mem("two", None), f.mem("three", None));
    f.depends(&one, &root);
    f.depends(&two, &root);
    f.depends(&three, &one);
    f.edit(&root, "changed");
    let review = f.get(&root)["dependency_review"].clone();
    assert_eq!(review["needs_review_count"], 3, "{review}");
    assert_eq!(review["complete"], true);
    let depth = |id: &str| {
        review["dependents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["memory_id"] == id)
            .unwrap()["depth"]
            .as_u64()
            .unwrap()
    };
    assert_eq!((depth(&one), depth(&two), depth(&three)), (1, 1, 2));
}

#[test]
fn a_long_list_is_cut_and_says_so() {
    let f = fx();
    let root = f.mem("root", None);
    for i in 0..12 {
        let d = f.mem(&format!("dependent {i}"), None);
        f.depends(&d, &root);
    }
    f.edit(&root, "changed");
    let review = f.get(&root)["dependency_review"].clone();
    assert_eq!(review["needs_review_count"], 12, "{review}");
    assert_eq!(listed(&review).len(), 10);
    assert_eq!(review["complete"], false);

    // the compiler keeps its budget, never splits an entry from its warning, and says incomplete
    for budget in [200, 2000] {
        let (status, ctx) = call(
            &f.owner,
            "POST",
            &format!("{}/context", f.base),
            Some(json!({"session_id": f.session(), "query": "root", "budget_tokens": budget})),
        );
        assert!(status < 300, "{ctx}");
        let text = s(&ctx["text"]);
        assert!(text.len() <= budget * 4, "{}", text.len());
        assert_eq!(
            text.contains(&format!("[{root}@")),
            text.contains(&format!("- REVIEW {root}@")),
            "{text}"
        );
        assert_eq!(ctx["receipt"]["complete"], false, "{ctx}");
    }
}

#[test]
fn a_redacted_dependent_is_named_but_none_of_its_text_survives() {
    let f = fx();
    let root = f.mem("root", None);
    let gone = f.mem("erase me", None);
    f.depends(&gone, &root);
    f.edit(&root, "changed");
    assert_eq!(
        listed(&f.get(&root)["dependency_review"]),
        vec![gone.clone()]
    );
    let plan = f.ok(
        "POST",
        "/redactions",
        Some(json!({"memory_ids": [gone], "dry_run": true})),
    );
    f.ok(
        "POST",
        "/redactions",
        Some(json!({"memory_ids": [gone], "confirm": plan["token"]})),
    );
    // the record survives redaction as an emptied record awaiting review: its identifier stays
    // listed, as in ordinary retrieval, and none of its former text appears
    let got = f.get(&root);
    assert!(!got.to_string().contains("erase me"), "{got}");
    assert_eq!(listed(&got["dependency_review"]), vec![gone.clone()]);
    assert_eq!(f.get(&gone)["content"], "[redacted]");
}

#[test]
fn a_status_read_during_revisions_matches_the_revision_it_comes_with() {
    let f = fx();
    let root = f.mem("root", None);
    let child = f.mem("child", None);
    f.depends(&child, &root);
    // revision 1 has nothing to review; every later revision flags the child. A status taken from
    // a different state than the record would break that equivalence.
    let reader = Client::new(f.owner.addr, f.owner.token.clone());
    let path = format!("{}/memories/{root}", f.base);
    let watching = std::thread::spawn(move || {
        for _ in 0..200 {
            let (status, got) = call(&reader, "GET", &path, None);
            assert_eq!(status, 200, "{got}");
            let flagged = got["dependency_review"]["needs_review_count"] == 1;
            assert_eq!(flagged, got["revision"] != 1, "{got}");
        }
    });
    for i in 0..20 {
        f.edit(&root, &format!("revision {i}"));
    }
    watching.join().unwrap();
}

/// Depth bound 8: exactly 8 levels are complete, a 9th is neither listed nor counted and the answer
/// says incomplete. A withheld 9th level leaves the bound agent's answer complete.
#[test]
fn the_depth_bound_is_exact_and_a_withheld_level_does_not_reveal_itself() {
    let f = fx();
    let chain = |name: &str, levels: usize| -> Vec<String> {
        let c: Vec<String> = (0..=levels)
            .map(|i| f.mem(&format!("{name} {i}"), None))
            .collect();
        for i in 1..=levels {
            f.depends(&c[i], &c[i - 1]);
        }
        f.edit(&c[0], "changed");
        c
    };
    let exact = chain("eight", 8);
    let review = f.get(&exact[0])["dependency_review"].clone();
    assert_eq!(review["needs_review_count"], 8, "{review}");
    assert_eq!(review["complete"], true, "{review}");

    let deeper = chain("nine", 9);
    let owner = f.get(&deeper[0])["dependency_review"].clone();
    assert_eq!(owner["needs_review_count"], 8, "{owner}");
    assert_eq!(owner["complete"], false, "{owner}");
    assert!(!listed(&owner).contains(&deeper[9]), "{owner}");

    // the 9th level is withheld from this agent: its answer is complete and never mentions it
    let shared: Vec<&str> = deeper[..9].iter().map(String::as_str).collect();
    let agent = f.cloud_agent(&shared);
    let seen = read(&agent, &f, "GET", &format!("/memories/{}", deeper[0]), None);
    assert_eq!(seen["dependency_review"]["needs_review_count"], 8, "{seen}");
    assert_eq!(seen["dependency_review"]["complete"], true, "{seen}");
    assert!(!seen.to_string().contains(&deeper[9]), "{seen}");
}

/// Node bound 100, shown with current dependents so that the list bound plays no part.
#[test]
fn the_node_bound_is_exact_and_withheld_records_do_not_use_it_up() {
    let f = fx();
    let root = f.mem("root", None);
    let dependents: Vec<String> = (0..100).map(|i| f.mem(&format!("d{i}"), None)).collect();
    for d in &dependents {
        f.depends(d, &root);
    }
    assert_eq!(f.get(&root)["dependency_review"], none());

    let mut shared: Vec<&str> = dependents.iter().map(String::as_str).collect();
    shared.push(&root);
    let agent = f.cloud_agent(&shared);
    let hidden = f.mem("hidden", None);
    f.depends(&hidden, &root);

    // the owner examines 101: nothing found, but that is not an authoritative "nothing"
    assert_eq!(
        f.get(&root)["dependency_review"],
        json!({"needs_review_count": 0, "dependents": [], "complete": false})
    );
    let path = format!("/memories/{root}");
    let seen = read(&agent, &f, "GET", &path, None);
    assert_eq!(seen["dependency_review"], none(), "{seen}");
    assert!(!seen.to_string().contains(&hidden), "{seen}");

    // the compiler says the same thing in words
    let ctx = f.ok(
        "POST",
        "/context",
        Some(json!({"session_id": f.session(), "query": "root"})),
    );
    let text = s(&ctx["text"]);
    assert!(
        text.contains(&format!("- REVIEW {root}@1: dependent check incomplete")),
        "{text}"
    );
    assert_eq!(ctx["receipt"]["complete"], false, "{ctx}");
}

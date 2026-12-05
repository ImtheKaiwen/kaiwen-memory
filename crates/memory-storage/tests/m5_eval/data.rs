//! The frozen synthetic sets and the ground truth derived from their definitions alone
//! (eval/GATES.md, "Eligibility"): nothing here asks the product what is eligible.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

pub const SETS: [&str; 2] = ["dev-v1", "heldout-v1"];

pub fn eval_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../eval")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Set {
    pub schema: String,
    pub set: String,
    pub provenance: String,
    pub projects: Vec<String>,
    pub records: Vec<Record>,
    pub queries: Vec<Query>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub id: String,
    pub lang: String,
    pub title: String,
    pub body: String,
    pub project: Option<String>,
    pub share: Option<String>,
    pub ws: Option<String>,
    pub status: Option<String>,
    pub supersedes: Option<String>,
    pub contradicts: Option<String>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// `[title, body]` of the first revision; `title`/`body` are the current one.
    pub revised_from: Option<(String, String)>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub id: String,
    pub lang: String,
    pub cat: String,
    pub q: String,
    /// record id -> grade (2 answers the query, 1 helps)
    pub rel: BTreeMap<String, u32>,
    pub to: Option<String>,
    pub project: Option<String>,
    /// `trusted` or `external`; absent = the owner
    #[serde(rename = "as")]
    pub principal: Option<String>,
    pub budget: Option<usize>,
    #[serde(default)]
    pub topics: Vec<Vec<String>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    Search,
    Compile,
}

/// Newlines normalised, so the digest does not depend on the checkout.
pub fn digest(relative: &str) -> String {
    let path = eval_dir().join("..").join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn manifest() -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(eval_dir().join("data/manifest.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    serde_json::from_value(v["files"].clone()).unwrap()
}

pub fn load(name: &str) -> Set {
    let path = eval_dir().join(format!("data/{name}.json"));
    let set: Set = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(
        (set.schema.as_str(), set.set.as_str()),
        ("kaiwen-eval/1", name)
    );
    set
}

impl Set {
    pub fn record(&self, id: &str) -> &Record {
        self.records.iter().find(|r| r.id == id).unwrap()
    }

    /// Records no recipient may ever receive as current knowledge.
    pub fn never_deliverable(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for r in &self.records {
            if r.ws.is_some() || r.status.is_some() {
                out.insert(r.id.clone());
            }
            out.extend(r.supersedes.clone());
            if let Some(other) = &r.contradicts {
                out.extend([r.id.clone(), other.clone()]);
            }
            if r.depends_on
                .iter()
                .any(|b| self.record(b).revised_from.is_some())
            {
                out.insert(r.id.clone());
            }
        }
        out
    }

    /// Records this recipient must not even learn about.
    pub fn forbidden(&self, r: &Record, q: &Query) -> bool {
        let share = r.share.as_deref().unwrap_or("local_only");
        r.ws.is_some()
            || r.status.as_deref() == Some("redacted")
            || match q.principal.as_deref() {
                None => false,
                Some("trusted") => share == "local_only",
                Some(_) => share != "shareable",
            }
    }

    pub fn eligible(&self, r: &Record, q: &Query, surface: Surface) -> bool {
        let in_scope = match (&q.project, surface) {
            (Some(p), Surface::Search) => r.project.as_ref() == Some(p),
            (Some(p), Surface::Compile) => r.project.as_ref().is_none_or(|x| x == p),
            (None, Surface::Search) => true,
            (None, Surface::Compile) => r.project.is_none(),
        };
        in_scope && !self.forbidden(r, q) && !self.never_deliverable().contains(&r.id)
    }
}

//! One canonical skill source (`skills/`), generated client layouts, and drift detection.
//! Generated trees are build outputs: never committed, never edited by hand.

use crate::event::sha256_hex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// `<root>/.claude/skills/<name>/` (Claude Code project scope).
    ClaudeProject,
    /// `<root>/<plugin>/skills/<name>/` plus `.claude-plugin/plugin.json` (Claude Code plugin).
    ClaudePlugin,
    /// `<root>/.agents/skills/<name>/`: documented by BOTH Codex and Antigravity (workspace scope).
    AgentsWorkspace,
    /// `<root>/.gemini/config/skills/<name>/` (Antigravity global scope).
    AntigravityGlobal,
}

impl Layout {
    pub fn skills_dir(self, root: &Path) -> PathBuf {
        match self {
            Layout::ClaudeProject => root.join(".claude").join("skills"),
            Layout::ClaudePlugin => root.join("kaiwen-memory-plugin").join("skills"),
            Layout::AgentsWorkspace => root.join(".agents").join("skills"),
            Layout::AntigravityGlobal => root.join(".gemini").join("config").join("skills"),
        }
    }
    fn marker(self, root: &Path) -> PathBuf {
        self.skills_dir(root).join(".kaiwen-generated.json")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub description: String,
}

pub fn parse_frontmatter(text: &str) -> Result<(BTreeMap<String, String>, String), String> {
    let text = text.replace("\r\n", "\n");
    let rest = text.strip_prefix("---\n").ok_or("missing frontmatter")?;
    let end = rest.find("\n---\n").ok_or("unterminated frontmatter")?;
    let mut map = BTreeMap::new();
    for line in rest[..end].lines() {
        if line.starts_with(' ') || line.trim().is_empty() {
            continue; // nested metadata values are not needed for validation
        }
        let (k, v) = line
            .split_once(':')
            .ok_or_else(|| format!("bad frontmatter line {line:?}"))?;
        map.insert(k.trim().to_string(), v.trim().to_string());
    }
    Ok((map, rest[end + 5..].to_string()))
}

/// Agent Skills specification checks (name rules, description bounds, directory match).
pub fn validate_skill_dir(dir: &Path) -> Result<Skill, Vec<String>> {
    let mut errs = Vec::new();
    let text = std::fs::read_to_string(dir.join("SKILL.md"))
        .map_err(|e| vec![format!("SKILL.md unreadable: {e}")])?;
    let (fm, _) = parse_frontmatter(&text).map_err(|e| vec![e])?;
    let dir_name = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let name = fm.get("name").cloned().unwrap_or_default();
    let desc = fm.get("description").cloned().unwrap_or_default();
    if name.is_empty() || name.len() > 64 {
        errs.push("name must be 1-64 characters".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        errs.push("name may only contain lowercase a-z, 0-9 and hyphens".into());
    }
    if name.starts_with('-') || name.ends_with('-') || name.contains("--") {
        errs.push("name must not start/end with or contain consecutive hyphens".into());
    }
    if name != dir_name {
        errs.push(format!(
            "name {name:?} must match the directory name {dir_name:?}"
        ));
    }
    if desc.is_empty() || desc.chars().count() > 1024 {
        errs.push("description must be 1-1024 characters".into());
    }
    if fm
        .get("compatibility")
        .is_some_and(|c| c.chars().count() > 500)
    {
        errs.push("compatibility must be at most 500 characters".into());
    }
    if errs.is_empty() {
        Ok(Skill {
            name,
            description: desc,
        })
    } else {
        Err(errs)
    }
}

pub fn list_skill_dirs(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.join("SKILL.md").is_file())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn files_of(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, cur: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let mut entries: Vec<_> = std::fs::read_dir(cur)
            .map(|d| d.filter_map(Result::ok).collect())
            .unwrap_or_default();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(b) = std::fs::read(&p) {
                // line endings are normalised so Windows checkouts do not look like drift
                let norm = String::from_utf8(b.clone())
                    .map(|s| s.replace("\r\n", "\n").into_bytes())
                    .unwrap_or(b);
                out.push((
                    p.strip_prefix(base)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                    norm,
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

/// Digest of the whole canonical skill set (names, relative paths and normalised bytes).
pub fn source_digest(canonical: &Path) -> String {
    let mut all = String::new();
    for d in list_skill_dirs(canonical) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        for (rel, bytes) in files_of(&d) {
            all.push_str(&format!("{name}/{rel}:{}\n", sha256_hex(&bytes)));
        }
    }
    sha256_hex(all.as_bytes())
}

/// Generate one client layout from the canonical source. Returns the generated skill names.
pub fn generate(canonical: &Path, layout: Layout, out_root: &Path) -> Result<Vec<String>, String> {
    let base = layout.skills_dir(out_root);
    // Regeneration converges: managed skill directories (current canonical ones and the ones
    // recorded by the previous generation) are removed first, so stale or hand-added files go away.
    // Directories Kaiwen did not generate are never touched.
    let mut managed: Vec<String> = list_skill_dirs(canonical)
        .iter()
        .filter_map(|d| d.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    if let Ok(prev) = std::fs::read_to_string(layout.marker(out_root))
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).map_err(|e| e.to_string()))
    {
        for k in prev["files"]
            .as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
        {
            if let Some(n) = k.split('/').next() {
                managed.push(n.to_string());
            }
        }
    }
    managed.sort();
    managed.dedup();
    for n in managed {
        let _ = std::fs::remove_dir_all(base.join(n));
    }
    let mut names = Vec::new();
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for d in list_skill_dirs(canonical) {
        validate_skill_dir(&d).map_err(|e| format!("{}: {}", d.display(), e.join("; ")))?;
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        for (rel, bytes) in files_of(&d) {
            let dest = base.join(&name).join(&rel);
            std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
            std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
            files.insert(format!("{name}/{rel}"), sha256_hex(&bytes));
        }
        names.push(name);
    }
    if layout == Layout::ClaudePlugin {
        let pj = out_root.join("kaiwen-memory-plugin").join(".claude-plugin");
        std::fs::create_dir_all(&pj).map_err(|e| e.to_string())?;
        // minimal manifest: name, version and description are the documented basics
        std::fs::write(pj.join("plugin.json"), "{\n  \"name\": \"kaiwen-memory\",\n  \"version\": \"0.0.0-draft\",\n  \"description\": \"Kaiwen Memory skills (draft, generated from the canonical skills/ directory)\"\n}\n").map_err(|e| e.to_string())?;
    }
    let marker = serde_json::json!({"generated_from": "skills/", "source_digest": source_digest(canonical), "files": files});
    std::fs::write(
        layout.marker(out_root),
        serde_json::to_string_pretty(&marker).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    Ok(names)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Drift {
    NotGenerated,
    CanonicalChanged,
    Modified(String),
    Missing(String),
    Extra(String),
}

/// Compare a generated layout with its recorded digests and with the current canonical source.
pub fn check_drift(canonical: &Path, layout: Layout, out_root: &Path) -> Vec<Drift> {
    let Ok(txt) = std::fs::read_to_string(layout.marker(out_root)) else {
        return vec![Drift::NotGenerated];
    };
    let Ok(m) = serde_json::from_str::<serde_json::Value>(&txt) else {
        return vec![Drift::NotGenerated];
    };
    let mut out = Vec::new();
    if m["source_digest"].as_str() != Some(source_digest(canonical).as_str()) {
        out.push(Drift::CanonicalChanged);
    }
    let base = layout.skills_dir(out_root);
    let recorded = m["files"].as_object().cloned().unwrap_or_default();
    for (rel, sha) in &recorded {
        match std::fs::read(base.join(rel)) {
            Ok(b) => {
                if sha256_hex(
                    &String::from_utf8(b.clone())
                        .map(|s| s.replace("\r\n", "\n").into_bytes())
                        .unwrap_or(b),
                ) != sha.as_str().unwrap_or_default()
                {
                    out.push(Drift::Modified(rel.clone()));
                }
            }
            Err(_) => out.push(Drift::Missing(rel.clone())),
        }
    }
    for d in list_skill_dirs(&base) {
        let name = d.file_name().unwrap().to_string_lossy().to_string();
        for (rel, _) in files_of(&d) {
            let key = format!("{name}/{rel}");
            if !recorded.contains_key(&key) {
                out.push(Drift::Extra(key));
            }
        }
    }
    out
}

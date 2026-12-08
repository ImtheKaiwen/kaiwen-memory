//! Offline model packaging tool: `pack`, `verify`, `install`, `list`.
//!
//! It reads and writes only the directories named on the command line. It has no network code.
//! `pack` works in place on a directory that already holds the downloaded files: it hashes them,
//! checks them against upstream hashes given with `--expect`, copies the notice file in, and
//! writes `kaiwen-model.json`. `install` shows the preview and copies only with `--yes`.

use memory_inference::manifest::{
    FileEntry, Licence, MANIFEST_FILE, ModelManifest, Role, RuntimeSpec, SCHEMA_VERSION,
    SpaceParams, Upstream,
};
use memory_inference::package::{PackageStore, preview, verify_dir};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

fn usage() -> ! {
    eprintln!(
        "usage:\n  kaiwen_model pack --dir D --name N --source URL --revision HEX --licence SPDX \\\n    --runtime candle-bert|candle-modernbert --weights REL --config REL --tokenizer REL --notice FILE \\\n    [--reference REL]... [--expect REL=SHA256]... --dimension N --precision P --pooling mean|cls|last-token \\\n    --normalization l2|none --document-template T --query-template T --max-tokens N\n  kaiwen_model verify --dir D\n  kaiwen_model install --dir D --store S [--yes]\n  kaiwen_model list --store S"
    );
    std::process::exit(2)
}

struct Args(HashMap<String, Vec<String>>);

impl Args {
    fn parse(v: &[String]) -> Args {
        let mut m: HashMap<String, Vec<String>> = HashMap::new();
        let mut i = 0;
        while i < v.len() {
            let Some(k) = v[i].strip_prefix("--") else {
                usage()
            };
            if k == "yes" {
                m.entry(k.into()).or_default().push("1".into());
                i += 1;
            } else {
                let Some(val) = v.get(i + 1) else { usage() };
                m.entry(k.into()).or_default().push(val.clone());
                i += 2;
            }
        }
        Args(m)
    }
    fn one(&self, k: &str) -> String {
        match self.0.get(k).map(Vec::as_slice) {
            Some([v]) => v.clone(),
            _ => {
                eprintln!("--{k} is required exactly once");
                usage()
            }
        }
    }
    fn many(&self, k: &str) -> Vec<String> {
        self.0.get(k).cloned().unwrap_or_default()
    }
    fn flag(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
}

fn sha256_of(path: &Path) -> Result<(String, u64), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let r = f.read(&mut buf).map_err(|e| e.to_string())?;
        if r == 0 {
            break;
        }
        h.update(&buf[..r]);
        n += r as u64;
    }
    Ok((h.finalize().iter().map(|b| format!("{b:02x}")).collect(), n))
}

fn pack(a: &Args) -> Result<(), String> {
    let dir = PathBuf::from(a.one("dir"));
    let mut expect: HashMap<String, String> = HashMap::new();
    for e in a.many("expect") {
        let (rel, sha) = e.split_once('=').ok_or("--expect needs REL=SHA256")?;
        expect.insert(rel.to_string(), sha.to_ascii_lowercase());
    }
    // the notice is authored outside the package and copied in under its own name
    let notice_src = PathBuf::from(a.one("notice"));
    let notice_name = notice_src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("--notice must be a file")?
        .to_string();
    std::fs::copy(&notice_src, dir.join(&notice_name)).map_err(|e| format!("notice: {e}"))?;

    let mut files = Vec::new();
    let mut add = |rel: String, role: Role| -> Result<(), String> {
        let (sha, size) = sha256_of(&dir.join(&rel))?;
        if let Some(want) = expect.remove(&rel)
            && want != sha
        {
            return Err(format!(
                "{rel}: SHA-256 {sha} differs from the expected upstream value {want}"
            ));
        }
        files.push(FileEntry {
            path: rel,
            size,
            sha256: sha,
            role,
        });
        Ok(())
    };
    add(a.one("weights"), Role::Weights)?;
    add(a.one("config"), Role::Config)?;
    add(a.one("tokenizer"), Role::Tokenizer)?;
    add(notice_name, Role::Notice)?;
    for r in a.many("reference") {
        add(r, Role::Reference)?;
    }
    if let Some(left) = expect.keys().next() {
        return Err(format!(
            "--expect {left} names a file that is not in the package"
        ));
    }
    let manifest = ModelManifest {
        schema_version: SCHEMA_VERSION,
        name: a.one("name"),
        upstream: Upstream {
            source: a.one("source"),
            revision: a.one("revision"),
        },
        licence: Licence {
            spdx: a.one("licence"),
        },
        runtime: RuntimeSpec {
            kind: a.one("runtime"),
            format: "safetensors".into(),
        },
        space: SpaceParams {
            dimension: a.one("dimension").parse().map_err(|_| "--dimension")?,
            precision: a.one("precision"),
            pooling: a.one("pooling"),
            document_template: a.one("document-template"),
            query_template: a.one("query-template"),
            normalization: a.one("normalization"),
            max_tokens: a.one("max-tokens").parse().map_err(|_| "--max-tokens")?,
        },
        files,
    };
    manifest.validate().map_err(|e| e.to_string())?;
    let json = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(MANIFEST_FILE), json).map_err(|e| e.to_string())?;
    // what was written must verify
    let v = verify_dir(&dir).map_err(|e| e.to_string())?;
    show(&v.manifest);
    println!(
        "packed {} files into {}",
        v.manifest.files.len(),
        dir.display()
    );
    Ok(())
}

fn show(m: &ModelManifest) {
    let p = preview(m);
    println!("name:      {}", p.name);
    println!("licence:   {}", p.licence);
    println!("source:    {}", p.upstream_source);
    println!("revision:  {}", p.upstream_revision);
    println!("bytes:     {}", p.total_bytes);
    println!("package:   {}", p.package_digest);
    for f in &m.files {
        println!("  {:?} {:>12} {} {}", f.role, f.size, f.sha256, f.path);
    }
}

fn run() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = argv.split_first() else {
        usage()
    };
    let a = Args::parse(rest);
    match cmd.as_str() {
        "pack" => pack(&a),
        "verify" => {
            let v = verify_dir(Path::new(&a.one("dir"))).map_err(|e| e.to_string())?;
            show(&v.manifest);
            println!("verified");
            Ok(())
        }
        "install" => {
            let dir = PathBuf::from(a.one("dir"));
            let v = verify_dir(&dir).map_err(|e| e.to_string())?;
            show(&v.manifest);
            if !a.flag("yes") {
                println!("preview only; pass --yes to install");
                return Ok(());
            }
            let store = PackageStore::new(a.one("store"));
            let i = store.install(&dir, true).map_err(|e| e.to_string())?;
            println!("installed at {}", i.root.display());
            Ok(())
        }
        "list" => {
            let store = PackageStore::new(a.one("store"));
            for n in store.list().map_err(|e| e.to_string())? {
                println!("{n}");
            }
            Ok(())
        }
        _ => usage(),
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

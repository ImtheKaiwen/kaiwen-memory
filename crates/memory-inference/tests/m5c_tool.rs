//! The offline packaging tool, run as a real process on synthetic files.

use memory_core::ids::sha256_hex;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use tempfile::TempDir;

fn tool(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kaiwen_model"))
        .args(args)
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

struct Setup {
    dir: TempDir,
    notice: TempDir,
}

fn setup() -> Setup {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("model.safetensors"),
        b"synthetic-weights-v1",
    )
    .unwrap();
    fs::write(dir.path().join("config.json"), "{\"hidden_size\": 16}").unwrap();
    fs::write(
        dir.path().join("vocab.txt"),
        "[PAD]\n[UNK]\n[CLS]\n[SEP]\nthe\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("1_Pooling")).unwrap();
    fs::write(
        dir.path().join("1_Pooling").join("config.json"),
        "{\"mean\":true}",
    )
    .unwrap();
    let notice = TempDir::new().unwrap();
    fs::write(notice.path().join("NOTICE.txt"), "synthetic notice").unwrap();
    Setup { dir, notice }
}

fn pack_args<'a>(s: &'a Setup, dir: &'a str, notice: &'a str, extra: &[&'a str]) -> Vec<&'a str> {
    let _ = s;
    let mut v = vec![
        "pack",
        "--dir",
        dir,
        "--name",
        "synthetic",
        "--source",
        "synthetic://x",
        "--revision",
        "0123456789abcdef0123456789abcdef01234567",
        "--licence",
        "MIT",
        "--runtime",
        "reference-hash",
        "--weights",
        "model.safetensors",
        "--config",
        "config.json",
        "--tokenizer",
        "vocab.txt",
        "--notice",
        notice,
        "--reference",
        "1_Pooling/config.json",
        "--dimension",
        "16",
        "--precision",
        "f32",
        "--pooling",
        "mean",
        "--normalization",
        "l2",
        "--document-template",
        "passage: {text}",
        "--query-template",
        "query: {text}",
        "--max-tokens",
        "64",
    ];
    v.extend_from_slice(extra);
    v
}

fn paths(s: &Setup) -> (String, String) {
    (
        s.dir.path().to_string_lossy().into_owned(),
        s.notice
            .path()
            .join("NOTICE.txt")
            .to_string_lossy()
            .into_owned(),
    )
}

#[test]
fn pack_verify_and_install_round_trip() {
    let s = setup();
    let (dir, notice) = paths(&s);
    let good = sha256_hex(b"synthetic-weights-v1");
    let expect = format!("model.safetensors={good}");
    let out = tool(&pack_args(&s, &dir, &notice, &["--expect", &expect]));
    assert!(out.status.success(), "{}", text(&out));
    assert!(Path::new(&dir).join("kaiwen-model.json").exists());
    assert!(text(&out).contains("MIT"));

    let v = tool(&["verify", "--dir", &dir]);
    assert!(v.status.success(), "{}", text(&v));

    let store = TempDir::new().unwrap();
    let store_s = store.path().join("models").to_string_lossy().into_owned();
    // preview only: nothing is installed without --yes
    let p = tool(&["install", "--dir", &dir, "--store", &store_s]);
    assert!(p.status.success() && text(&p).contains("preview only"));
    assert!(!store.path().join("models").exists());
    let i = tool(&["install", "--dir", &dir, "--store", &store_s, "--yes"]);
    assert!(i.status.success(), "{}", text(&i));
    let l = tool(&["list", "--store", &store_s]);
    assert!(text(&l).contains("synthetic-"));
}

#[test]
fn a_wrong_upstream_hash_a_tampered_file_and_a_bad_manifest_are_refused() {
    let s = setup();
    let (dir, notice) = paths(&s);
    let wrong = format!("model.safetensors={}", sha256_hex(b"something else"));
    let out = tool(&pack_args(&s, &dir, &notice, &["--expect", &wrong]));
    assert!(!out.status.success());
    assert!(text(&out).contains("differs from the expected upstream value"));
    assert!(!Path::new(&dir).join("kaiwen-model.json").exists());

    // an expectation for a file that is not packed
    let out = tool(&pack_args(
        &s,
        &dir,
        &notice,
        &["--expect", "nothing.bin=00"],
    ));
    assert!(!out.status.success());

    // a mutable branch name instead of a commit revision
    let mut args = pack_args(&s, &dir, &notice, &[]);
    let i = args.iter().position(|a| *a == "--revision").unwrap();
    args[i + 1] = "main";
    assert!(!tool(&args).status.success());

    // pack, then tamper: verify and install refuse
    assert!(tool(&pack_args(&s, &dir, &notice, &[])).status.success());
    fs::write(
        Path::new(&dir).join("model.safetensors"),
        b"synthetic-weights-v2",
    )
    .unwrap();
    assert!(!tool(&["verify", "--dir", &dir]).status.success());
    let store = TempDir::new().unwrap();
    let store_s = store.path().to_string_lossy().into_owned();
    assert!(
        !tool(&["install", "--dir", &dir, "--store", &store_s, "--yes"])
            .status
            .success()
    );
    assert!(!tool(&["nonsense"]).status.success());
}

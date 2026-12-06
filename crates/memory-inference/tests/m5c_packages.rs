//! M5-C: model package manifests, integrity, offline installation. Synthetic packages only.

mod common;

use common::*;
use memory_inference::InferenceError;
use memory_inference::manifest::ModelManifest;
use memory_inference::package::{PackageStore, preview, verify_dir};
use serde_json::json;
use std::fs;
use tempfile::TempDir;

fn pkg() -> TempDir {
    let d = TempDir::new().unwrap();
    write_package(d.path(), &Spec::default());
    d
}

fn manifest_error(v: serde_json::Value) -> InferenceError {
    ModelManifest::parse(&serde_json::to_vec(&v).unwrap()).unwrap_err()
}

#[test]
fn a_pinned_package_verifies() {
    let d = pkg();
    let v = verify_dir(d.path()).unwrap();
    assert_eq!(v.manifest.name, "synthetic-test-model");
    assert_eq!(v.manifest.licence.spdx, "Apache-2.0");
}

#[test]
fn a_changed_weight_byte_is_refused() {
    let d = pkg();
    let p = d.path().join("model.safetensors");
    let mut b = fs::read(&p).unwrap();
    b[0] ^= 1; // same size, different content
    fs::write(&p, b).unwrap();
    let e = verify_dir(d.path()).unwrap_err();
    assert!(matches!(e, InferenceError::Integrity(m) if m.contains("SHA-256")));
}

#[test]
fn a_changed_size_a_missing_file_and_an_extra_file_are_refused() {
    let d = pkg();
    fs::write(d.path().join("vocab.txt"), format!("{VOCAB}extra\n")).unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(m)) if m.contains("size")
    ));

    let d = pkg();
    fs::remove_file(d.path().join("config.json")).unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(m)) if m.contains("missing")
    ));

    let d = pkg();
    fs::write(d.path().join("payload.sh"), "echo hi").unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(m)) if m.contains("unlisted")
    ));

    let d = pkg();
    fs::create_dir(d.path().join("nested")).unwrap();
    fs::write(d.path().join("nested").join("x.txt"), "x").unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(_))
    ));
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_inside_a_package_is_refused() {
    let d = pkg();
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("secret"), "x").unwrap();
    std::os::unix::fs::symlink(outside.path().join("secret"), d.path().join("link")).unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(_))
    ));
}

#[test]
fn a_missing_manifest_is_refused() {
    let d = pkg();
    fs::remove_file(d.path().join("kaiwen-model.json")).unwrap();
    assert!(matches!(
        verify_dir(d.path()),
        Err(InferenceError::Integrity(_))
    ));
}

#[test]
fn manifests_that_could_escape_or_execute_code_are_refused() {
    let base = manifest_json(&Spec::default());

    for bad in [
        "../evil.safetensors",
        "/etc/passwd",
        "a\\b",
        "C:/x",
        "a//b",
        "./a",
        "",
    ] {
        let mut m = base.clone();
        m["files"][0]["path"] = json!(bad);
        assert!(
            matches!(manifest_error(m), InferenceError::Manifest(_)),
            "{bad:?}"
        );
    }
    for bad in [
        "model.pt",
        "model.PKL",
        "weights.bin",
        "x.ckpt",
        "run.py",
        "a.dll",
        "b.exe",
    ] {
        let mut m = base.clone();
        m["files"][0]["path"] = json!(bad);
        assert!(
            matches!(manifest_error(m), InferenceError::Manifest(msg) if msg.contains("refused")),
            "{bad:?}"
        );
    }
    let mut m = base.clone();
    m["runtime"]["format"] = json!("pickle");
    assert!(
        matches!(manifest_error(m), InferenceError::Manifest(msg) if msg.contains("safetensors"))
    );

    let mut m = base.clone();
    m["runtime"]["kind"] = json!("llama-cpp");
    assert!(matches!(manifest_error(m), InferenceError::Unsupported(_)));
}

#[test]
fn identity_fields_are_pinned() {
    let base = manifest_json(&Spec::default());
    // a branch name is not an immutable revision
    let mut m = base.clone();
    m["upstream"]["revision"] = json!("main");
    assert!(matches!(manifest_error(m), InferenceError::Manifest(_)));
    // digests must be lower-case hex of full length
    let mut m = base.clone();
    m["files"][0]["sha256"] = json!("ABCDEF");
    assert!(matches!(manifest_error(m), InferenceError::Manifest(_)));
    let mut m = base.clone();
    m["files"][0]["sha256"] = json!(base["files"][0]["sha256"].as_str().unwrap().to_uppercase());
    assert!(matches!(manifest_error(m), InferenceError::Manifest(_)));
    // licence is required
    let mut m = base.clone();
    m["licence"]["spdx"] = json!("");
    assert!(matches!(manifest_error(m), InferenceError::Manifest(_)));
    // a notice file is required
    let mut m = base.clone();
    m["files"].as_array_mut().unwrap().remove(3);
    assert!(matches!(manifest_error(m), InferenceError::Manifest(msg) if msg.contains("Notice")));
    // exactly one weights file
    let mut m = base.clone();
    let extra = m["files"][0].clone();
    let mut extra = extra;
    extra["path"] = json!("other.safetensors");
    m["files"].as_array_mut().unwrap().push(extra);
    assert!(matches!(manifest_error(m), InferenceError::Manifest(_)));
    // two paths that collide on a case-insensitive filesystem
    let mut m = base.clone();
    let mut dup = m["files"][3].clone();
    dup["path"] = json!("license.TXT");
    m["files"].as_array_mut().unwrap().push(dup);
    assert!(
        matches!(manifest_error(m), InferenceError::Manifest(msg) if msg.contains("duplicate"))
    );
    // space parameters
    for (field, value) in [
        ("pooling", json!("max")),
        ("normalization", json!("l3")),
        ("document_template", json!("no placeholder")),
        ("document_template", json!("{text}{text}")),
        ("query_template", json!("")),
        ("dimension", json!(0)),
        ("dimension", json!(100000)),
        ("max_tokens", json!(2)),
    ] {
        let mut m = base.clone();
        m["space"][field] = value;
        assert!(
            matches!(manifest_error(m), InferenceError::Manifest(_)),
            "{field}"
        );
    }
    // unknown fields and oversized manifests are not accepted
    assert!(ModelManifest::parse(&vec![b' '; 2 * 1024 * 1024]).is_err());
    assert!(ModelManifest::parse(b"{}").is_err());
}

#[test]
fn package_digest_changes_with_any_pinned_fact() {
    let a = ModelManifest::parse(&serde_json::to_vec(&manifest_json(&Spec::default())).unwrap())
        .unwrap();
    let b = ModelManifest::parse(
        &serde_json::to_vec(&manifest_json(&Spec {
            weights: b"other-weights".to_vec(),
            ..Spec::default()
        }))
        .unwrap(),
    )
    .unwrap();
    assert_ne!(a.digest(), b.digest());
    assert_eq!(a.digest(), a.digest());
}

#[test]
fn install_needs_approval_and_is_offline_atomic_and_idempotent() {
    let src = pkg();
    let store_dir = TempDir::new().unwrap();
    let store = PackageStore::new(store_dir.path().join("models"));

    let v = verify_dir(src.path()).unwrap();
    let p = preview(&v.manifest);
    assert_eq!(p.licence, "Apache-2.0");
    assert_eq!(p.total_bytes, v.manifest.total_bytes());

    // without approval nothing is copied
    assert!(store.install(src.path(), false).is_err());
    assert!(store.list().unwrap().is_empty());

    let installed = store.install(src.path(), true).unwrap();
    assert!(installed.root.starts_with(store_dir.path()));
    let names = store.list().unwrap();
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("synthetic-test-model-"));

    // the installed copy is independent of the source
    fs::remove_dir_all(src.path()).unwrap();
    assert!(store.open(&names[0]).is_ok());

    // installing again is a no-op
    let again_src = pkg();
    let again = store.install(again_src.path(), true).unwrap();
    assert_eq!(again.root, installed.root);
    assert_eq!(store.list().unwrap().len(), 1);
}

#[test]
fn a_tampered_source_installs_nothing_and_leaves_no_residue() {
    let src = pkg();
    fs::write(src.path().join("model.safetensors"), b"tampered-weights-vX").unwrap();
    let store_dir = TempDir::new().unwrap();
    let store = PackageStore::new(store_dir.path().join("models"));
    assert!(store.install(src.path(), true).is_err());
    let leftovers: Vec<_> = fs::read_dir(store_dir.path().join("models"))
        .map(|r| r.map(|e| e.unwrap().file_name()).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn a_package_changed_after_install_is_refused_at_open_and_other_names_are_not_reachable() {
    let src = pkg();
    let store_dir = TempDir::new().unwrap();
    let store = PackageStore::new(store_dir.path().join("models"));
    let installed = store.install(src.path(), true).unwrap();
    let name = store.list().unwrap().remove(0);

    let mut b = fs::read(installed.root.join("model.safetensors")).unwrap();
    b[3] ^= 0xff;
    fs::write(installed.root.join("model.safetensors"), b).unwrap();
    assert!(matches!(
        store.open(&name),
        Err(InferenceError::Integrity(_))
    ));

    for bad in ["..", "../x", "a/b", "a\\b", "", "C:"] {
        assert!(store.open(bad).is_err(), "{bad:?}");
        assert!(store.remove(bad).is_err(), "{bad:?}");
    }
    store.remove(&name).unwrap();
    assert!(store.list().unwrap().is_empty());
}

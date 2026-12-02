//! Writes (or with `--check`, verifies) `contracts/openapi.json` from the Rust types.

use std::path::PathBuf;

fn main() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts/openapi.json");
    let json = memory_protocol::openapi_json();
    if std::env::args().any(|a| a == "--check") {
        let on_disk = std::fs::read_to_string(&path)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        if on_disk != json {
            eprintln!(
                "{} is stale; run `cargo run -p memory-protocol --bin gen-openapi`",
                path.display()
            );
            std::process::exit(1);
        }
        println!("{} is up to date", path.display());
        return;
    }
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, json).unwrap();
    println!("wrote {}", path.display());
}

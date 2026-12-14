//! Writes (or with `--check`, verifies) the generated contracts from the Rust types:
//! `contracts/openapi.json` and `contracts/api-catalogue.json`.

use std::path::PathBuf;

fn main() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    let files = [
        ("openapi.json", memory_protocol::openapi_json()),
        (
            "api-catalogue.json",
            memory_protocol::catalogue::catalogue_json(),
        ),
    ];
    let check = std::env::args().any(|a| a == "--check");
    let mut stale = false;
    for (name, json) in files {
        let path = dir.join(name);
        if check {
            let on_disk = std::fs::read_to_string(&path)
                .unwrap_or_default()
                .replace("\r\n", "\n");
            if on_disk != json {
                eprintln!(
                    "{} is stale; run `cargo run -p memory-protocol --bin gen-openapi`",
                    path.display()
                );
                stale = true;
            } else {
                println!("{} is up to date", path.display());
            }
        } else {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(&path, json).unwrap();
            println!("wrote {}", path.display());
        }
    }
    if stale {
        std::process::exit(1);
    }
}

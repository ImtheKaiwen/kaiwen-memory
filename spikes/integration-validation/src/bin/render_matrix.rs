//! Renders the capability matrix (Markdown) and the per-surface adapter manifests (JSON) from the
//! single source in `matrix.rs`, so documentation and manifests cannot disagree.
//!
//!   render_matrix                 prints the Markdown table
//!   render_matrix --manifests DIR writes one JSON manifest per surface into DIR

use kaiwen_integration_spike::matrix::{SURFACES, manifest, render_markdown};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--manifests") {
        let dir = std::path::PathBuf::from(&args[i + 1]);
        std::fs::create_dir_all(&dir).expect("create output directory");
        for (idx, name) in SURFACES.iter().enumerate() {
            let file = dir.join(format!(
                "{}.json",
                name.to_lowercase()
                    .replace([' ', '(', ')'], "-")
                    .replace("--", "-")
                    .trim_matches('-')
            ));
            std::fs::write(
                &file,
                serde_json::to_string_pretty(&manifest(idx)).unwrap() + "\n",
            )
            .expect("write manifest");
            println!("wrote {}", file.display());
        }
    } else {
        print!("{}", render_markdown());
    }
}

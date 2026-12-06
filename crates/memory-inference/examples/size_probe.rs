//! Opens a model package directory, embeds one text and prints the dimension and timing. Used to
//! measure binary size and load time with and without the `candle` feature (ADR-0043). Reads only
//! the directory it is given; touches no network.

use memory_core::index::Embedder;
use memory_inference::backend::{BackendFactory, DevicePolicy, ReferenceFactory};
use memory_inference::engine::LocalEmbedder;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(dir), Some(text)) = (args.next(), args.next()) else {
        eprintln!("usage: size_probe <package-dir> <text>");
        std::process::exit(2);
    };
    #[allow(unused_mut)]
    let mut factories: Vec<Box<dyn BackendFactory>> = vec![Box::new(ReferenceFactory)];
    #[cfg(feature = "candle")]
    factories.push(Box::new(memory_inference::backend::CandleCpuFactory));
    let t = Instant::now();
    let e = match LocalEmbedder::open(dir.as_ref(), factories, DevicePolicy::default()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    };
    let load = t.elapsed();
    let t = Instant::now();
    let v = e.embed(&[text]).expect("embed");
    println!(
        "dimension={} load_ms={:.1} embed_ms={:.2} first={:.4}",
        v[0].len(),
        load.as_secs_f64() * 1e3,
        t.elapsed().as_secs_f64() * 1e3,
        v[0][0]
    );
}

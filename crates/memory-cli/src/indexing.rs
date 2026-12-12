//! `kaiwen-memory index ...` and the daemon side of `indexing` in config.json (M5-G, WP-02).
//!
//! The lightweight build (default features) has no inference: indexing configured as enabled is
//! then reported `failed` with `INFERENCE_NOT_BUILT` and the daemon serves lexically. The
//! `inference` feature adds the Candle CPU runtime. Nothing here downloads, installs or chooses a
//! model: `--package` and `indexing.model_package` name an installed package.

use crate::args::{UsageError, parse};
#[cfg(not(feature = "inference"))]
use crate::fail;
use crate::{Ctx, R, err1, id_arg, s, spec};
use memory_core::index_scheduler::SchedulerConfig;
use memory_core::resources::Settings;
use memory_daemon::IndexSetup;
use memory_storage::config::IndexingSettings;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Duration;

/// The scheduler configuration of `indexing` (validated by `VaultConfig::load`).
pub fn scheduler_config(i: &IndexingSettings) -> Result<SchedulerConfig, String> {
    let profile = i.profile().map_err(|e| e.to_string())?;
    Ok(SchedulerConfig {
        worker: memory_core::index::WorkerConfig {
            batch: i.batch,
            pause_us: i.pause_ms * 1000,
            ..Default::default()
        },
        idle_unload: Duration::from_secs(i.idle_unload_secs),
        pressure_unload: Duration::from_secs(i.pressure_unload_secs),
        poll: Duration::from_millis(i.poll_ms),
        settings: Settings {
            profile,
            max_threads: i.max_threads,
            max_ram_mb: i.max_ram_mb,
            ram_budget_mb: i.ram_budget_mb,
            allow_on_battery: i.allow_on_battery,
        },
        ..Default::default()
    })
}

/// What `serve` hands the daemon. Never loads a model.
pub fn daemon_setup(vault: &Path, i: &IndexingSettings) -> Option<IndexSetup> {
    if !i.enabled {
        return None;
    }
    let config = match scheduler_config(i) {
        Ok(c) => c,
        Err(_) => return Some(IndexSetup::Unavailable("CONFIG_INVALID")),
    };
    build(vault, i, config)
}

#[cfg(feature = "inference")]
fn build(vault: &Path, i: &IndexingSettings, config: SchedulerConfig) -> Option<IndexSetup> {
    use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
    use memory_inference::source::LocalEmbedderSource;
    use std::sync::Arc;
    let package = std::path::PathBuf::from(&i.model_package);
    let measured = i.measured_runtime_ram_mb;
    let prober =
        memory_daemon::probes::Prober::new(Some(vault.to_path_buf()), Some(package.clone()));
    Some(IndexSetup::Enabled(Box::new(memory_daemon::IndexOptions {
        space_id: i.space_id.clone(),
        make_source: Box::new(move |spec| {
            LocalEmbedderSource::lazy(
                &package,
                vec![Box::new(CandleCpuFactory)],
                DevicePolicy::default(),
                spec,
                measured,
            )
            .map(|s| Arc::new(s) as Arc<dyn memory_core::index_scheduler::EmbedderSource>)
            .map_err(|e| match e {
                memory_inference::InferenceError::Manifest(_) => "SPACE_MISMATCH",
                _ => "PACKAGE_INVALID",
            })
        }),
        config,
        probe: Some(Arc::new(move || prober.read())),
    })))
}

#[cfg(not(feature = "inference"))]
fn build(_: &Path, _: &IndexingSettings, _: SchedulerConfig) -> Option<IndexSetup> {
    Some(IndexSetup::Unavailable("INFERENCE_NOT_BUILT"))
}

/// The space a package produces. Loads the model ONCE (an explicit administrator action, never
/// done by the daemon or the scheduler).
#[cfg(feature = "inference")]
fn package_space(package: &Path) -> R<Value> {
    use memory_core::index::Embedder;
    use memory_inference::backend::{CandleCpuFactory, DevicePolicy};
    let e = memory_inference::engine::LocalEmbedder::open(
        package,
        vec![Box::new(CandleCpuFactory)],
        DevicePolicy::default(),
    )
    .map_err(|e| err1(format!("the package cannot be used: {e}")))?;
    let spec = Embedder::space(&e).clone();
    drop(e);
    serde_json::to_value(memory_protocol::SpaceSpecDto::from(&spec)).map_err(err1)
}

#[cfg(not(feature = "inference"))]
fn package_space(_: &Path) -> R<Value> {
    fail("this kaiwen-memory was built without local inference (cargo feature `inference`)")
}

const USAGE: &str = "index status | pause | resume
index spaces --workspace W
index create-space --workspace W --package DIR   (loads the model once to read its space)
index activate --workspace W --space SPACE";

pub fn cmd_index(ctx: &Ctx, a: &[String]) -> R {
    match a.first().map(String::as_str) {
        Some(word @ ("status" | "pause" | "resume")) => {
            parse(&a[1..], &spec(&[]))?.exactly(0, "no positional arguments")?;
            let r = if word == "status" {
                ctx.api("GET", "/v1/admin/indexing", None, None)?
            } else {
                ctx.api("POST", &format!("/v1/admin/indexing/{word}"), None, None)?
            };
            ctx.print(&r, || status_line(&r));
            Ok(())
        }
        Some("spaces") => {
            let p = parse(&a[1..], &spec(&[("workspace", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let r = ctx.api(
                "GET",
                &format!("/v1/workspaces/{ws}/index/spaces"),
                None,
                None,
            )?;
            ctx.print(&r, || {
                r["items"]
                    .as_array()
                    .map(|v| {
                        v.iter()
                            .map(|x| {
                                format!(
                                    "{} {} indexed {}/{} pending {} dead {}",
                                    s(&x["space_id"]),
                                    s(&x["state"]),
                                    x["indexed"],
                                    x["expected"],
                                    x["pending"],
                                    x["dead"]
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
            Ok(())
        }
        Some("create-space") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("package", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let package = std::path::absolute(p.require("package")?).map_err(err1)?;
            let body = package_space(&package)?;
            let r = ctx.api(
                "POST",
                &format!("/v1/workspaces/{ws}/index/spaces"),
                Some(body),
                None,
            )?;
            ctx.print(&r, || {
                format!(
                    "Space {} declared ({} records queued). Put it in config.json as indexing.space_id.",
                    s(&r["space_id"]),
                    r["pending"]
                )
            });
            Ok(())
        }
        Some("activate") => {
            let p = parse(&a[1..], &spec(&[("workspace", true), ("space", true)]))?;
            p.exactly(0, "no positional arguments")?;
            let ws = id_arg(p.require("workspace")?, "--workspace")?;
            let space = id_arg(p.require("space")?, "--space")?;
            let r = ctx.api(
                "POST",
                &format!("/v1/workspaces/{ws}/index/spaces/{space}/activate"),
                None,
                None,
            )?;
            ctx.print(&r, || format!("Space {space} is now active."));
            Ok(())
        }
        _ => Err(UsageError(USAGE.into()).into()),
    }
}

fn status_line(r: &Value) -> String {
    if r["enabled"] == json!(false) {
        return "Indexing is disabled (lexical only).".into();
    }
    let reasons: Vec<String> = r["reasons"]
        .as_array()
        .map(|v| v.iter().map(|x| s(x).to_string()).collect())
        .unwrap_or_default();
    format!(
        "Indexing {}{}; model {}; stored {}, pending {}, failed {}; loads {}, unloads {}",
        s(&r["state"]),
        if reasons.is_empty() {
            String::new()
        } else {
            format!(" ({})", reasons.join(", "))
        },
        r["model"].as_str().unwrap_or("-"),
        r["stored"],
        r["pending"],
        r["failed"],
        r["loads"],
        r["unloads"]
    )
}

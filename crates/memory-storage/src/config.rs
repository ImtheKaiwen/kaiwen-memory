//! `config.json` of a vault. Missing keys take defaults. Search normalisation is EXPERIMENTAL.

use memory_core::StoreError;
use memory_core::search::{Expansion, Normalization, SearchConfig};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    /// `none` (default), `turkic` or `turkic_ascii` (experimental, ADR-0010).
    pub normalization: String,
    /// 0 = exact terms. 4..=12: prefix matching on the first N characters (experimental).
    pub prefix_len: u8,
    /// `off` (default), `prefix5`, `hybrid` or `fallback`: EXPERIMENTAL context retrieval.
    pub expansion: String,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            normalization: "none".into(),
            prefix_len: 0,
            expansion: "off".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonSettings {
    /// 0 = pick a free loopback port at start. The daemon only ever binds to 127.0.0.1.
    pub port: u16,
    pub max_body_bytes: usize,
    pub queue_capacity: usize,
    pub request_timeout_ms: u64,
    pub workers: usize,
    pub readers: usize,
    /// Hard cap on concurrent connections (excess connections get an immediate 503).
    pub max_connections: usize,
    /// Failed authentications tolerated per window before throttling starts.
    pub auth_max_failures: usize,
    pub auth_window_secs: u64,
    /// Delay applied to throttled failed attempts.
    pub auth_tarpit_ms: u64,
    /// Requests per minute for one agent principal (users are never limited).
    pub agent_requests_per_minute: u32,
}

impl Default for DaemonSettings {
    fn default() -> Self {
        Self {
            port: 0,
            max_body_bytes: 1024 * 1024,
            queue_capacity: 256,
            request_timeout_ms: 10_000,
            workers: 8,
            readers: 4,
            max_connections: 64,
            auth_max_failures: 10,
            auth_window_secs: 60,
            auth_tarpit_ms: 250,
            agent_requests_per_minute: 600,
        }
    }
}

/// Durable event inbox, transcript capture and session housekeeping (M3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EventSettings {
    /// Interval of the background processor; 0 = process only on request.
    pub auto_process_ms: u64,
    pub max_pending_per_principal: u64,
    pub max_retained_per_workspace: u64,
    pub max_attempts: u32,
    /// Payloads of processed and rejected events are dropped after this many days.
    pub retention_days: u32,
    /// Recommend a checkpoint after this many captured messages (0 = never).
    pub checkpoint_every: u64,
    pub idle_session_hours: u32,
    /// Project ids in which marked statements of user messages are recorded. Default: none.
    pub extract_statements_projects: Vec<String>,
    /// Automatic extraction per project id (ADR-0039). Default: none; a listed project replaces
    /// the marked-statement list above.
    pub extraction: std::collections::BTreeMap<String, memory_core::extract::ExtractionPolicy>,
    /// Candidates waiting for the owner, per workspace.
    pub max_pending_candidates: u64,
    /// A waiting candidate expires after this many days.
    pub candidate_ttl_days: u32,
    /// Automatic checkpoints for hook-captured sessions.
    pub auto_checkpoint: bool,
    /// Activity threshold of automatic checkpoints (0 = compaction and session end only).
    pub auto_checkpoint_every: u64,
}

impl Default for EventSettings {
    fn default() -> Self {
        Self {
            auto_process_ms: 500,
            max_pending_per_principal: 2_000,
            max_retained_per_workspace: 50_000,
            max_attempts: 3,
            retention_days: 30,
            checkpoint_every: 10,
            idle_session_hours: 24,
            extract_statements_projects: Vec::new(),
            extraction: Default::default(),
            max_pending_candidates: 500,
            candidate_ttl_days: 14,
            auto_checkpoint: true,
            auto_checkpoint_every: 25,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    /// Absolute directories transcripts may be read from. Empty (default) disables capture.
    pub allowed_roots: Vec<String>,
    pub assistant_messages: bool,
    pub tool_results: bool,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            allowed_roots: Vec::new(),
            assistant_messages: true,
            tool_results: true,
        }
    }
}

/// The opt-in background indexing worker (M5-G, WP-02). Off by default: a vault without it, or a
/// build without the inference feature, works lexically exactly as before. Nothing is downloaded
/// and no model is chosen for the owner: `model_package` names an installed, verified package and
/// `space_id` the embedding space created from it (`kaiwen-memory index create-space`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexingSettings {
    pub enabled: bool,
    /// Absolute directory of the installed model package.
    pub model_package: String,
    /// The space this worker fills (`spc_...`).
    pub space_id: String,
    /// Runtime RAM of this model on this machine as the OWNER measured it, in MB. Unset means not
    /// measured, which never counts as "fits": the worker then stays in lexical fallback.
    pub measured_runtime_ram_mb: Option<u64>,
    /// `lite`, `balanced`, `performance` or `ultra`; unset: recommended from the probes.
    pub profile: Option<String>,
    pub max_ram_mb: Option<u64>,
    /// RAM the owner grants the worker, MB; bounded by the measured free RAM minus 1 GB headroom.
    /// Unset: a quarter of the measured free RAM.
    pub ram_budget_mb: Option<u64>,
    pub max_threads: Option<u32>,
    pub allow_on_battery: bool,
    /// Jobs per batch (a quarter of it under load).
    pub batch: usize,
    /// Pause after every non-empty batch, in milliseconds (at least 100 under load).
    pub pause_ms: u64,
    /// A held model is released after this long without due work.
    pub idle_unload_secs: u64,
    /// ... or after this long paused (owner or resource pressure) or in lexical fallback.
    pub pressure_unload_secs: u64,
    /// How often an idle, paused or failed worker looks again.
    pub poll_ms: u64,
}

impl Default for IndexingSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            model_package: String::new(),
            space_id: String::new(),
            measured_runtime_ram_mb: None,
            profile: None,
            max_ram_mb: None,
            ram_budget_mb: None,
            max_threads: None,
            allow_on_battery: false,
            batch: 16,
            pause_ms: 0,
            idle_unload_secs: 300,
            pressure_unload_secs: 60,
            poll_ms: 5_000,
        }
    }
}

impl IndexingSettings {
    pub fn profile(&self) -> Result<Option<memory_core::resources::Profile>, StoreError> {
        self.profile
            .as_deref()
            .map(|p| {
                serde_json::from_value(serde_json::Value::String(p.into())).map_err(|_| {
                    StoreError::Invalid(
                        "config: indexing.profile must be lite, balanced, performance or ultra"
                            .into(),
                    )
                })
            })
            .transpose()
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        let bad = |m: &str| Err(StoreError::Invalid(format!("config: indexing.{m}")));
        self.profile()?;
        if !(1..=256).contains(&self.batch) {
            return bad("batch must be 1-256");
        }
        if self.pause_ms > 60_000 {
            return bad("pause_ms must be at most 60000");
        }
        if !(1..=86_400).contains(&self.idle_unload_secs)
            || !(1..=86_400).contains(&self.pressure_unload_secs)
        {
            return bad("idle_unload_secs and pressure_unload_secs must be 1-86400");
        }
        if !(50..=60_000).contains(&self.poll_ms) {
            return bad("poll_ms must be 50-60000");
        }
        if self.measured_runtime_ram_mb == Some(0)
            || self.max_ram_mb == Some(0)
            || self.ram_budget_mb == Some(0)
        {
            return bad("memory sizes must be positive");
        }
        if self.enabled {
            if self.model_package.is_empty() || !Path::new(&self.model_package).is_absolute() {
                return bad("model_package must be an absolute directory when enabled");
            }
            if !memory_core::ids::is_valid_id(&self.space_id) || !self.space_id.starts_with("spc_")
            {
                return bad("space_id must name a space (spc_...) when enabled");
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultConfig {
    pub version: u32,
    pub search: SearchSettings,
    pub daemon: DaemonSettings,
    pub events: EventSettings,
    pub capture: CaptureSettings,
    pub quotas: memory_core::event::Quotas,
    pub indexing: IndexingSettings,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            version: 1,
            search: SearchSettings::default(),
            daemon: DaemonSettings::default(),
            events: EventSettings::default(),
            capture: CaptureSettings::default(),
            quotas: Default::default(),
            indexing: IndexingSettings::default(),
        }
    }
}

impl VaultConfig {
    pub fn search_config(&self) -> Result<SearchConfig, StoreError> {
        let normalization = Normalization::parse(&self.search.normalization).ok_or_else(|| {
            StoreError::Invalid(format!(
                "config: unknown search.normalization {:?} (none, turkic, turkic_ascii)",
                self.search.normalization
            ))
        })?;
        if self.search.prefix_len != 0 && !(4..=12).contains(&self.search.prefix_len) {
            return Err(StoreError::Invalid(
                "config: search.prefix_len must be 0 or 4-12".into(),
            ));
        }
        Ok(SearchConfig {
            normalization,
            prefix_len: self.search.prefix_len,
            expansion: Expansion::parse(&self.search.expansion).ok_or_else(|| {
                StoreError::Invalid(
                    "config: search.expansion must be off, prefix5, hybrid or fallback".into(),
                )
            })?,
        })
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        self.search_config()?;
        self.indexing.validate()?;
        let d = &self.daemon;
        if d.max_body_bytes < 1024
            || d.max_body_bytes > 16 * 1024 * 1024
            || d.queue_capacity == 0
            || d.queue_capacity > 100_000
            || d.workers == 0
            || d.workers > 64
            || d.readers == 0
            || d.readers > 64
            || d.request_timeout_ms < 100
            || d.max_connections == 0
            || d.max_connections > 1024
            || d.auth_max_failures == 0
            || d.auth_window_secs == 0
            || d.auth_tarpit_ms > 5000
            || d.agent_requests_per_minute == 0
            || d.agent_requests_per_minute > 100_000
        {
            return Err(StoreError::Invalid(
                "config: daemon settings out of range".into(),
            ));
        }
        let e = &self.events;
        if e.max_pending_per_principal == 0
            || e.max_retained_per_workspace == 0
            || e.max_attempts == 0
            || e.max_attempts > 20
            || e.retention_days == 0
            || e.retention_days > 3650
            || e.idle_session_hours == 0
            || e.idle_session_hours > 24 * 365
            || (e.auto_process_ms != 0 && e.auto_process_ms < 20)
        {
            return Err(StoreError::Invalid(
                "config: events settings out of range".into(),
            ));
        }
        if e.extraction
            .values()
            .any(|p| p.mode == memory_core::extract::ExtractionMode::Automatic)
        {
            return Err(StoreError::Invalid(
                "config: extraction mode `automatic` is reserved (no broader rules are validated): use `balanced`, `manual` or `disabled`".into(),
            ));
        }
        if e.max_pending_candidates == 0 || e.candidate_ttl_days == 0 || e.candidate_ttl_days > 365
        {
            return Err(StoreError::Invalid(
                "config: candidate settings out of range".into(),
            ));
        }
        let q = &self.quotas;
        if [
            q.max_active_sessions_per_principal,
            q.max_sessions_per_workspace,
            q.max_checkpoints_per_workspace,
            q.max_receipts_per_workspace,
        ]
        .iter()
        .any(|n| *n == 0 || *n > 10_000_000)
        {
            return Err(StoreError::Invalid(
                "config: quotas must be between 1 and 10000000".into(),
            ));
        }
        if self
            .capture
            .allowed_roots
            .iter()
            .any(|r| !Path::new(r).is_absolute())
        {
            return Err(StoreError::Invalid(
                "config: capture.allowed_roots must be absolute paths".into(),
            ));
        }
        Ok(())
    }

    /// Application-service limits derived from this configuration.
    pub fn service_limits(&self) -> memory_core::Limits {
        let e = &self.events;
        memory_core::Limits {
            events: memory_core::event::EventLimits {
                max_pending_per_principal: e.max_pending_per_principal,
                max_retained_per_workspace: e.max_retained_per_workspace,
                max_attempts: e.max_attempts,
                retention_days: e.retention_days,
            },
            capture: memory_core::CapturePolicy {
                allowed_roots: self.capture.allowed_roots.iter().map(Into::into).collect(),
                assistant_messages: self.capture.assistant_messages,
                tool_results: self.capture.tool_results,
            },
            quotas: self.quotas,
            checkpoint_every: e.checkpoint_every,
            idle_session_hours: e.idle_session_hours,
            extract_statements_projects: e.extract_statements_projects.clone(),
            extraction: e.extraction.clone(),
            max_pending_candidates: e.max_pending_candidates,
            candidate_ttl_days: e.candidate_ttl_days,
            auto_checkpoint: e.auto_checkpoint,
            auto_checkpoint_every: e.auto_checkpoint_every,
            ..memory_core::Limits::default()
        }
    }

    pub fn load(path: &Path) -> Result<Self, StoreError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| StoreError::Invalid(format!("cannot read {}: {e}", path.display())))?;
        let cfg: VaultConfig = serde_json::from_str(&text)
            .map_err(|e| StoreError::Invalid(format!("{} is not valid: {e}", path.display())))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save_new(&self, path: &Path) -> Result<(), StoreError> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| StoreError::Internal(e.to_string()))?
            + "\n";
        std::fs::write(path, text).map_err(|e| StoreError::Internal(e.to_string()))
    }
}

#[cfg(test)]
mod indexing_tests {
    use super::*;

    #[test]
    fn indexing_is_off_by_default_and_validated_when_enabled() {
        let d = VaultConfig::default();
        assert!(!d.indexing.enabled);
        d.validate().unwrap();
        // an old config.json without the section reads as disabled
        let old: VaultConfig = serde_json::from_str(r#"{"version":1}"#).unwrap();
        assert_eq!(old.indexing, IndexingSettings::default());
        let abs = if cfg!(windows) {
            "C:\\models\\e5"
        } else {
            "/models/e5"
        };
        let ok = IndexingSettings {
            enabled: true,
            model_package: abs.into(),
            space_id: "spc_0123456789abcdef0123456789abcdef".into(),
            profile: Some("balanced".into()),
            ..Default::default()
        };
        ok.validate().unwrap();
        assert_eq!(
            ok.profile().unwrap(),
            Some(memory_core::resources::Profile::Balanced)
        );
        for bad in [
            IndexingSettings {
                model_package: String::new(),
                ..ok.clone()
            },
            IndexingSettings {
                model_package: "relative/dir".into(),
                ..ok.clone()
            },
            IndexingSettings {
                space_id: "not a space".into(),
                ..ok.clone()
            },
            IndexingSettings {
                space_id: "mem_123".into(),
                ..ok.clone()
            },
            IndexingSettings {
                batch: 0,
                ..ok.clone()
            },
            IndexingSettings {
                batch: 1000,
                ..ok.clone()
            },
            IndexingSettings {
                poll_ms: 1,
                ..ok.clone()
            },
            IndexingSettings {
                idle_unload_secs: 0,
                ..ok.clone()
            },
            IndexingSettings {
                profile: Some("turbo".into()),
                ..ok.clone()
            },
            IndexingSettings {
                measured_runtime_ram_mb: Some(0),
                ..ok.clone()
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
        // disabled: the model fields are not required
        IndexingSettings {
            model_package: String::new(),
            space_id: String::new(),
            enabled: false,
            ..ok
        }
        .validate()
        .unwrap();
    }
}

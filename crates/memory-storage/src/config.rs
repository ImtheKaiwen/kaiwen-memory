//! `config.json` of a vault. Missing keys take defaults. Search normalisation is EXPERIMENTAL.

use memory_core::StoreError;
use memory_core::search::{Normalization, SearchConfig};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchSettings {
    /// `none` (default), `turkic` or `turkic_ascii` (experimental, ADR-0010).
    pub normalization: String,
    /// 0 = exact terms. 4..=12: prefix matching on the first N characters (experimental).
    pub prefix_len: u8,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            normalization: "none".into(),
            prefix_len: 0,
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
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct VaultConfig {
    pub version: u32,
    pub search: SearchSettings,
    pub daemon: DaemonSettings,
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            version: 1,
            search: SearchSettings::default(),
            daemon: DaemonSettings::default(),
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
        })
    }

    pub fn validate(&self) -> Result<(), StoreError> {
        self.search_config()?;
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
        {
            return Err(StoreError::Invalid(
                "config: daemon settings out of range".into(),
            ));
        }
        Ok(())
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

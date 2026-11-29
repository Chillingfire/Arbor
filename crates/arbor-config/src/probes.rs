use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::{ConfigError, RoleConfig, Roles};

pub const PROBE_CACHE_FILE: &str = "probes.toml";

pub fn probe_cache_path(user_config: &Path) -> PathBuf {
    user_config.with_file_name(PROBE_CACHE_FILE)
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ProbeCache {
    #[serde(default, rename = "probe")]
    probes: Vec<ProbedModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ProbedModel {
    model: String,
    temperature: f64,
}

impl ProbeCache {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|cache_toml| toml::from_str(&cache_toml).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let io_error = |source| ConfigError::Io {
            path: path.to_owned(),
            source,
        };
        let cache_toml = toml::to_string(self).expect("the probe cache serializes");
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io_error)?;
        }
        fs::write(path, cache_toml).map_err(io_error)
    }

    pub fn contains(&self, role: &RoleConfig) -> bool {
        self.probes
            .iter()
            .any(|probed| probed.model == role.model && probed.temperature == role.temperature)
    }

    pub fn record(&mut self, role: &RoleConfig) {
        if !self.contains(role) {
            self.probes.push(ProbedModel {
                model: role.model.clone(),
                temperature: role.temperature,
            });
        }
    }

    pub fn unprobed(&self, roles: &Roles) -> Vec<RoleConfig> {
        let mut unprobed: Vec<RoleConfig> = Vec::new();
        for (_, role) in roles.named() {
            if !self.contains(role) && !unprobed.contains(role) {
                unprobed.push(role.clone());
            }
        }
        unprobed
    }
}

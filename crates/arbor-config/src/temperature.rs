use std::fmt;

use crate::config::{RoleConfig, Roles};

const ANTHROPIC_MAX_TEMPERATURE: f64 = 1.0;
const OTHER_PROVIDERS_MAX_TEMPERATURE: f64 = 2.0;

pub fn max_temperature(model: &str) -> f64 {
    if model.starts_with("anthropic/") {
        ANTHROPIC_MAX_TEMPERATURE
    } else {
        OTHER_PROVIDERS_MAX_TEMPERATURE
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemperatureOutOfRange {
    pub role: &'static str,
    pub model: String,
    pub temperature: f64,
    pub max_temperature: f64,
}

impl fmt::Display for TemperatureOutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the {} temperature {} is outside 0–{} for {}",
            self.role, self.temperature, self.max_temperature, self.model
        )
    }
}

impl std::error::Error for TemperatureOutOfRange {}

impl RoleConfig {
    pub fn check_temperature(&self, role: &'static str) -> Result<(), TemperatureOutOfRange> {
        let max_temperature = max_temperature(&self.model);
        if (0.0..=max_temperature).contains(&self.temperature) {
            Ok(())
        } else {
            Err(TemperatureOutOfRange {
                role,
                model: self.model.clone(),
                temperature: self.temperature,
                max_temperature,
            })
        }
    }
}

impl Roles {
    pub fn named(&self) -> [(&'static str, &RoleConfig); 3] {
        [
            ("Planner", &self.planner),
            ("Scaffolder", &self.scaffolder),
            ("Writer", &self.writer),
        ]
    }

    pub fn temperature_problems(&self) -> Vec<TemperatureOutOfRange> {
        self.named()
            .into_iter()
            .filter_map(|(role, role_config)| role_config.check_temperature(role).err())
            .collect()
    }

    pub fn recommended() -> Self {
        crate::Config::default().roles
    }
}

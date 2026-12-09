//! Runtime configuration, read once from the environment at startup.

use std::{env, path::PathBuf, time::Duration};

use crate::llm::FaultMode;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{name} must be {expected}, got {value:?}")]
    Invalid {
        name: &'static str,
        expected: &'static str,
        value: String,
    },
}

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    /// Where profiles are persisted as JSON. `None` keeps everything in memory.
    pub data_path: Option<PathBuf>,
    pub anthropic_api_key: Option<String>,
    pub llm_model: String,
    pub llm_timeout: Duration,
    /// Deliberately break the LLM, to demo and test the fallbacks.
    pub llm_fault: FaultMode,
}

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Ok(Self {
            port: parse_var("PORT", "a port number", 3000)?,
            data_path: env::var_os("DATA_PATH").map(PathBuf::from),
            anthropic_api_key: env::var("ANTHROPIC_API_KEY")
                .ok()
                .filter(|key| !key.trim().is_empty()),
            llm_model: env::var("LLM_MODEL").unwrap_or_else(|_| "claude-haiku-5-5".to_owned()),
            llm_timeout: Duration::from_secs(parse_var(
                "LLM_TIMEOUT_SECS",
                "a whole number of seconds",
                20,
            )?),
            llm_fault: match env::var("LLM_FAULT") {
                Ok(value) => value.parse().map_err(|_| ConfigError::Invalid {
                    name: "LLM_FAULT",
                    expected: "one of none, error, timeout, garbage",
                    value,
                })?,
                Err(_) => FaultMode::None,
            },
        })
    }
}

fn parse_var<T: std::str::FromStr>(
    name: &'static str,
    expected: &'static str,
    default: T,
) -> Result<T, ConfigError> {
    match env::var(name) {
        Ok(value) => value.parse().map_err(|_| ConfigError::Invalid {
            name,
            expected,
            value,
        }),
        Err(_) => Ok(default),
    }
}

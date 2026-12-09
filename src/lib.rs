//! pathfinder: personal learning paths from a skill profile and a goal.

pub mod agent;
pub mod api;
pub mod config;
pub mod gap;
pub mod goal;
pub mod llm;
pub mod path;
pub mod profile;
pub mod skills;
pub mod store;

use std::sync::Arc;

use agent::Agent;
use llm::{Anthropic, Faulty, LlmError, SharedLlm, Unconfigured};

pub use config::Config;
use skills::{GraphError, SkillGraph};
use store::{Store, StoreError};

/// Shared state handed to every request handler.
#[derive(Clone)]
pub struct AppState {
    pub graph: Arc<SkillGraph>,
    pub store: Store,
    pub agent: Agent,
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Llm(#[from] LlmError),
}

impl AppState {
    pub async fn from_config(config: &Config) -> Result<Self, StartupError> {
        let store = match &config.data_path {
            Some(path) => Store::open(path.clone()).await?,
            None => Store::in_memory(),
        };
        let real: SharedLlm = match &config.anthropic_api_key {
            Some(key) => Arc::new(Anthropic::new(
                key.clone(),
                config.llm_model.clone(),
                config.llm_timeout,
            )?),
            None => Arc::new(Unconfigured),
        };
        let llm: SharedLlm = Arc::new(Faulty {
            inner: real,
            mode: config.llm_fault,
            timeout: config.llm_timeout,
        });
        Ok(Self::new(SkillGraph::embedded()?, store, llm))
    }

    /// Assemble state from parts. Tests use this to plug in a scripted LLM.
    pub fn new(graph: SkillGraph, store: Store, llm: SharedLlm) -> Self {
        Self {
            graph: Arc::new(graph),
            store,
            agent: Agent::new(llm),
        }
    }

    pub fn llm_description(&self) -> String {
        self.agent.describe()
    }
}

pub fn build_router(state: AppState) -> axum::Router {
    api::router(state)
}

//! pathfinder: personal learning paths from a skill profile and a goal.

pub mod api;
pub mod config;
pub mod gap;
pub mod goal;
pub mod path;
pub mod profile;
pub mod skills;
pub mod store;

use std::sync::Arc;

pub use config::Config;
use skills::{GraphError, SkillGraph};
use store::{Store, StoreError};

/// Shared state handed to every request handler.
#[derive(Clone)]
pub struct AppState {
    pub graph: Arc<SkillGraph>,
    pub store: Store,
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl AppState {
    pub async fn from_config(config: &Config) -> Result<Self, StartupError> {
        let store = match &config.data_path {
            Some(path) => Store::open(path.clone()).await?,
            None => Store::in_memory(),
        };
        Ok(Self {
            graph: Arc::new(SkillGraph::embedded()?),
            store,
        })
    }
}

pub fn build_router(state: AppState) -> axum::Router {
    api::router(state)
}

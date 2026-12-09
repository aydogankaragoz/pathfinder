//! pathfinder: personal learning paths from a skill profile and a goal.

pub mod config;

use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

pub use config::Config;

/// Shared state handed to every request handler.
#[derive(Clone, Default)]
pub struct AppState {}

impl AppState {
    pub fn from_config(_config: &Config) -> Self {
        Self {}
    }
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

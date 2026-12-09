//! HTTP routes. Handlers stay thin: they parse input, call the domain and the store,
//! and shape the response.

pub mod error;
mod gap;
mod profiles;

use axum::{
    Json, Router,
    routing::{get, put},
};
use serde_json::{Value, json};

use crate::AppState;

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/profiles", get(profiles::list).post(profiles::create))
        .route(
            "/profiles/{id}",
            get(profiles::get)
                .patch(profiles::update)
                .delete(profiles::delete),
        )
        .route("/profiles/{id}/goal", put(gap::set_goal))
        .route(
            "/profiles/{id}/gap",
            get(gap::get_gap).post(gap::change_gap),
        )
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

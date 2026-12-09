//! HTTP routes. Handlers stay thin: they parse input, call the domain and the store,
//! and shape the response.

pub mod error;
mod gap;
mod path;
mod profiles;

use axum::{
    Json, Router,
    routing::{get, post, put},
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
        .route("/profiles/{id}/path", get(path::get).post(path::build))
        .route("/profiles/{id}/path/coach", post(path::coach))
        .route("/profiles/{id}/path/sessions", post(path::log_session))
        .route(
            "/profiles/{id}/path/steps/{skill}/complete",
            post(path::complete_step),
        )
        .route("/profiles/{id}/progress", get(path::progress))
        .route("/profiles/{id}/today", get(path::today))
        .with_state(state)
}

async fn health() -> Json<Value> {
    Json(json!({ "status": "ok" }))
}

// Library crate: all modules are exposed here so integration tests in
// `tests/` (and future consumers) can import them. `src/main.rs` is a thin
// binary that wires this library into an HTTP server.
use axum::routing::{get, post};
use axum::Router;

use config::AppState;

pub mod auth;
pub mod config;
pub mod error;
pub mod routes;

/// Build the API router with all routes and shared state attached.
pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(routes::health))
        .route("/api/auth/register", post(routes::auth::register))
        .route("/api/auth/login", post(routes::auth::login))
        .route("/api/quizzes", get(routes::quizzes::list_quizzes))
        .route(
            "/api/quizzes/generate",
            post(routes::quizzes::generate_quiz),
        )
        .route("/api/quizzes/{id}", get(routes::quizzes::get_quiz))
        .route(
            "/api/quizzes/{id}/submit",
            post(routes::quizzes::submit_quiz),
        )
        .route(
            "/api/quizzes/{id}/attempt",
            post(routes::quizzes::start_attempt),
        )
        .route("/api/me/history", get(routes::history::my_history))
        .route("/api/attempts/{id}", get(routes::history::get_attempt))
        .with_state(state)
}

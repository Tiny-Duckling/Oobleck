pub mod auth;
pub mod health;
pub mod history;
pub mod quizzes;

use axum::routing::{get, post};
use axum::Router;

use crate::app_state::AppState;

/// Build the API router with all routes and shared state attached.
pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health::health))
        .route("/api/auth/register", post(auth::register))
        .route("/api/auth/login", post(auth::login))
        .route("/api/quizzes", get(quizzes::list_quizzes))
        .route("/api/quizzes/generate", post(quizzes::generate_quiz))
        .route("/api/quizzes/{id}", get(quizzes::get_quiz))
        .route("/api/quizzes/{id}/submit", post(quizzes::submit_quiz))
        .route("/api/quizzes/{id}/attempt", post(quizzes::start_attempt))
        .route("/api/me/history", get(history::my_history))
        .route("/api/attempts/{id}", get(history::get_attempt))
        .with_state(state)
}

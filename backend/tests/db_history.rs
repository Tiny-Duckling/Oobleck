mod common;

use axum::http::{Method, StatusCode};
use common::{app_state, create_quiz, create_user, request, QuestionSpec};
use oobleck_backend::routes::build_router;
use sqlx::PgPool;

#[sqlx::test(migrations = "./migrations")]
async fn history_and_review_include_unsubmitted_attempts_for_owner_only(pool: PgPool) {
    let owner = create_user(&pool, "history-owner").await;
    let other = create_user(&pool, "history-other").await;
    let quiz = create_quiz(
        &pool,
        "History Quiz",
        None,
        &[QuestionSpec {
            text: "Q1",
            options: &[("right", true), ("wrong", false)],
        }],
    )
    .await;
    let app = build_router(app_state(&pool));

    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/attempt", quiz.id),
        Some(&owner.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let attempt_id = body["attempt_id"].as_str().unwrap().to_string();

    // In-progress attempts appear in history with null score/submitted_at.
    let (status, history) = request(
        &app,
        Method::GET,
        "/api/me/history",
        Some(&owner.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let history = history.as_array().expect("history array");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["id"].as_str().unwrap(), attempt_id);
    assert_eq!(history[0]["quiz_title"], "History Quiz");
    assert_eq!(history[0]["total_questions"], 1);
    assert!(history[0]["score"].is_null());
    assert!(history[0]["submitted_at"].is_null());
    assert!(history[0]["started_at"].is_string());

    // Reviewing an in-progress attempt returns metadata with no answer rows yet.
    let (status, review) = request(
        &app,
        Method::GET,
        &format!("/api/attempts/{attempt_id}"),
        Some(&owner.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(review["score"].is_null());
    assert!(review["submitted_at"].is_null());
    assert_eq!(review["results"], serde_json::json!([]));

    // Another user sees neither the attempt in history nor its review page.
    let (status, history) = request(
        &app,
        Method::GET,
        "/api/me/history",
        Some(&other.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history, serde_json::json!([]));

    let (status, body) = request(
        &app,
        Method::GET,
        &format!("/api/attempts/{attempt_id}"),
        Some(&other.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "attempt not found");
}

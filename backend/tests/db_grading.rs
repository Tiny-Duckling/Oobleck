mod common;

use axum::http::{Method, StatusCode};
use common::{app_state, create_quiz, create_user, request, QuestionSpec};
use oobleck_backend::routes::build_router;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

fn grading_quiz(pool: &PgPool) -> impl std::future::Future<Output = common::QuizFixture> + '_ {
    create_quiz(
        pool,
        "Grading Quiz",
        Some("Testing"),
        &[
            QuestionSpec {
                text: "Q1",
                options: &[("Q1 right", true), ("Q1 wrong", false)],
            },
            QuestionSpec {
                text: "Q2",
                options: &[("Q2 right", true), ("Q2 wrong", false)],
            },
            QuestionSpec {
                text: "Q3",
                options: &[("Q3 right", true), ("Q3 wrong", false)],
            },
        ],
    )
}

#[sqlx::test(migrations = "./migrations")]
async fn grades_correct_wrong_and_unanswered_answers(pool: PgPool) {
    let user = create_user(&pool, "alice").await;
    let quiz = grading_quiz(&pool).await;
    let app = build_router(app_state(&pool));

    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/attempt", quiz.id),
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let attempt_id = Uuid::parse_str(body["attempt_id"].as_str().expect("attempt_id")).unwrap();

    let submit_body = json!({
        "attempt_id": attempt_id,
        "answers": [
            {
                "question_id": quiz.questions[0].id,
                "selected_option_id": quiz.questions[0].correct_option_id,
            },
            {
                "question_id": quiz.questions[1].id,
                "selected_option_id": quiz.questions[1].incorrect_option_id,
            },
        ],
    });
    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/submit", quiz.id),
        Some(&user.token),
        Some(submit_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["attempt_id"].as_str().unwrap(), attempt_id.to_string());
    assert_eq!(body["score"], 1);
    assert_eq!(body["total_questions"], 3);

    let results = body["results"].as_array().expect("results array");
    assert_eq!(results.len(), 3);
    assert_eq!(results[0]["is_correct"], true);
    assert_eq!(
        results[0]["selected_option_id"],
        quiz.questions[0].correct_option_id.to_string()
    );
    assert_eq!(results[1]["is_correct"], false);
    assert_eq!(
        results[1]["selected_option_id"],
        quiz.questions[1].incorrect_option_id.to_string()
    );
    assert_eq!(results[2]["is_correct"], false);
    assert!(results[2]["selected_option_id"].is_null());
    assert_eq!(
        results[2]["correct_option_id"],
        quiz.questions[2].correct_option_id.to_string()
    );

    // Review endpoint returns the stored results with option texts.
    let (status, review) = request(
        &app,
        Method::GET,
        &format!("/api/attempts/{attempt_id}"),
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(review["score"], 1);
    let review_results = review["results"].as_array().expect("review results");
    assert_eq!(review_results.len(), 3);
    assert_eq!(review_results[0]["question_text"], "Q1");
    assert_eq!(review_results[0]["selected_option_text"], "Q1 right");
    assert_eq!(review_results[0]["correct_option_text"], "Q1 right");
    assert_eq!(review_results[1]["selected_option_text"], "Q2 wrong");
    assert!(review_results[2]["selected_option_text"].is_null());
    assert_eq!(review_results[2]["correct_option_text"], "Q3 right");

    let (status, history) = request(
        &app,
        Method::GET,
        "/api/me/history",
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let history = history.as_array().expect("history array");
    assert_eq!(history.len(), 1);
    assert_eq!(history[0]["id"].as_str().unwrap(), attempt_id.to_string());
    assert_eq!(history[0]["quiz_title"], "Grading Quiz");
    assert_eq!(history[0]["score"], 1);
    assert_eq!(history[0]["total_questions"], 3);
    assert!(history[0]["submitted_at"].is_string());
}

#[sqlx::test(migrations = "./migrations")]
async fn start_attempt_is_idempotent_and_submit_without_attempt_id_works(pool: PgPool) {
    let user = create_user(&pool, "bob").await;
    let quiz = grading_quiz(&pool).await;
    let app = build_router(app_state(&pool));

    let (status, first) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/attempt", quiz.id),
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, second) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/attempt", quiz.id),
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["attempt_id"], second["attempt_id"]);

    let attempt_id = Uuid::parse_str(first["attempt_id"].as_str().unwrap()).unwrap();
    let attempt_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM attempts WHERE user_id = $1 AND quiz_id = $2")
            .bind(user.id)
            .bind(quiz.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(attempt_count, 1);

    // Omitting attempt_id picks up the in-progress attempt created above.
    let submit_body = json!({
        "answers": [{
            "question_id": quiz.questions[0].id,
            "selected_option_id": quiz.questions[0].correct_option_id,
        }],
    });
    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/submit", quiz.id),
        Some(&user.token),
        Some(submit_body),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["attempt_id"].as_str().unwrap(), attempt_id.to_string());
    assert_eq!(body["score"], 1);

    let (score, submitted): (Option<i32>, bool) =
        sqlx::query_as("SELECT score, submitted_at IS NOT NULL FROM attempts WHERE id = $1")
            .bind(attempt_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(score, Some(1));
    assert!(submitted);
}

#[sqlx::test(migrations = "./migrations")]
async fn submit_rejects_foreign_attempt_wrong_quiz_and_missing_quiz(pool: PgPool) {
    let owner = create_user(&pool, "owner").await;
    let other = create_user(&pool, "intruder").await;
    let quiz = grading_quiz(&pool).await;
    let second_quiz = create_quiz(
        &pool,
        "Other Quiz",
        None,
        &[QuestionSpec {
            text: "Only question",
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

    let answers = json!({
        "attempt_id": attempt_id,
        "answers": [{
            "question_id": quiz.questions[0].id,
            "selected_option_id": quiz.questions[0].correct_option_id,
        }],
    });

    // Another user cannot submit someone else's attempt.
    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/submit", quiz.id),
        Some(&other.token),
        Some(answers.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "attempt not found");

    // The attempt id is bound to its quiz.
    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/submit", second_quiz.id),
        Some(&owner.token),
        Some(answers.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "attempt not found");

    // Unknown quiz ids are rejected before touching attempts.
    let (status, body) = request(
        &app,
        Method::POST,
        &format!("/api/quizzes/{}/submit", Uuid::new_v4()),
        Some(&owner.token),
        Some(answers),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "quiz not found");

    // Owner's attempt is still unsubmitted.
    let submitted: bool =
        sqlx::query_scalar("SELECT submitted_at IS NOT NULL FROM attempts WHERE id = $1")
            .bind(Uuid::parse_str(&attempt_id).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(!submitted);
}

#[sqlx::test(migrations = "./migrations")]
async fn concurrent_start_attempt_and_double_submit(pool: PgPool) {
    let user = create_user(&pool, "concurrent").await;
    let quiz = grading_quiz(&pool).await;
    let app = build_router(app_state(&pool));

    let uri = format!("/api/quizzes/{}/attempt", quiz.id);
    let (first, second) = tokio::join!(
        request(&app, Method::POST, &uri, Some(&user.token), None),
        request(&app, Method::POST, &uri, Some(&user.token), None),
    );
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(second.0, StatusCode::OK);
    assert_eq!(first.1["attempt_id"], second.1["attempt_id"]);
    let attempt_id = first.1["attempt_id"].as_str().unwrap().to_string();

    let attempt_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM attempts WHERE user_id = $1 AND quiz_id = $2")
            .bind(user.id)
            .bind(quiz.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(attempt_count, 1);

    let submit_uri = format!("/api/quizzes/{}/submit", quiz.id);
    let submit_body = json!({
        "attempt_id": attempt_id,
        "answers": [
            {
                "question_id": quiz.questions[0].id,
                "selected_option_id": quiz.questions[0].correct_option_id,
            },
            {
                "question_id": quiz.questions[1].id,
                "selected_option_id": quiz.questions[1].correct_option_id,
            },
        ],
    });
    let (first, second) = tokio::join!(
        request(
            &app,
            Method::POST,
            &submit_uri,
            Some(&user.token),
            Some(submit_body.clone()),
        ),
        request(
            &app,
            Method::POST,
            &submit_uri,
            Some(&user.token),
            Some(submit_body),
        ),
    );

    let (success, conflict) = match (first.0, second.0) {
        (StatusCode::OK, StatusCode::CONFLICT) => (first, second),
        (StatusCode::CONFLICT, StatusCode::OK) => (second, first),
        other => panic!("expected one 200 and one 409, got {other:?}"),
    };
    assert_eq!(success.1["score"], 2);
    assert_eq!(conflict.1["error"], "attempt already submitted");

    // The double-submit must not duplicate stored answers (one row per
    // question, including the unanswered one).
    let answer_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM attempt_answers WHERE attempt_id = $1")
            .bind(Uuid::parse_str(&attempt_id).unwrap())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(answer_count, quiz.questions.len() as i64);
}

#[sqlx::test(migrations = "./migrations")]
async fn partial_unique_indexes_are_enforced(pool: PgPool) {
    let user = create_user(&pool, "constraints").await;
    let quiz = create_quiz(
        &pool,
        "Constraint Quiz",
        None,
        &[QuestionSpec {
            text: "Q1",
            options: &[("right", true), ("wrong", false)],
        }],
    )
    .await;

    // At most one in-progress attempt per user and quiz.
    sqlx::query("INSERT INTO attempts (user_id, quiz_id) VALUES ($1, $2)")
        .bind(user.id)
        .bind(quiz.id)
        .execute(&pool)
        .await
        .expect("first in-progress attempt");
    let err = sqlx::query("INSERT INTO attempts (user_id, quiz_id) VALUES ($1, $2)")
        .bind(user.id)
        .bind(quiz.id)
        .execute(&pool)
        .await
        .expect_err("duplicate in-progress attempt must fail");
    assert!(err
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation()));

    // Submitted attempts are outside the partial index and may repeat.
    for _ in 0..2 {
        sqlx::query(
            "INSERT INTO attempts (user_id, quiz_id, score, submitted_at) \
             VALUES ($1, $2, 1, now())",
        )
        .bind(user.id)
        .bind(quiz.id)
        .execute(&pool)
        .await
        .expect("submitted attempts may repeat");
    }

    // At most one correct option per question; extra incorrect options are fine.
    let err = sqlx::query(
        "INSERT INTO options (question_id, text, is_correct, position) \
         VALUES ($1, 'second correct', true, 9)",
    )
    .bind(quiz.questions[0].id)
    .execute(&pool)
    .await
    .expect_err("second correct option must fail");
    assert!(err
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation()));

    sqlx::query(
        "INSERT INTO options (question_id, text, is_correct, position) \
         VALUES ($1, 'another wrong', false, 9)",
    )
    .bind(quiz.questions[0].id)
    .execute(&pool)
    .await
    .expect("extra incorrect option should be allowed");
}

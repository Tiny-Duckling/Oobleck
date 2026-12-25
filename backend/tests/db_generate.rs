mod common;

use axum::http::{Method, StatusCode};
use common::{app_state, create_quiz, create_subject, create_user, request, QuestionSpec};
use oobleck_backend::routes::build_router;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

fn source_quiz_spec() -> [QuestionSpec<'static>; 3] {
    [
        QuestionSpec {
            text: "Source Q1",
            options: &[("S1 right", true), ("S1 wrong", false)],
        },
        QuestionSpec {
            text: "Source Q2",
            options: &[("S2 wrong a", false), ("S2 right", true)],
        },
        QuestionSpec {
            text: "Source Q3",
            options: &[
                ("S3 wrong a", false),
                ("S3 wrong b", false),
                ("S3 right", true),
            ],
        },
    ]
}

#[sqlx::test(migrations = "./migrations")]
async fn generate_copies_questions_and_hides_generated_quizzes_from_list(pool: PgPool) {
    let user = create_user(&pool, "generator").await;
    let subject_id = create_subject(&pool, "Vocabulary").await;
    let source = create_quiz(
        &pool,
        "Source Quiz",
        Some("Vocabulary"),
        &source_quiz_spec(),
    )
    .await;
    let app = build_router(app_state(&pool));

    // Subject lookup is case-insensitive.
    let (status, body) = request(
        &app,
        Method::POST,
        "/api/quizzes/generate",
        Some(&user.token),
        Some(json!({"subject": "vocabulary", "count": 2})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let generated_id = Uuid::parse_str(body["quiz_id"].as_str().expect("quiz_id")).unwrap();

    let (is_generated, total_questions): (bool, i32) =
        sqlx::query_as("SELECT is_generated, total_questions FROM quizzes WHERE id = $1")
            .bind(generated_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(is_generated);
    assert_eq!(total_questions, 2);

    let generated_questions: Vec<(Uuid, String, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, text, subject_id FROM questions WHERE quiz_id = $1 ORDER BY position",
    )
    .bind(generated_id)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(generated_questions.len(), 2);

    let source_question_ids: Vec<Uuid> = source.questions.iter().map(|q| q.id).collect();
    for (question_id, text, question_subject_id) in &generated_questions {
        assert!(!source_question_ids.contains(question_id));
        assert_eq!(*question_subject_id, Some(subject_id));
        let source_question = source
            .questions
            .iter()
            .find(|q| q.text == *text)
            .expect("generated question must match a source question");

        let generated_options: Vec<(Uuid, String, bool, i32)> = sqlx::query_as(
            "SELECT id, text, is_correct, position FROM options \
             WHERE question_id = $1 ORDER BY position",
        )
        .bind(question_id)
        .fetch_all(&pool)
        .await
        .unwrap();
        let source_options: Vec<(Uuid, String, bool, i32)> = sqlx::query_as(
            "SELECT id, text, is_correct, position FROM options \
             WHERE question_id = $1 ORDER BY position",
        )
        .bind(source_question.id)
        .fetch_all(&pool)
        .await
        .unwrap();

        assert_eq!(generated_options.len(), source_options.len());
        assert_eq!(
            generated_options
                .iter()
                .filter(|(_, _, is_correct, _)| *is_correct)
                .count(),
            1
        );
        for (
            (generated_option_id, generated_text, generated_correct, generated_pos),
            (source_option_id, source_text, source_correct, source_pos),
        ) in generated_options.iter().zip(source_options.iter())
        {
            assert_ne!(generated_option_id, source_option_id);
            assert_eq!(generated_text, source_text);
            assert_eq!(generated_correct, source_correct);
            assert_eq!(generated_pos, source_pos);
        }
    }

    // Generated quizzes are excluded from the public quiz list.
    let (status, list) = request(&app, Method::GET, "/api/quizzes", None, None).await;
    assert_eq!(status, StatusCode::OK);
    let list = list.as_array().expect("quiz list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"].as_str().unwrap(), source.id.to_string());
    assert_eq!(list[0]["question_count"], 3);
    assert_eq!(list[0]["subjects"], json!(["Vocabulary"]));

    // Quiz detail still works for generated quizzes, without leaking is_correct.
    let (status, detail) = request(
        &app,
        Method::GET,
        &format!("/api/quizzes/{generated_id}"),
        Some(&user.token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let detail_questions = detail["questions"].as_array().expect("questions");
    assert_eq!(detail_questions.len(), 2);
    for question in detail_questions {
        for option in question["options"].as_array().expect("options") {
            assert!(option.get("is_correct").is_none());
        }
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn generate_clamps_count_and_handles_bad_subjects(pool: PgPool) {
    let user = create_user(&pool, "clamp").await;
    create_quiz(
        &pool,
        "Source Quiz",
        Some("Vocabulary"),
        &source_quiz_spec(),
    )
    .await;
    create_subject(&pool, "Empty Subject").await;
    let app = build_router(app_state(&pool));

    // count below 1 is clamped to 1.
    let (status, body) = request(
        &app,
        Method::POST,
        "/api/quizzes/generate",
        Some(&user.token),
        Some(json!({"subject": "Vocabulary", "count": 0})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let quiz_id = Uuid::parse_str(body["quiz_id"].as_str().unwrap()).unwrap();
    let question_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM questions WHERE quiz_id = $1")
            .bind(quiz_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(question_count, 1);

    // count above the number of available questions yields all of them.
    let (status, body) = request(
        &app,
        Method::POST,
        "/api/quizzes/generate",
        Some(&user.token),
        Some(json!({"subject": "Vocabulary", "count": 100})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let quiz_id = Uuid::parse_str(body["quiz_id"].as_str().unwrap()).unwrap();
    let question_count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM questions WHERE quiz_id = $1")
            .bind(quiz_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(question_count, 3);

    let (status, body) = request(
        &app,
        Method::POST,
        "/api/quizzes/generate",
        Some(&user.token),
        Some(json!({"subject": "Unknown", "count": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "subject not found");

    let (status, body) = request(
        &app,
        Method::POST,
        "/api/quizzes/generate",
        Some(&user.token),
        Some(json!({"subject": "Empty Subject", "count": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"], "subject has no questions");
}

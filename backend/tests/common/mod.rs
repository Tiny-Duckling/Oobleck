#![allow(dead_code)]

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use axum::Router;
use oobleck_backend::auth::create_token;
use oobleck_backend::app_state::AppState;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

pub const JWT_SECRET: &str = "test-jwt-secret-at-least-32-characters-long";

pub fn app_state(pool: &PgPool) -> AppState {
    AppState {
        db: pool.clone(),
        jwt_secret: JWT_SECRET.to_string(),
    }
}

pub struct TestUser {
    pub id: Uuid,
    pub token: String,
}

pub async fn create_user(pool: &PgPool, username: &str) -> TestUser {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (username, password_hash) VALUES ($1, 'not-used-in-tests') RETURNING id",
    )
    .bind(username)
    .fetch_one(pool)
    .await
    .expect("insert user");
    let token = create_token(&id.to_string(), username, JWT_SECRET).expect("create token");
    TestUser { id, token }
}

/// Send an HTTP request through the Axum router and return the status and
/// parsed JSON body (or `Null` when the body is empty).
pub async fn request(
    app: &Router,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    let body = match body {
        Some(value) => {
            builder = builder.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&value).expect("serialize request body"))
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).expect("build request"))
        .await
        .expect("request failed");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .expect("read response body");
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).expect("parse JSON response")
    };
    (status, json)
}

pub struct QuestionSpec<'a> {
    pub text: &'a str,
    pub options: &'a [(&'a str, bool)],
}

pub struct QuestionFixture {
    pub id: Uuid,
    pub text: String,
    pub correct_option_id: Uuid,
    pub incorrect_option_id: Uuid,
}

pub struct QuizFixture {
    pub id: Uuid,
    pub subject_id: Option<Uuid>,
    pub questions: Vec<QuestionFixture>,
}

pub async fn create_subject(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar(
        "INSERT INTO subjects (name) VALUES ($1) \
         ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id",
    )
    .bind(name)
    .fetch_one(pool)
    .await
    .expect("insert subject")
}

pub async fn create_quiz(
    pool: &PgPool,
    title: &str,
    subject_name: Option<&str>,
    questions: &[QuestionSpec<'_>],
) -> QuizFixture {
    let subject_id = match subject_name {
        Some(name) => Some(create_subject(pool, name).await),
        None => None,
    };
    let quiz_id: Uuid = sqlx::query_scalar(
        "INSERT INTO quizzes (title, description, total_questions) \
         VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(title)
    .bind(format!("{title} description"))
    .bind(questions.len() as i32)
    .fetch_one(pool)
    .await
    .expect("insert quiz");

    let mut fixtures = Vec::with_capacity(questions.len());
    for (position, spec) in questions.iter().enumerate() {
        let question_id: Uuid = sqlx::query_scalar(
            "INSERT INTO questions (quiz_id, text, position, subject_id) \
             VALUES ($1, $2, $3, $4) RETURNING id",
        )
        .bind(quiz_id)
        .bind(spec.text)
        .bind(position as i32)
        .bind(subject_id)
        .fetch_one(pool)
        .await
        .expect("insert question");

        let mut correct_option_id = None;
        let mut incorrect_option_id = None;
        for (option_position, (text, is_correct)) in spec.options.iter().enumerate() {
            let option_id: Uuid = sqlx::query_scalar(
                "INSERT INTO options (question_id, text, is_correct, position) \
                 VALUES ($1, $2, $3, $4) RETURNING id",
            )
            .bind(question_id)
            .bind(*text)
            .bind(*is_correct)
            .bind(option_position as i32)
            .fetch_one(pool)
            .await
            .expect("insert option");
            if *is_correct {
                correct_option_id = Some(option_id);
            } else if incorrect_option_id.is_none() {
                incorrect_option_id = Some(option_id);
            }
        }

        fixtures.push(QuestionFixture {
            id: question_id,
            text: spec.text.to_string(),
            correct_option_id: correct_option_id.expect("question needs one correct option"),
            incorrect_option_id: incorrect_option_id.expect("question needs one incorrect option"),
        });
    }

    QuizFixture {
        id: quiz_id,
        subject_id,
        questions: fixtures,
    }
}

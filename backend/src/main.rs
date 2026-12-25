use anyhow::Context;
use axum::http::{header, Method};
use oobleck_backend::config::{AppState, Config};
use sqlx::postgres::PgPoolOptions;
use std::net::SocketAddr;
use tower_http::cors::CorsLayer;
use tower_http::trace::TraceLayer;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();

    let filter = EnvFilter::try_from_default_env().context("parse RUST_LOG")?;
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let config = Config::load().context("load configuration")?;

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.database_url)
        .await
        .context("connect to database")?;

    // Run migrations on startup.
    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("run database migrations")?;

    let state = AppState {
        db: pool.clone(),
        jwt_secret: config.jwt_secret,
    };

    let cors = CorsLayer::new()
        .allow_origin(config.cors_origins)
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
        // Cache preflight results in the browser for a day instead of
        // re-running OPTIONS before every cross-origin request.
        .max_age(std::time::Duration::from_secs(86_400));

    let app = oobleck_backend::routes::build_router(state)
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    let addr = SocketAddr::new(config.host, config.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("bind {addr}"))?;
    tracing::info!("listening on http://{addr}");

    axum::serve(listener, app).await.context("serve HTTP")?;
    Ok(())
}

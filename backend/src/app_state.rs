use sqlx::PgPool;

use crate::config::Config;

/// Shared application state handed to the router and extracted by handlers
/// and auth extractors.
#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub jwt_secret: String,
}

impl AppState {
    pub fn new(db: PgPool, config: Config) -> Self {
        Self {
            db,
            jwt_secret: config.jwt_secret,
        }
    }
}

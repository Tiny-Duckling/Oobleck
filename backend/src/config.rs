use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::path::PathBuf;

use axum::http::HeaderValue;
use config::{Config as LayeredConfig, Environment, File, FileFormat};
use sqlx::PgPool;
use thiserror::Error;
use url::Url;

/// Default path for the optional TOML config file, relative to the current
/// working directory.
pub const DEFAULT_CONFIG_FILE: &str = "config.toml";

/// Environment variable naming an explicit config file path. When set, the
/// file must exist; the default `config.toml` is optional.
pub const CONFIG_FILE_ENV: &str = "CONFIG_FILE";

const DEFAULT_CORS_ORIGINS: &str = "http://localhost:5173,http://127.0.0.1:5173";

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error(
        "{0} is not set (set it in the environment or a config file; see backend/.env.example)"
    )]
    Missing(&'static str),

    #[error("{0}")]
    Load(String),

    #[error("JWT_SECRET is too short ({0} chars, need >= 32). Generate one with: openssl rand -base64 48")]
    WeakJwtSecret(usize),

    #[error(
        "invalid CORS origin {0:?} (expected scheme://host[:port], e.g. http://localhost:5173)"
    )]
    InvalidCorsOrigin(String),

    #[error("HOST must be an IP address (got {0:?})")]
    InvalidHost(String),

    #[error("PORT must be an integer between 1 and 65535 (got {0:?})")]
    InvalidPort(String),
}

/// Parse the required `HOST` variable as the IP address to bind to.
/// Hostnames are rejected so startup does not depend on DNS resolution.
pub fn parse_host(raw: &str) -> Result<IpAddr, ConfigError> {
    raw.parse::<IpAddr>()
        .map_err(|_| ConfigError::InvalidHost(raw.to_string()))
}

/// Parse the required `PORT` variable: must be a valid non-zero `u16`.
/// Invalid values fail startup instead of silently falling back, so a typo
/// cannot surface later as a proxy 502.
pub fn parse_port(raw: &str) -> Result<u16, ConfigError> {
    raw.parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| ConfigError::InvalidPort(raw.to_string()))
}

/// Parse and normalize a CORS origin to the exact form browsers send in the
/// `Origin` header: `scheme://host[:port]` — no path, query, credentials, or
/// default ports (80/443). Browsers match `Origin` strictly, so a value like
/// `localhost:5173` or `http://localhost:5173/` would silently never match;
/// rejecting those here turns a typo into a startup error instead.
pub fn parse_origin(raw: &str) -> Result<HeaderValue, ConfigError> {
    let invalid = || ConfigError::InvalidCorsOrigin(raw.to_string());

    let url = Url::parse(raw).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }

    let host = url.host_str().ok_or_else(invalid)?;
    let mut origin = format!("{}://{}", url.scheme(), host);
    if let Some(port) = url.port() {
        let is_default =
            (url.scheme() == "http" && port == 80) || (url.scheme() == "https" && port == 443);
        if !is_default {
            origin.push_str(&format!(":{port}"));
        }
    }

    HeaderValue::from_str(&origin).map_err(|_| invalid())
}

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub jwt_secret: String,
}

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub jwt_secret: String,
    pub host: IpAddr,
    pub port: u16,
    pub cors_origins: Vec<HeaderValue>,
}

// Redact secret-bearing fields so `tracing::debug!("{config:?}")` cannot leak
// credentials.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("jwt_secret", &"<redacted>")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("cors_origins", &self.cors_origins)
            .finish()
    }
}

impl Config {
    /// Load layered configuration; later layers override earlier ones:
    ///
    /// 1. Optional TOML file — `$CONFIG_FILE` if set (must exist), otherwise
    ///    `config.toml` in the current working directory if present.
    /// 2. Environment variables (`DATABASE_URL`, `JWT_SECRET`, `HOST`, `PORT`,
    ///    `CORS_ORIGINS`), including values loaded from `.env` by `dotenvy`.
    ///
    /// Values are validated after layering. See `from_layers` for the
    /// equivalent in-memory entry point used by tests.
    pub fn load() -> Result<Self, ConfigError> {
        let (path, required) = config_file_path();
        let layers = LayeredConfig::builder()
            .add_source(File::from(path).format(FileFormat::Toml).required(required))
            .add_source(Environment::default())
            .build()
            .map_err(|err| ConfigError::Load(err.to_string()))?;
        Self::from_layered(layers)
    }

    /// Build from an optional inline TOML document plus explicit environment
    /// pairs, applying the same precedence and validation as [`Config::load`].
    pub fn from_layers<K, V, I>(toml: Option<&str>, env: I) -> Result<Self, ConfigError>
    where
        K: Into<String>,
        V: Into<String>,
        I: IntoIterator<Item = (K, V)>,
    {
        let env: HashMap<String, String> = env
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();

        let mut builder = LayeredConfig::builder();
        if let Some(toml) = toml {
            builder = builder.add_source(File::from_str(toml, FileFormat::Toml));
        }
        let layers = builder
            .add_source(Environment::default().source(Some(env)))
            .build()
            .map_err(|err| ConfigError::Load(err.to_string()))?;
        Self::from_layered(layers)
    }

    fn from_layered(layers: LayeredConfig) -> Result<Self, ConfigError> {
        let database_url = required_string(&layers, "database_url", "DATABASE_URL")?;
        let jwt_secret = required_string(&layers, "jwt_secret", "JWT_SECRET")?;

        if jwt_secret.len() < 32 {
            return Err(ConfigError::WeakJwtSecret(jwt_secret.len()));
        }

        let host = parse_host(&required_string(&layers, "host", "HOST")?)?;
        let port = parse_port(&required_string(&layers, "port", "PORT")?)?;
        let cors_origins = cors_origins_from(&layers)?;

        Ok(Self {
            database_url,
            jwt_secret,
            host,
            port,
            cors_origins,
        })
    }
}

fn config_file_path() -> (PathBuf, bool) {
    match std::env::var_os(CONFIG_FILE_ENV) {
        Some(value) if !value.is_empty() => (PathBuf::from(value), true),
        _ => (PathBuf::from(DEFAULT_CONFIG_FILE), false),
    }
}

fn required_string(
    layers: &LayeredConfig,
    key: &str,
    name: &'static str,
) -> Result<String, ConfigError> {
    match layers.get_string(key) {
        Ok(value) => Ok(value),
        Err(::config::ConfigError::NotFound(_)) => Err(ConfigError::Missing(name)),
        Err(err) => Err(ConfigError::Load(err.to_string())),
    }
}

fn split_origins(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn cors_origins_from(layers: &LayeredConfig) -> Result<Vec<HeaderValue>, ConfigError> {
    let raw_origins: Vec<String> = match layers.get_array("cors_origins") {
        Ok(values) => values
            .into_iter()
            .map(|value| {
                value
                    .into_string()
                    .map(|s| s.trim().to_owned())
                    .map_err(|err| ConfigError::Load(err.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect(),
        Err(::config::ConfigError::NotFound(_)) => split_origins(DEFAULT_CORS_ORIGINS),
        Err(array_err) => match layers.get_string("cors_origins") {
            Ok(value) => split_origins(&value),
            Err(_) => return Err(ConfigError::Load(array_err.to_string())),
        },
    };

    raw_origins.iter().map(|raw| parse_origin(raw)).collect()
}

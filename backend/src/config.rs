use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::path::Path;

use config::{Config as LayeredConfig, Environment, File, FileFormat};
use thiserror::Error;

const CONFIG_DIR: &str = "config";
const DEFAULT_CONFIG_FILE: &str = "default.toml";
const LOCAL_CONFIG_FILE: &str = "local.toml";
const OOBLECK_ENV_VAR: &str = "OOBLECK_ENV";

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

    #[error("HOST must be an IP address (got {0:?})")]
    InvalidHost(String),

    #[error("PORT must be an integer between 1 and 65535 (got {0:?})")]
    InvalidPort(String),

    #[error("OOBLECK_ENV must be a non-empty file name containing only ASCII letters, digits, '_' or '-' (got {0:?})")]
    InvalidEnvironment(String),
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

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub jwt_secret: String,
    pub host: IpAddr,
    pub port: u16,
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
            .finish()
    }
}

impl Config {
    /// Load layered configuration; later layers override earlier ones:
    ///
    /// 1. Optional `config/default.toml`.
    /// 2. Optional `config/<OOBLECK_ENV>.toml` when `OOBLECK_ENV` is set; the
    ///    selected file must exist.
    /// 3. Optional `config/local.toml` (gitignored local overrides).
    /// 4. Environment variables (`DATABASE_URL`, `JWT_SECRET`, `HOST`, `PORT`),
    ///    including values loaded from `.env` by `dotenvy`.
    ///
    /// All paths are relative to the current working directory. Values are
    /// validated after layering. See [`Config::from_config_dir`] and
    /// [`Config::from_layers`] for testable equivalents.
    pub fn load() -> Result<Self, ConfigError> {
        let env_name = selected_environment()?;
        let layers = build_layers(
            Path::new(CONFIG_DIR),
            env_name.as_deref(),
            Environment::default(),
        )?;
        Self::from_layered(layers)
    }

    /// Build from a config directory using the same file layering as
    /// [`Config::load`], with an explicit `OOBLECK_ENV` value and environment
    /// variable pairs.
    pub fn from_config_dir<K, V, I>(
        config_dir: impl AsRef<Path>,
        env_name: Option<&str>,
        env: I,
    ) -> Result<Self, ConfigError>
    where
        K: Into<String>,
        V: Into<String>,
        I: IntoIterator<Item = (K, V)>,
    {
        let env_name = normalize_environment_name(env_name)?;
        let env: HashMap<String, String> = env
            .into_iter()
            .map(|(key, value)| (key.into(), value.into()))
            .collect();

        let layers = build_layers(
            config_dir.as_ref(),
            env_name.as_deref(),
            Environment::default().source(Some(env)),
        )?;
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

        Ok(Self {
            database_url,
            jwt_secret,
            host,
            port,
        })
    }
}

fn build_layers(
    config_dir: &Path,
    env_name: Option<&str>,
    environment: Environment,
) -> Result<LayeredConfig, ConfigError> {
    let mut builder = LayeredConfig::builder().add_source(
        File::from(config_dir.join(DEFAULT_CONFIG_FILE))
            .format(FileFormat::Toml)
            .required(false),
    );

    if let Some(env_name) = env_name {
        builder = builder.add_source(
            File::from(config_dir.join(format!("{env_name}.toml")))
                .format(FileFormat::Toml)
                .required(true),
        );
    }

    builder
        .add_source(
            File::from(config_dir.join(LOCAL_CONFIG_FILE))
                .format(FileFormat::Toml)
                .required(false),
        )
        .add_source(environment)
        .build()
        .map_err(|err| ConfigError::Load(err.to_string()))
}

fn selected_environment() -> Result<Option<String>, ConfigError> {
    match std::env::var(OOBLECK_ENV_VAR) {
        Ok(value) if value.is_empty() => Ok(None),
        Ok(value) => {
            validate_environment_name(&value)?;
            Ok(Some(value))
        }
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => {
            Err(ConfigError::InvalidEnvironment("<non-unicode>".to_string()))
        }
    }
}

fn normalize_environment_name(raw: Option<&str>) -> Result<Option<String>, ConfigError> {
    match raw {
        None | Some("") => Ok(None),
        Some(value) => {
            validate_environment_name(value)?;
            Ok(Some(value.to_string()))
        }
    }
}

fn validate_environment_name(value: &str) -> Result<(), ConfigError> {
    if !value.is_empty()
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
    {
        Ok(())
    } else {
        Err(ConfigError::InvalidEnvironment(value.to_string()))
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

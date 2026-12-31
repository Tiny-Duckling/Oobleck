//! Integration tests for configuration parsing/validation.
//!
//! Lives in the separate `tests/` folder (integration tests, not inline unit
//! tests), exercising the public API of the `oobleck_backend` library crate.

use std::fs;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use oobleck_backend::config::{parse_host, parse_port, Config, ConfigError};

const VALID_TOML: &str = r#"
database_url = "postgres://file-user:file-pass@localhost/file-db"
jwt_secret = "0123456789abcdef0123456789abcdef"
host = "0.0.0.0"
port = 4000
"#;

fn env(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

fn valid_env() -> Vec<(String, String)> {
    env(&[
        (
            "DATABASE_URL",
            "postgres://env-user:env-pass@localhost/env-db",
        ),
        ("JWT_SECRET", "fedcba9876543210fedcba9876543210"),
        ("HOST", "127.0.0.1"),
        ("PORT", "3000"),
    ])
}

fn secrets_only_env() -> Vec<(String, String)> {
    env(&[
        (
            "DATABASE_URL",
            "postgres://env-user:env-pass@localhost/env-db",
        ),
        ("JWT_SECRET", "fedcba9876543210fedcba9876543210"),
    ])
}

static TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempConfigDir {
    path: PathBuf,
}

impl TempConfigDir {
    fn new() -> Self {
        let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("oobleck-config-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, name: &str, contents: &str) {
        fs::write(self.path.join(name), contents).unwrap();
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempConfigDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn accepts_valid_hosts() {
    assert_eq!(parse_host("0.0.0.0").unwrap(), IpAddr::from([0, 0, 0, 0]));
    assert_eq!(
        parse_host("127.0.0.1").unwrap(),
        IpAddr::from([127, 0, 0, 1])
    );
    assert_eq!(parse_host("::1").unwrap(), "::1".parse::<IpAddr>().unwrap());
}

#[test]
fn rejects_invalid_hosts() {
    for raw in ["", "localhost", "999.1.1.1", "127.0.0.1:3000"] {
        assert!(parse_host(raw).is_err(), "{raw:?} should be rejected");
    }
}

#[test]
fn accepts_valid_ports() {
    assert_eq!(parse_port("3000").unwrap(), 3000);
    assert_eq!(parse_port("65535").unwrap(), 65535);
}

#[test]
fn rejects_invalid_ports_instead_of_falling_back() {
    for raw in ["", "abc", "0", "-1", "65536", "3000 ", "30OO"] {
        assert!(parse_port(raw).is_err(), "{raw:?} should be rejected");
    }
}

#[test]
fn loads_config_from_env() {
    let config = Config::from_layers(None, valid_env()).unwrap();

    assert_eq!(
        config.database_url,
        "postgres://env-user:env-pass@localhost/env-db"
    );
    assert_eq!(config.jwt_secret, "fedcba9876543210fedcba9876543210");
    assert_eq!(config.host, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(config.port, 3000);
}

#[test]
fn loads_typed_values_from_toml_file() {
    let config = Config::from_layers(Some(VALID_TOML), env(&[])).unwrap();

    assert_eq!(
        config.database_url,
        "postgres://file-user:file-pass@localhost/file-db"
    );
    assert_eq!(config.host, IpAddr::from([0, 0, 0, 0]));
    assert_eq!(config.port, 4000);
}

#[test]
fn env_values_override_toml_file() {
    let config = Config::from_layers(
        Some(VALID_TOML),
        env(&[
            ("PORT", "5000"),
            ("JWT_SECRET", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
        ]),
    )
    .unwrap();

    // Untouched keys still come from the TOML file.
    assert_eq!(
        config.database_url,
        "postgres://file-user:file-pass@localhost/file-db"
    );
    assert_eq!(config.host, IpAddr::from([0, 0, 0, 0]));

    // Overridden keys come from the environment.
    assert_eq!(config.jwt_secret, "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    assert_eq!(config.port, 5000);
}

#[test]
fn config_dir_layers_default_environment_and_local_files() {
    let dir = TempConfigDir::new();
    dir.write("default.toml", "host = \"127.0.0.1\"\nport = 3000\n");
    dir.write("staging.toml", "host = \"0.0.0.0\"\nport = 4000\n");
    dir.write("local.toml", "port = 5000\n");

    let config = Config::from_config_dir(dir.path(), Some("staging"), secrets_only_env()).unwrap();

    // Environment-specific file overrides default host; local.toml overrides
    // the environment-specific port.
    assert_eq!(config.host, IpAddr::from([0, 0, 0, 0]));
    assert_eq!(config.port, 5000);
}

#[test]
fn env_overrides_config_dir_layers() {
    let dir = TempConfigDir::new();
    dir.write("default.toml", "host = \"127.0.0.1\"\nport = 3000\n");
    dir.write("staging.toml", "host = \"0.0.0.0\"\nport = 4000\n");
    dir.write("local.toml", "host = \"10.0.0.1\"\nport = 5000\n");

    let config = Config::from_config_dir(dir.path(), Some("staging"), valid_env()).unwrap();

    assert_eq!(config.host, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(config.port, 3000);
}

#[test]
fn repo_default_config_loads_without_optional_files() {
    let config_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("config");

    let config = Config::from_config_dir(config_dir, None, secrets_only_env()).unwrap();

    assert_eq!(config.host, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(config.port, 3000);
}

#[test]
fn env_specific_file_is_optional_when_environment_is_unset() {
    let dir = TempConfigDir::new();
    dir.write("default.toml", "host = \"127.0.0.1\"\nport = 3000\n");

    let config = Config::from_config_dir(dir.path(), None, secrets_only_env()).unwrap();

    assert_eq!(config.host, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(config.port, 3000);
}

#[test]
fn selected_environment_file_must_exist() {
    let dir = TempConfigDir::new();
    dir.write("default.toml", "host = \"127.0.0.1\"\nport = 3000\n");

    let err =
        Config::from_config_dir(dir.path(), Some("production"), secrets_only_env()).unwrap_err();

    assert!(matches!(err, ConfigError::Load(_)), "{err:?}");
}

#[test]
fn rejects_invalid_environment_names() {
    for raw in [
        "../production",
        "staging/prod",
        "staging.toml",
        "staging prod",
    ] {
        let err = Config::from_config_dir(Path::new("."), Some(raw), valid_env()).unwrap_err();
        assert!(
            matches!(err, ConfigError::InvalidEnvironment(ref value) if value == raw),
            "{err:?}"
        );
    }
}

#[test]
fn missing_required_setting_reports_its_name() {
    let err = Config::from_layers(
        None,
        env(&[
            ("DATABASE_URL", "postgres://localhost/db"),
            ("JWT_SECRET", "0123456789abcdef0123456789abcdef"),
            ("HOST", "127.0.0.1"),
        ]),
    )
    .unwrap_err();
    assert!(matches!(err, ConfigError::Missing("PORT")), "{err:?}");

    let err = Config::from_layers(None, env(&[])).unwrap_err();
    assert!(
        matches!(err, ConfigError::Missing("DATABASE_URL")),
        "{err:?}"
    );
}

#[test]
fn invalid_toml_fails_to_load() {
    let err = Config::from_layers(Some("port = [1, 2"), env(&[])).unwrap_err();
    assert!(matches!(err, ConfigError::Load(_)), "{err:?}");
}

#[test]
fn invalid_values_from_toml_are_rejected() {
    let base = r#"
database_url = "postgres://localhost/db"
jwt_secret = "0123456789abcdef0123456789abcdef"
host = "127.0.0.1"
"#;

    let bad_port = format!("{base}port = 0\n");
    let err = Config::from_layers(Some(&bad_port), env(&[])).unwrap_err();
    assert!(matches!(err, ConfigError::InvalidPort(_)), "{err:?}");

    let short_secret = r#"
database_url = "postgres://localhost/db"
jwt_secret = "short"
host = "127.0.0.1"
port = 3000
"#;
    let err = Config::from_layers(Some(short_secret), env(&[])).unwrap_err();
    assert!(matches!(err, ConfigError::WeakJwtSecret(5)), "{err:?}");
}

#[test]
fn debug_output_redacts_secrets() {
    let config = Config::from_layers(Some(VALID_TOML), env(&[])).unwrap();
    let rendered = format!("{config:?}");

    assert!(rendered.contains("<redacted>"));
    assert!(!rendered.contains("file-pass"));
    assert!(!rendered.contains("0123456789abcdef0123456789abcdef"));
    assert!(rendered.contains("4000"));
}

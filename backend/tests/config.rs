//! Integration tests for configuration parsing/validation.
//!
//! Lives in the separate `tests/` folder (integration tests, not inline unit
//! tests), exercising the public API of the `oobleck_backend` library crate.

use std::net::IpAddr;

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

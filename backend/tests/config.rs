//! Integration tests for configuration parsing/validation.
//!
//! Lives in the separate `tests/` folder (integration tests, not inline unit
//! tests), exercising the public API of the `oobleck_backend` library crate.

use std::net::IpAddr;

use oobleck_backend::config::{parse_host, parse_origin, parse_port, Config, ConfigError};

const VALID_TOML: &str = r#"
database_url = "postgres://file-user:file-pass@localhost/file-db"
jwt_secret = "0123456789abcdef0123456789abcdef"
host = "0.0.0.0"
port = 4000
cors_origins = ["https://file.example.com", "HTTPS://FILE2.EXAMPLE.COM:443/"]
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

fn origin_list(config: &Config) -> Vec<String> {
    config
        .cors_origins
        .iter()
        .map(|value| value.to_str().unwrap().to_string())
        .collect()
}

fn origin(raw: &str) -> String {
    parse_origin(raw).unwrap().to_str().unwrap().to_string()
}

#[test]
fn accepts_exact_origin() {
    assert_eq!(origin("http://localhost:5173"), "http://localhost:5173");
}

#[test]
fn normalizes_trailing_slash_and_case() {
    assert_eq!(origin("http://localhost:5173/"), "http://localhost:5173");
    assert_eq!(origin("HTTPS://EXAMPLE.COM:443/"), "https://example.com");
}

#[test]
fn drops_default_ports() {
    assert_eq!(origin("http://example.com:80"), "http://example.com");
    assert_eq!(origin("https://example.com:443"), "https://example.com");
}

#[test]
fn keeps_non_default_ports() {
    assert_eq!(origin("http://localhost:3000"), "http://localhost:3000");
    assert_eq!(
        origin("https://example.com:8443"),
        "https://example.com:8443"
    );
}

#[test]
fn rejects_non_http_schemes() {
    assert!(parse_origin("ftp://example.com").is_err());
    assert!(parse_origin("ws://example.com").is_err());
}

#[test]
fn rejects_missing_scheme() {
    assert!(parse_origin("localhost:5173").is_err());
}

#[test]
fn rejects_paths_queries_and_fragments() {
    assert!(parse_origin("http://localhost:5173/api").is_err());
    assert!(parse_origin("http://localhost:5173/?x=1").is_err());
    assert!(parse_origin("http://localhost:5173/#top").is_err());
}

#[test]
fn rejects_credentials() {
    assert!(parse_origin("http://user:pass@example.com").is_err());
    assert!(parse_origin("http://user@example.com").is_err());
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
fn loads_config_from_env_with_default_cors_origins() {
    let config = Config::from_layers(None, valid_env()).unwrap();

    assert_eq!(
        config.database_url,
        "postgres://env-user:env-pass@localhost/env-db"
    );
    assert_eq!(config.jwt_secret, "fedcba9876543210fedcba9876543210");
    assert_eq!(config.host, IpAddr::from([127, 0, 0, 1]));
    assert_eq!(config.port, 3000);
    assert_eq!(
        origin_list(&config),
        ["http://localhost:5173", "http://127.0.0.1:5173"]
    );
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
    assert_eq!(
        origin_list(&config),
        ["https://file.example.com", "https://file2.example.com"]
    );
}

#[test]
fn env_values_override_toml_file() {
    let config = Config::from_layers(
        Some(VALID_TOML),
        env(&[
            ("PORT", "5000"),
            ("JWT_SECRET", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"),
            (
                "CORS_ORIGINS",
                "https://env.example.com, https://env2.example.com:8443/",
            ),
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
    assert_eq!(
        origin_list(&config),
        ["https://env.example.com", "https://env2.example.com:8443"]
    );
}

#[test]
fn empty_env_cors_origins_overrides_toml_list() {
    let config = Config::from_layers(Some(VALID_TOML), env(&[("CORS_ORIGINS", "")])).unwrap();
    assert!(config.cors_origins.is_empty());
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

    let bad_origin = format!("{base}port = 3000\ncors_origins = [\"localhost:5173\"]\n");
    let err = Config::from_layers(Some(&bad_origin), env(&[])).unwrap_err();
    assert!(matches!(err, ConfigError::InvalidCorsOrigin(_)), "{err:?}");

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

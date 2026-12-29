//! Application configuration loaded and validated from environment variables.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use thiserror::Error;
use tracing_subscriber::EnvFilter;
use url::Url;

const DEFAULT_APP_HOST: &str = "0.0.0.0";
const DEFAULT_APP_PORT: u16 = 8080;
const DEFAULT_RUST_LOG: &str = "info,webhook_engine=debug";
const DEFAULT_DATABASE_MAX_CONNECTIONS: u32 = 10;
const DEFAULT_RETRY_BASE_SECONDS: u64 = 120;
const DEFAULT_ALLOW_PRIVATE_URLS: bool = false;
const DEFAULT_HTTP_CONNECT_TIMEOUT_SECS: u64 = 2;
const DEFAULT_HTTP_TOTAL_TIMEOUT_SECS: u64 = 5;
const DEFAULT_SHUTDOWN_TIMEOUT_SECS: u64 = 15;
const DEFAULT_MAX_EVENT_BODY_BYTES: usize = 262_144;
const DEFAULT_FANOUT_WORKER_PREFETCH: u16 = 16;
const DEFAULT_DELIVERY_WORKER_CONCURRENCY: u16 = 16;

/// Errors returned while loading or validating application configuration.
///
/// Error messages never include raw secret values such as database or broker URLs.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("missing required environment variable: {name}")]
    MissingVar { name: &'static str },

    #[error("invalid value for environment variable {name}: {reason}")]
    InvalidValue {
        name: &'static str,
        reason: &'static str,
    },

    #[error("failed to initialize tracing subscriber")]
    TracingInit,
}

/// Output format for structured application logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogFormat {
    #[default]
    Json,
    Pretty,
}

impl FromStr for LogFormat {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(Self::Json),
            "pretty" | "text" => Ok(Self::Pretty),
            _ => Err(()),
        }
    }
}

/// Validated runtime configuration for the HTTP server and background workers.
#[derive(Clone, PartialEq, Eq)]
pub struct Config {
    pub app_host: String,
    pub app_port: u16,
    pub rust_log: String,
    pub log_format: LogFormat,
    pub database_url: String,
    pub database_max_connections: u32,
    pub rabbitmq_url: String,
    pub retry_base_seconds: u64,
    pub allow_private_urls: bool,
    pub http_connect_timeout_secs: u64,
    pub http_total_timeout_secs: u64,
    pub shutdown_timeout_secs: u64,
    pub max_event_body_bytes: usize,
    pub fanout_worker_prefetch: u16,
    pub delivery_worker_concurrency: u16,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Config")
            .field("app_host", &self.app_host)
            .field("app_port", &self.app_port)
            .field("rust_log", &self.rust_log)
            .field("log_format", &self.log_format)
            .field("database_url", &"[REDACTED]")
            .field("database_max_connections", &self.database_max_connections)
            .field("rabbitmq_url", &"[REDACTED]")
            .field("retry_base_seconds", &self.retry_base_seconds)
            .field("allow_private_urls", &self.allow_private_urls)
            .field("http_connect_timeout_secs", &self.http_connect_timeout_secs)
            .field("http_total_timeout_secs", &self.http_total_timeout_secs)
            .field("shutdown_timeout_secs", &self.shutdown_timeout_secs)
            .field("max_event_body_bytes", &self.max_event_body_bytes)
            .field("fanout_worker_prefetch", &self.fanout_worker_prefetch)
            .field(
                "delivery_worker_concurrency",
                &self.delivery_worker_concurrency,
            )
            .finish()
    }
}

impl Config {
    /// Loads `.env` if present and parses configuration from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        let _ = dotenvy::dotenv();
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Parses and validates configuration using a caller-provided lookup function.
    ///
    /// Keeping lookup injectable allows unit tests to run in parallel without
    /// mutating global process environment variables.
    pub fn from_lookup<F>(lookup: F) -> Result<Self, ConfigError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let app_host = parse_host(lookup("APP_HOST"))?;
        let app_port = parse_positive_u16("APP_PORT", lookup("APP_PORT"), DEFAULT_APP_PORT)?;

        let rust_log = match lookup("RUST_LOG") {
            Some(value) if !value.trim().is_empty() => value.trim().to_owned(),
            _ => DEFAULT_RUST_LOG.to_owned(),
        };
        build_env_filter(&rust_log)?;

        let log_format = match lookup("LOG_FORMAT") {
            Some(value) if !value.trim().is_empty() => {
                value
                    .parse::<LogFormat>()
                    .map_err(|()| ConfigError::InvalidValue {
                        name: "LOG_FORMAT",
                        reason: "must be 'json' or 'pretty'",
                    })?
            }
            _ => LogFormat::default(),
        };

        let database_url = required_url(
            "DATABASE_URL",
            lookup("DATABASE_URL"),
            &["postgres", "postgresql"],
        )?;
        let database_max_connections = parse_positive_u32(
            "DATABASE_MAX_CONNECTIONS",
            lookup("DATABASE_MAX_CONNECTIONS"),
            DEFAULT_DATABASE_MAX_CONNECTIONS,
        )?;

        let rabbitmq_url =
            required_url("RABBITMQ_URL", lookup("RABBITMQ_URL"), &["amqp", "amqps"])?;

        let retry_base_seconds = parse_positive_u64(
            "RETRY_BASE_SECONDS",
            lookup("RETRY_BASE_SECONDS"),
            DEFAULT_RETRY_BASE_SECONDS,
        )?;

        let allow_private_urls = parse_bool(
            "ALLOW_PRIVATE_URLS",
            lookup("ALLOW_PRIVATE_URLS"),
            DEFAULT_ALLOW_PRIVATE_URLS,
        )?;

        let http_connect_timeout_secs = parse_positive_u64(
            "HTTP_CONNECT_TIMEOUT_SECS",
            lookup("HTTP_CONNECT_TIMEOUT_SECS"),
            DEFAULT_HTTP_CONNECT_TIMEOUT_SECS,
        )?;
        let http_total_timeout_secs = parse_positive_u64(
            "HTTP_TOTAL_TIMEOUT_SECS",
            lookup("HTTP_TOTAL_TIMEOUT_SECS"),
            DEFAULT_HTTP_TOTAL_TIMEOUT_SECS,
        )?;
        if http_total_timeout_secs < http_connect_timeout_secs {
            return Err(ConfigError::InvalidValue {
                name: "HTTP_TOTAL_TIMEOUT_SECS",
                reason: "must be greater than or equal to HTTP_CONNECT_TIMEOUT_SECS",
            });
        }

        let shutdown_timeout_secs = parse_positive_u64(
            "SHUTDOWN_TIMEOUT_SECS",
            lookup("SHUTDOWN_TIMEOUT_SECS"),
            DEFAULT_SHUTDOWN_TIMEOUT_SECS,
        )?;
        let max_event_body_bytes = parse_positive_usize(
            "MAX_EVENT_BODY_BYTES",
            lookup("MAX_EVENT_BODY_BYTES"),
            DEFAULT_MAX_EVENT_BODY_BYTES,
        )?;
        let fanout_worker_prefetch = parse_positive_u16(
            "FANOUT_WORKER_PREFETCH",
            lookup("FANOUT_WORKER_PREFETCH"),
            DEFAULT_FANOUT_WORKER_PREFETCH,
        )?;
        let delivery_worker_concurrency = parse_positive_u16(
            "DELIVERY_WORKER_CONCURRENCY",
            lookup("DELIVERY_WORKER_CONCURRENCY"),
            DEFAULT_DELIVERY_WORKER_CONCURRENCY,
        )?;

        Ok(Self {
            app_host,
            app_port,
            rust_log,
            log_format,
            database_url,
            database_max_connections,
            rabbitmq_url,
            retry_base_seconds,
            allow_private_urls,
            http_connect_timeout_secs,
            http_total_timeout_secs,
            shutdown_timeout_secs,
            max_event_body_bytes,
            fanout_worker_prefetch,
            delivery_worker_concurrency,
        })
    }

    /// Returns the socket bind string (`host:port`) for the HTTP server.
    pub fn bind_address(&self) -> String {
        format!("{}:{}", self.app_host, self.app_port)
    }

    /// Returns the outbound HTTP connect timeout as a [`Duration`].
    pub fn http_connect_timeout(&self) -> Duration {
        Duration::from_secs(self.http_connect_timeout_secs)
    }

    /// Returns the outbound HTTP total request timeout as a [`Duration`].
    pub fn http_total_timeout(&self) -> Duration {
        Duration::from_secs(self.http_total_timeout_secs)
    }

    /// Returns the graceful shutdown drain timeout as a [`Duration`].
    pub fn shutdown_timeout(&self) -> Duration {
        Duration::from_secs(self.shutdown_timeout_secs)
    }
}

/// Builds a validated [`EnvFilter`] from a `RUST_LOG` directive string.
pub fn build_env_filter(rust_log: &str) -> Result<EnvFilter, ConfigError> {
    EnvFilter::try_new(rust_log).map_err(|_| ConfigError::InvalidValue {
        name: "RUST_LOG",
        reason: "invalid tracing filter directive",
    })
}

/// Initializes global structured logging using `tracing-subscriber`.
///
/// Defaults to JSON output with flattened event fields and the active span so
/// `request_id`, `event_id`, and `delivery_id` are searchable in log pipelines.
pub fn init_tracing(log_format: LogFormat, rust_log: &str) -> Result<(), ConfigError> {
    let env_filter = build_env_filter(rust_log)?;

    match log_format {
        LogFormat::Json => tracing_subscriber::fmt()
            .with_env_filter(env_filter)
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_span_list(false)
            .try_init()
            .map_err(|_| ConfigError::TracingInit),
        LogFormat::Pretty => tracing_subscriber::fmt()
            .with_env_filter(env_filter)
            .try_init()
            .map_err(|_| ConfigError::TracingInit),
    }
}

fn parse_host(raw: Option<String>) -> Result<String, ConfigError> {
    match raw {
        Some(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
                return Err(ConfigError::InvalidValue {
                    name: "APP_HOST",
                    reason: "must be a non-empty host without whitespace",
                });
            }
            Ok(trimmed.to_owned())
        }
        None => Ok(DEFAULT_APP_HOST.to_owned()),
    }
}

fn required_url(
    name: &'static str,
    raw: Option<String>,
    allowed_schemes: &[&'static str],
) -> Result<String, ConfigError> {
    let value = raw
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or(ConfigError::MissingVar { name })?;

    let parsed = Url::parse(&value).map_err(|_| ConfigError::InvalidValue {
        name,
        reason: "must be a valid URL",
    })?;

    if !allowed_schemes.contains(&parsed.scheme()) {
        return Err(ConfigError::InvalidValue {
            name,
            reason: "unsupported URL scheme",
        });
    }

    if parsed.host_str().is_none() {
        return Err(ConfigError::InvalidValue {
            name,
            reason: "URL must include a host",
        });
    }

    Ok(value)
}

fn parse_bool(name: &'static str, raw: Option<String>, default: bool) -> Result<bool, ConfigError> {
    match raw {
        Some(value) if !value.trim().is_empty() => {
            match value.trim().to_ascii_lowercase().as_str() {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(ConfigError::InvalidValue {
                    name,
                    reason: "must be 'true' or 'false'",
                }),
            }
        }
        _ => Ok(default),
    }
}

fn parse_positive_u16(
    name: &'static str,
    raw: Option<String>,
    default: u16,
) -> Result<u16, ConfigError> {
    parse_positive_num(name, raw, default)
}

fn parse_positive_u32(
    name: &'static str,
    raw: Option<String>,
    default: u32,
) -> Result<u32, ConfigError> {
    parse_positive_num(name, raw, default)
}

fn parse_positive_u64(
    name: &'static str,
    raw: Option<String>,
    default: u64,
) -> Result<u64, ConfigError> {
    parse_positive_num(name, raw, default)
}

fn parse_positive_usize(
    name: &'static str,
    raw: Option<String>,
    default: usize,
) -> Result<usize, ConfigError> {
    parse_positive_num(name, raw, default)
}

fn parse_positive_num<T>(
    name: &'static str,
    raw: Option<String>,
    default: T,
) -> Result<T, ConfigError>
where
    T: FromStr + PartialOrd + Default + Copy,
{
    match raw {
        Some(value) if !value.trim().is_empty() => {
            let parsed = value
                .trim()
                .parse::<T>()
                .map_err(|_| ConfigError::InvalidValue {
                    name,
                    reason: "must be a positive integer",
                })?;
            if parsed <= T::default() {
                return Err(ConfigError::InvalidValue {
                    name,
                    reason: "must be greater than zero",
                });
            }
            Ok(parsed)
        }
        _ => Ok(default),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn base_env() -> HashMap<&'static str, &'static str> {
        HashMap::from([
            (
                "DATABASE_URL",
                "postgres://webhook:super_secret_db_pw@127.0.0.1:5432/webhook_engine",
            ),
            (
                "RABBITMQ_URL",
                "amqp://webhook:super_secret_mq_pw@127.0.0.1:5672/%2F",
            ),
        ])
    }

    fn load_from(map: &HashMap<&'static str, &'static str>) -> Result<Config, ConfigError> {
        Config::from_lookup(|key| map.get(key).map(|v| (*v).to_owned()))
    }

    #[test]
    fn loads_defaults_when_only_required_vars_are_set() {
        let cfg = load_from(&base_env()).expect("valid minimal config");

        assert_eq!(cfg.app_host, "0.0.0.0");
        assert_eq!(cfg.app_port, 8080);
        assert_eq!(cfg.bind_address(), "0.0.0.0:8080");
        assert_eq!(cfg.rust_log, "info,webhook_engine=debug");
        assert_eq!(cfg.log_format, LogFormat::Json);
        assert_eq!(cfg.database_max_connections, 10);
        assert_eq!(cfg.retry_base_seconds, 120);
        assert!(!cfg.allow_private_urls);
        assert_eq!(cfg.http_connect_timeout(), Duration::from_secs(2));
        assert_eq!(cfg.http_total_timeout(), Duration::from_secs(5));
        assert_eq!(cfg.shutdown_timeout(), Duration::from_secs(15));
        assert_eq!(cfg.max_event_body_bytes, 262_144);
        assert_eq!(cfg.fanout_worker_prefetch, 16);
        assert_eq!(cfg.delivery_worker_concurrency, 16);
    }

    #[test]
    fn applies_explicit_overrides() {
        let mut env = base_env();
        env.insert("APP_HOST", "127.0.0.1");
        env.insert("APP_PORT", "9090");
        env.insert("RUST_LOG", "warn");
        env.insert("LOG_FORMAT", "pretty");
        env.insert("DATABASE_MAX_CONNECTIONS", "25");
        env.insert("RETRY_BASE_SECONDS", "1");
        env.insert("ALLOW_PRIVATE_URLS", "true");
        env.insert("HTTP_CONNECT_TIMEOUT_SECS", "3");
        env.insert("HTTP_TOTAL_TIMEOUT_SECS", "10");
        env.insert("SHUTDOWN_TIMEOUT_SECS", "30");
        env.insert("MAX_EVENT_BODY_BYTES", "65536");
        env.insert("FANOUT_WORKER_PREFETCH", "8");
        env.insert("DELIVERY_WORKER_CONCURRENCY", "4");

        let cfg = load_from(&env).expect("valid overridden config");

        assert_eq!(cfg.bind_address(), "127.0.0.1:9090");
        assert_eq!(cfg.rust_log, "warn");
        assert_eq!(cfg.log_format, LogFormat::Pretty);
        assert_eq!(cfg.database_max_connections, 25);
        assert_eq!(cfg.retry_base_seconds, 1);
        assert!(cfg.allow_private_urls);
        assert_eq!(cfg.http_connect_timeout_secs, 3);
        assert_eq!(cfg.http_total_timeout_secs, 10);
        assert_eq!(cfg.shutdown_timeout_secs, 30);
        assert_eq!(cfg.max_event_body_bytes, 65_536);
        assert_eq!(cfg.fanout_worker_prefetch, 8);
        assert_eq!(cfg.delivery_worker_concurrency, 4);
    }

    #[test]
    fn debug_output_redacts_connection_urls() {
        let cfg = load_from(&base_env()).expect("valid config");
        let debug_output = format!("{cfg:?}");

        assert!(debug_output.contains("[REDACTED]"));
        assert!(!debug_output.contains("super_secret_db_pw"));
        assert!(!debug_output.contains("super_secret_mq_pw"));
        assert!(!debug_output.contains("postgres://"));
        assert!(!debug_output.contains("amqp://"));
    }

    #[test]
    fn rejects_missing_required_urls() {
        let mut env = base_env();
        env.remove("DATABASE_URL");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::MissingVar {
                name: "DATABASE_URL"
            })
        );

        let mut env = base_env();
        env.remove("RABBITMQ_URL");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::MissingVar {
                name: "RABBITMQ_URL"
            })
        );
    }

    #[test]
    fn rejects_invalid_url_schemes_without_leaking_credentials() {
        let mut env = base_env();
        env.insert(
            "DATABASE_URL",
            "http://admin:leaked_secret@127.0.0.1:5432/db",
        );
        let err = load_from(&env).expect_err("wrong scheme must fail");
        assert_eq!(
            err,
            ConfigError::InvalidValue {
                name: "DATABASE_URL",
                reason: "unsupported URL scheme",
            }
        );
        assert!(!err.to_string().contains("leaked_secret"));

        let mut env = base_env();
        env.insert("RABBITMQ_URL", "postgres://user:mq_secret@127.0.0.1/vhost");
        let err = load_from(&env).expect_err("wrong broker scheme must fail");
        assert_eq!(
            err,
            ConfigError::InvalidValue {
                name: "RABBITMQ_URL",
                reason: "unsupported URL scheme",
            }
        );
        assert!(!err.to_string().contains("mq_secret"));
    }

    #[test]
    fn rejects_zero_or_invalid_numeric_values() {
        for key in [
            "APP_PORT",
            "DATABASE_MAX_CONNECTIONS",
            "RETRY_BASE_SECONDS",
            "HTTP_CONNECT_TIMEOUT_SECS",
            "HTTP_TOTAL_TIMEOUT_SECS",
            "SHUTDOWN_TIMEOUT_SECS",
            "MAX_EVENT_BODY_BYTES",
            "FANOUT_WORKER_PREFETCH",
            "DELIVERY_WORKER_CONCURRENCY",
        ] {
            let mut env = base_env();
            env.insert(key, "0");
            assert_eq!(
                load_from(&env),
                Err(ConfigError::InvalidValue {
                    name: key,
                    reason: "must be greater than zero",
                })
            );

            env.insert(key, "not_a_number");
            assert_eq!(
                load_from(&env),
                Err(ConfigError::InvalidValue {
                    name: key,
                    reason: "must be a positive integer",
                })
            );
        }
    }

    #[test]
    fn rejects_total_timeout_shorter_than_connect_timeout() {
        let mut env = base_env();
        env.insert("HTTP_CONNECT_TIMEOUT_SECS", "6");
        env.insert("HTTP_TOTAL_TIMEOUT_SECS", "5");

        assert_eq!(
            load_from(&env),
            Err(ConfigError::InvalidValue {
                name: "HTTP_TOTAL_TIMEOUT_SECS",
                reason: "must be greater than or equal to HTTP_CONNECT_TIMEOUT_SECS",
            })
        );
    }

    #[test]
    fn rejects_invalid_log_format_bool_host_and_filter() {
        let mut env = base_env();
        env.insert("LOG_FORMAT", "xml");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::InvalidValue {
                name: "LOG_FORMAT",
                reason: "must be 'json' or 'pretty'",
            })
        );

        let mut env = base_env();
        env.insert("ALLOW_PRIVATE_URLS", "maybe");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::InvalidValue {
                name: "ALLOW_PRIVATE_URLS",
                reason: "must be 'true' or 'false'",
            })
        );

        let mut env = base_env();
        env.insert("APP_HOST", "bad host");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::InvalidValue {
                name: "APP_HOST",
                reason: "must be a non-empty host without whitespace",
            })
        );

        let mut env = base_env();
        env.insert("RUST_LOG", "webhook_engine=[invalid");
        assert_eq!(
            load_from(&env),
            Err(ConfigError::InvalidValue {
                name: "RUST_LOG",
                reason: "invalid tracing filter directive",
            })
        );
    }
}

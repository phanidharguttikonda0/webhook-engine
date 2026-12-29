//! Operator CLI for provisioning a new tenant and printing its raw API key once.
//!
//! Usage:
//! `cargo run --bin seed_tenant -- --name "Acme" --email "ops@acme.com" --phone "+15550100"`

use std::process::ExitCode;

use url::Url;
use webhook_engine::db::pool::create_pool;
use webhook_engine::db::tenants::insert_tenant;
use webhook_engine::domain::api_key::{generate_api_key, hash_api_key};

const USAGE: &str = "Usage: seed_tenant --name <COMPANY> --email <EMAIL> --phone <PHONE>";

#[derive(Debug, PartialEq, Eq)]
struct SeedArgs {
    name: String,
    email: String,
    phone: String,
}

#[derive(Debug, PartialEq, Eq)]
enum ParseOutcome {
    Run(SeedArgs),
    Help,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(ParseOutcome::Run(args)) => args,
        Ok(ParseOutcome::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    let _ = dotenvy::dotenv();
    let database_url = match read_database_url(std::env::var("DATABASE_URL").ok()) {
        Ok(url) => url,
        Err(message) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
    };

    let raw_key = match generate_api_key() {
        Ok(key) => key,
        Err(_) => {
            eprintln!("error: failed to generate API key");
            return ExitCode::FAILURE;
        }
    };
    let api_key_hash = hash_api_key(&raw_key);

    let pool = match create_pool(&database_url, 1).await {
        Ok(pool) => pool,
        Err(_) => {
            eprintln!("error: failed to connect to PostgreSQL");
            return ExitCode::FAILURE;
        }
    };

    let tenant =
        match insert_tenant(&pool, &args.name, &args.email, &args.phone, &api_key_hash).await {
            Ok(row) => row,
            Err(_) => {
                pool.close().await;
                eprintln!("error: failed to insert tenant (ensure migrations have been applied)");
                return ExitCode::FAILURE;
            }
        };

    pool.close().await;

    println!("Tenant created successfully.");
    println!("Tenant ID: {}", tenant.id);
    println!("Name: {}", tenant.name);
    println!("API Key (shown ONCE — store securely, it cannot be retrieved later):");
    println!("{raw_key}");

    ExitCode::SUCCESS
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<ParseOutcome, String> {
    let mut name: Option<String> = None;
    let mut email: Option<String> = None;
    let mut phone: Option<String> = None;

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "--help" || arg == "-h" {
            return Ok(ParseOutcome::Help);
        }

        if let Some(value) = arg.strip_prefix("--name=") {
            set_once(&mut name, "--name", value)?;
        } else if arg == "--name" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --name".to_owned())?;
            set_once(&mut name, "--name", &value)?;
        } else if let Some(value) = arg.strip_prefix("--email=") {
            set_once(&mut email, "--email", value)?;
        } else if arg == "--email" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --email".to_owned())?;
            set_once(&mut email, "--email", &value)?;
        } else if let Some(value) = arg.strip_prefix("--phone=") {
            set_once(&mut phone, "--phone", value)?;
        } else if arg == "--phone" {
            let value = iter
                .next()
                .ok_or_else(|| "missing value for --phone".to_owned())?;
            set_once(&mut phone, "--phone", &value)?;
        } else {
            return Err(format!("unknown argument: {arg}"));
        }
    }

    let name = name.ok_or_else(|| "missing required argument --name".to_owned())?;
    let email = email.ok_or_else(|| "missing required argument --email".to_owned())?;
    let phone = phone.ok_or_else(|| "missing required argument --phone".to_owned())?;

    if !is_valid_email(&email) {
        return Err("invalid --email format".to_owned());
    }
    if !is_valid_phone(&phone) {
        return Err("invalid --phone format".to_owned());
    }

    Ok(ParseOutcome::Run(SeedArgs { name, email, phone }))
}

fn set_once(slot: &mut Option<String>, flag: &str, raw_value: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("duplicate argument {flag}"));
    }
    let trimmed = raw_value.trim();
    if trimmed.is_empty() {
        return Err(format!("{flag} cannot be empty"));
    }
    *slot = Some(trimmed.to_owned());
    Ok(())
}

fn is_valid_email(value: &str) -> bool {
    if value.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty() && !domain.is_empty() && !domain.contains('@') && domain.contains('.')
}

fn is_valid_phone(value: &str) -> bool {
    let digit_count = value.bytes().filter(|b| b.is_ascii_digit()).count();
    let allowed_chars = value
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'(' | b')' | b' '));
    allowed_chars && digit_count >= 7
}

fn read_database_url(raw: Option<String>) -> Result<String, &'static str> {
    let value = raw
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .ok_or("missing required environment variable: DATABASE_URL")?;

    let parsed = Url::parse(&value).map_err(|_| "DATABASE_URL must be a valid URL")?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err("DATABASE_URL must use postgres:// or postgresql:// scheme");
    }
    if parsed.host_str().is_none() {
        return Err("DATABASE_URL must include a host");
    }

    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_valid_space_and_equals_flags() {
        let parsed = parse_args(args(&[
            "--name",
            "Acme Corp",
            "--email=ops@acme.com",
            "--phone",
            "+1 555-0100",
        ]))
        .expect("valid args");

        assert_eq!(
            parsed,
            ParseOutcome::Run(SeedArgs {
                name: "Acme Corp".to_owned(),
                email: "ops@acme.com".to_owned(),
                phone: "+1 555-0100".to_owned(),
            })
        );
    }

    #[test]
    fn returns_help_outcome() {
        assert_eq!(parse_args(args(&["--help"])), Ok(ParseOutcome::Help));
        assert_eq!(parse_args(args(&["-h"])), Ok(ParseOutcome::Help));
    }

    #[test]
    fn rejects_missing_duplicate_unknown_and_invalid_values() {
        assert!(parse_args(args(&["--name", "Acme", "--email", "a@b.co"])).is_err());
        assert!(
            parse_args(args(&[
                "--name",
                "Acme",
                "--name",
                "Other",
                "--email",
                "a@b.co",
                "--phone",
                "+15550100",
            ]))
            .is_err()
        );
        assert!(parse_args(args(&["--unknown", "value"])).is_err());
        assert!(
            parse_args(args(&[
                "--name",
                "Acme",
                "--email",
                "not-an-email",
                "--phone",
                "+15550100",
            ]))
            .is_err()
        );
        assert!(
            parse_args(args(&[
                "--name",
                "Acme",
                "--email",
                "ops@acme.com",
                "--phone",
                "123",
            ]))
            .is_err()
        );
        assert!(
            parse_args(args(&[
                "--name",
                "   ",
                "--email",
                "ops@acme.com",
                "--phone",
                "+15550100",
            ]))
            .is_err()
        );
    }

    #[test]
    fn validates_database_url_without_leaking_credentials() {
        assert!(read_database_url(None).is_err());

        let err = read_database_url(Some(
            "http://admin:super_secret@127.0.0.1:5432/db".to_owned(),
        ))
        .expect_err("wrong scheme must fail");
        assert!(!err.contains("super_secret"));

        let ok = read_database_url(Some("postgres://user:pass@127.0.0.1:5432/db".to_owned()));
        assert!(ok.is_ok());
    }
}

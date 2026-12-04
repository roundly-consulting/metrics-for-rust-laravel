//! Shared test helpers: the host model, the test app and the golden fixtures.

#![allow(dead_code, missing_docs, clippy::missing_panics_doc)]

use laravel::db::{self, Driver};
use laravel::foundation::ApplicationBuilder;
use laravel::model::model;
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use laravel::time::Timestamp;
use laravel::time::civil::DateTime;
use metrics_for_rust_laravel::MetricsServiceProvider;
use serde_json::Value;

pub const DIR: &str = env!("CARGO_MANIFEST_DIR");

laravel::db::migrations!(fn host_migrations = "tests/migrations");

/// The host model the metrics read.
#[model(table = "users")]
pub struct User {
    pub id: i64,
    pub balance: Decimal,
    pub r#type: String,
    pub plan: Option<String>,
    pub created_at: Option<Timestamp>,
    pub updated_at: Option<Timestamp>,
}

/// A test application with `provider` and a fresh database: in-memory SQLite, unless the
/// process names one (`DB_CONNECTION` + `DATABASE_URL`, as the PostgreSQL CI leg does).
pub fn configure_with(provider: MetricsServiceProvider) -> ApplicationBuilder {
    let builder = testing_for_rust_laravel::app::configure(DIR, provider).with_envs([("CACHE_STORE", "memory")]);
    let builder = if std::env::var_os("DB_CONNECTION").is_some() {
        builder
    } else {
        builder.with_envs([("DB_CONNECTION", "sqlite"), ("DATABASE_URL", "sqlite::memory:")])
    };
    builder.with_migrations(host_migrations()).refresh_database()
}

pub fn configure() -> ApplicationBuilder {
    configure_with(MetricsServiceProvider::new())
}

pub fn create() -> Application {
    configure().create()
}

/// Whether the test database is SQLite (the default) rather than a CI leg's engine.
pub fn on_sqlite() -> bool {
    db::default_connection().is_ok_and(|connection| connection.driver() == Driver::Sqlite)
}

/// A golden contract fixture.
pub fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}.json"))
}

/// `YYYY-MM-DD HH:MM:SS` in UTC.
pub fn utc(text: &str) -> Timestamp {
    match text
        .replace(' ', "T")
        .parse::<DateTime>()
        .and_then(|datetime| datetime.to_zoned_datetime(laravel::time::tz::TimeZone::UTC))
    {
        Ok(zoned) => zoned.timestamp(),
        Err(error) => panic!("bad time {text}: {error}"),
    }
}

/// The PHP tests' clock: 2023-03-10 10:00:00 UTC.
pub fn now() -> Timestamp {
    utc("2023-03-10 10:00:00")
}

/// A user row.
pub async fn user(balance: &str, kind: &str, plan: Option<&str>, created_at: &str) {
    user_at(balance, kind, plan, utc(created_at)).await;
}

/// A user row created at `at`.
pub async fn user_at(balance: &str, kind: &str, plan: Option<&str>, at: Timestamp) {
    db::table("users")
        .insert(db::values! {
            "balance": balance.parse::<Decimal>().expect("decimal"),
            "type": kind,
            "plan": plan.map(str::to_owned),
            "created_at": at,
            "updated_at": at,
        })
        .await
        .expect("insert user");
}

/// Every number as a float, so `15` and `15.0` compare equal.
pub fn normalized(value: &Value) -> Value {
    match value {
        Value::Number(number) => number.as_f64().map_or(Value::Null, Value::from),
        Value::Array(items) => Value::Array(items.iter().map(normalized).collect()),
        Value::Object(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), normalized(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

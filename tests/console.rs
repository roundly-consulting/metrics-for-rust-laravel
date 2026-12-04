//! The `metrics:*` commands and the startup checks.

#![allow(missing_docs)]

mod common;

use laravel::testing::prelude::*;
use metrics_for_rust_laravel::{MetricsConfig, MetricsServiceProvider, Period, Unit, ValueMetric};

use common::{User, configure, configure_with, now, user_at};

fn registered() -> Application {
    configure_with(MetricsServiceProvider::new().metric(
        "registered_users",
        ValueMetric::new().count(User::query()).name("Users ✓"),
    ))
    .create()
}

#[laravel::test(app = registered)]
async fn list_shows_every_registered_metric(app: Application) -> laravel::Result<()> {
    app.command("metrics:list")
        .await
        .assert_successful()
        .assert_output_contains("registered_users")
        .assert_output_contains("value")
        .assert_output_missing("ValueMetric");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn list_warns_when_nothing_is_registered(app: Application) -> laravel::Result<()> {
    app.command("metrics:list")
        .await
        .assert_successful()
        .assert_error_output_contains("No metrics are registered.");
    Ok(())
}

#[laravel::test(app = registered)]
async fn show_prints_the_envelope_for_a_range(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    user_at("1", "user", None, now()).await;
    app.command("metrics:show registered_users --range TODAY")
        .await
        .assert_successful()
        .assert_output_contains("\"current\": \"TODAY\"")
        .assert_output_contains("\"value\": 1")
        .assert_output_contains("\"name\": \"Users ✓\"")
        .assert_output_contains("\n    \"description\": \"\"");
    app.command("metrics:show registered_users")
        .await
        .assert_successful()
        .assert_output_contains("\"current\": \"ALL\"");
    app.command("metrics:show registered_users --range NEVER")
        .await
        .assert_failed();
    Ok(())
}

#[laravel::test(app = common::create)]
async fn show_fails_for_an_unknown_key(app: Application) -> laravel::Result<()> {
    app.command("metrics:show missing")
        .await
        .assert_failed()
        .assert_error_output_contains("No metric is registered under the [missing] key.");
    Ok(())
}

fn tuned() -> Application {
    configure()
        .with_envs([
            ("METRICS_TIMEZONE", " Europe/Bratislava "),
            ("METRICS_CACHE_STORE", " "),
            ("METRICS_CACHE_TTL", "60"),
        ])
        .create()
}

// The test macro needs an async fn.
#[allow(clippy::unused_async)]
#[laravel::test(app = tuned)]
async fn the_settings_read_the_environment(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let config = MetricsConfig::current();
    assert_eq!(config.timezone(), Some("Europe/Bratislava"));
    assert_eq!(config.cache_store(), None);
    assert_eq!(config.cache_ttl.get(), 60);
    assert_eq!(config.cache_prefix(), "metrics");
    assert_eq!(config.other_label(), "Other");
    assert_eq!(config.default_range, Period::All);
    assert_eq!(config.default_unit, Unit::Day);
    assert_eq!(config.precision, 0);
    Ok(())
}

#[test]
fn outside_an_application_the_defaults_apply() {
    let config = MetricsConfig::current();
    assert!(!config.cache_enabled);
    assert_eq!(config.timezone(), None);
    assert_eq!(config.cache_ttl.get(), 300);
}

#[tokio::test]
async fn an_unknown_timezone_stops_the_boot() {
    let app = configure().with_envs([("METRICS_TIMEZONE", "Mars/Olympus")]).create();
    let message = app.boot().await.expect_err("booted").to_string();
    assert!(
        message.contains("Configuration value [metrics.timezone] must be a timezone name, [Mars/Olympus] given."),
        "{message}"
    );
}

#[test]
#[should_panic(expected = "METRICS_CACHE_TTL")]
fn an_out_of_range_ttl_stops_the_app() {
    let _ = configure().with_envs([("METRICS_CACHE_TTL", "0")]).create();
}

#[test]
#[should_panic(expected = "METRICS_CACHE_ENABLED")]
fn a_cache_switch_typo_stops_the_app() {
    let _ = configure().with_envs([("METRICS_CACHE_ENABLED", "disabled")]).create();
}

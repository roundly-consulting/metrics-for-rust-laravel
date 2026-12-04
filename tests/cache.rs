//! The result cache: per-metric and configured caching, keys, generations and invalidation.

#![allow(missing_docs, clippy::float_cmp)]

mod common;

use std::time::Duration;

use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use metrics_for_rust_laravel::{
    MetricsServiceProvider, PartitionMetric, Period, RoundingMode, TrendMetric, ValueMetric, metrics,
};

use common::{User, configure, configure_with, now, user_at};

fn cached() -> Application {
    configure().with_envs([("METRICS_CACHE_ENABLED", "true")]).create()
}

fn cached_with_registry() -> Application {
    configure_with(
        MetricsServiceProvider::new()
            .metric("users", ValueMetric::new().count(User::query()))
            .metric(
                "admins",
                ValueMetric::new().count(User::query().filter(User::r#type.eq("admin"))),
            ),
    )
    .with_envs([("METRICS_CACHE_ENABLED", "true")])
    .create()
}

fn uncached() -> Application {
    configure().create()
}

fn kiritimati() -> Application {
    configure()
        .with_envs([
            ("METRICS_CACHE_ENABLED", "true"),
            ("METRICS_TIMEZONE", "Pacific/Kiritimati"),
        ])
        .create()
}

async fn one(kind: &str) {
    user_at("1", kind, None, laravel::now().timestamp()).await;
}

fn today() -> ValueMetric {
    ValueMetric::new().count(User::query()).range(Period::Today)
}

#[laravel::test(app = uncached)]
async fn nothing_is_cached_by_default(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    assert_eq!(today().result().await?.value(), 1.0);
    one("user").await;
    assert_eq!(today().result().await?.value(), 2.0);
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_result_is_cached_for_the_configured_ttl(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    assert_eq!(today().result().await?.value(), 1.0);
    one("user").await;
    assert_eq!(today().result().await?.value(), 1.0);

    app.travel_to(now() + 400.seconds());
    assert_eq!(today().result().await?.value(), 2.0);
    Ok(())
}

#[laravel::test(app = cached)]
async fn each_range_and_option_has_its_own_entry(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    user_at("1", "user", None, now() - 72.hours()).await;
    assert_eq!(today().result().await?.value(), 1.0);
    assert_eq!(today().range(Period::MonthToDate).result().await?.value(), 2.0);

    let sum = || ValueMetric::new().sum(User::query(), "balance");
    user_at("0.4567", "admin", None, now()).await;
    assert_eq!(
        sum()
            .precision(0, RoundingMode::HalfAwayFromZero)
            .result()
            .await?
            .value(),
        2.0
    );
    assert_eq!(
        sum()
            .precision(3, RoundingMode::HalfAwayFromZero)
            .result()
            .await?
            .value(),
        2.457
    );
    assert_eq!(
        sum().precision(2, RoundingMode::TowardsZero).result().await?.value(),
        2.45
    );
    assert_eq!(
        sum()
            .precision(2, RoundingMode::HalfAwayFromZero)
            .result()
            .await?
            .value(),
        2.46
    );
    Ok(())
}

#[laravel::test(app = cached)]
async fn different_queries_and_aggregates_never_share_an_entry(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for (balance, kind) in [("10", "admin"), ("20", "user"), ("30", "user")] {
        user_at(balance, kind, None, now()).await;
    }
    let admins = || User::query().filter(User::r#type.eq("admin"));
    assert_eq!(ValueMetric::new().count(admins()).result().await?.value(), 1.0);
    assert_eq!(ValueMetric::new().count(User::query()).result().await?.value(), 3.0);
    assert_eq!(
        ValueMetric::new().sum(User::query(), "balance").result().await?.value(),
        60.0
    );

    let trend = |query| TrendMetric::new().count(query).range(Period::Days7);
    assert_eq!(trend(admins()).result().await?.values().iter().sum::<f64>(), 1.0);
    assert_eq!(trend(User::query()).result().await?.values().iter().sum::<f64>(), 3.0);

    let partition = |query| PartitionMetric::new().count(query, "type");
    assert_eq!(partition(admins()).result().await?.keys(), ["admin"]);
    assert_eq!(partition(User::query()).result().await?.keys(), ["user", "admin"]);
    Ok(())
}

#[laravel::test(app = cached)]
async fn labels_are_resolved_on_every_read(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    one("admin").await;
    let partition = || PartitionMetric::new().count(User::query(), "type");
    let first = partition().label_using(|_| "Slovakia".to_owned()).result().await?;
    let second = partition().label_using(|_| "Slovensko".to_owned()).result().await?;
    assert_eq!(first.labels(), ["Slovakia", "Slovakia"]);
    assert_eq!(second.labels(), ["Slovensko", "Slovensko"]);
    Ok(())
}

#[laravel::test(app = uncached)]
async fn dont_cache_and_explicit_caching_override_the_config(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    assert_eq!(today().cache().result().await?.value(), 1.0);
    one("user").await;
    assert_eq!(today().cache().result().await?.value(), 1.0);
    assert_eq!(today().dont_cache().result().await?.value(), 2.0);

    let keyed = || today().cache_key("users:today").cache_for(Duration::from_secs(120));
    assert_eq!(keyed().result().await?.value(), 2.0);
    one("user").await;
    assert_eq!(keyed().result().await?.value(), 2.0);
    assert!(
        laravel::cache::manager()
            .default_store()?
            .get::<serde_json::Value>("users:today")
            .await?
            .is_some()
    );
    Ok(())
}

#[laravel::test(app = uncached)]
async fn caching_until_a_moment_stops_at_that_moment(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let until = now() + 1.hour();
    let metric = || today().range(Period::All).cache_for(until);
    one("user").await;
    app.travel_to(now() + 30.minutes());
    assert_eq!(metric().result().await?.value(), 1.0);
    one("user").await;
    app.travel_to(now() + 45.minutes());
    assert_eq!(metric().result().await?.value(), 1.0);
    app.travel_to(now() + 65.minutes());
    assert_eq!(metric().result().await?.value(), 2.0);

    // Already past: nothing is stored.
    one("user").await;
    assert_eq!(metric().result().await?.value(), 3.0);
    one("user").await;
    assert_eq!(metric().result().await?.value(), 4.0);
    Ok(())
}

#[laravel::test(app = kiritimati)]
async fn the_configured_timezone_moves_the_range(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for _ in 0..3 {
        one("user").await;
    }
    user_at("1", "user", None, common::utc("2023-03-11 05:00:00")).await;
    // Kiritimati's today runs from 10:00 UTC on the 10th to 09:59:59 UTC on the 11th.
    assert_eq!(today().result().await?.value(), 4.0);
    assert_eq!(today().timezone("UTC").result().await?.value(), 3.0);
    Ok(())
}

#[laravel::test(app = cached_with_registry)]
async fn forgetting_a_key_recalculates_only_that_key(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("admin").await;
    let api = metrics().await?;
    let value = |key: &'static str| {
        let api = api.clone();
        async move { api.get(key)?.value_result().await.map(|result| result.value()) }
    };
    assert_eq!(value("users").await?, 1.0);
    assert_eq!(value("admins").await?, 1.0);
    one("admin").await;
    assert_eq!(value("users").await?, 1.0);

    api.forget("users").await?;
    assert_eq!(value("users").await?, 2.0);
    assert_eq!(value("admins").await?, 1.0);

    api.flush_cache().await?;
    assert_eq!(value("admins").await?, 2.0);

    assert!(api.forget("missing").await.is_err());
    Ok(())
}

#[laravel::test(app = cached)]
async fn forgetting_an_ad_hoc_metric_forgets_its_kind(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    one("user").await;
    let metric = || ValueMetric::new().count(User::query());
    assert_eq!(metric().result().await?.value(), 1.0);
    one("user").await;
    assert_eq!(metric().result().await?.value(), 1.0);
    metrics().await?.forget_metric(&metric().into()).await?;
    assert_eq!(metric().result().await?.value(), 2.0);
    Ok(())
}

//! The API: registry, manager, dashboard, fake, events and errors.

#![allow(missing_docs, clippy::float_cmp)]

mod common;

use std::sync::Arc;

use laravel::event;
use laravel::testing::prelude::*;
use metrics_for_rust_laravel::{
    Metric, MetricCalculated, MetricResult, MetricsApi, MetricsError, MetricsFake, MetricsServiceProvider,
    PartitionMetric, Period, ProgressMetric, Registration, TrendMetric, TrendResult, ValueMetric, ValueResult, metrics,
};
use serde_json::json;

use common::{User, configure, configure_with, now, user_at};

fn registered() -> Application {
    configure_with(
        MetricsServiceProvider::new()
            .metric("users", ValueMetric::new().count(User::query()).name("Users"))
            .metric(
                "balance",
                Registration::factory(|| ValueMetric::new().sum(User::query(), "balance")),
            ),
    )
    .create()
}

fn cached() -> Application {
    configure().with_envs([("METRICS_CACHE_ENABLED", "true")]).create()
}

async fn seed() {
    for (balance, kind) in [("10", "admin"), ("20", "user"), ("30", "user")] {
        user_at(balance, kind, None, now()).await;
    }
}

#[laravel::test(app = registered)]
async fn metrics_are_registered_and_resolved_by_key(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    seed().await;
    let api = metrics().await?;
    assert!(api.has("users"));
    assert!(!api.has("missing"));
    assert_eq!(api.keys(), ["users", "balance"]);
    assert_eq!(api.get("users")?.key(), Some("users"));
    assert_eq!(api.get("users")?.kind(), "value");
    assert_eq!(api.get("balance")?.value_result().await?.value(), 60.0);

    let all = api.all()?;
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].0, "users");

    api.register(
        "closure",
        Registration::factory(|| TrendMetric::new().count(User::query())),
    );
    assert_eq!(api.get("closure")?.kind(), "trend");
    api.unregister("closure");
    api.unregister("never-registered");
    assert!(!api.has("closure"));

    let error = api.get("missing").expect_err("unknown");
    assert!(matches!(error, MetricsError::UnknownMetric(ref key) if key == "missing"));
    assert_eq!(error.to_string(), "No metric is registered under the `missing` key.");
    Ok(())
}

#[laravel::test(app = registered)]
async fn every_get_hands_out_a_fresh_copy(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let api = metrics().await?;
    let changed = api.get("users")?.range(Period::Today).timezone("Europe/Bratislava");
    assert_eq!(changed.current_range(), Period::Today);
    assert_eq!(api.get("users")?.current_range(), Period::All);

    let envelope = api.dashboard(&["users"]).range(Period::Today).to_envelope().await?;
    assert_eq!(
        envelope
            .get("users")
            .map(|users| users.as_value()["range"]["current"].clone()),
        Some(json!("TODAY"))
    );
    assert_eq!(api.get("users")?.current_range(), Period::All);
    Ok(())
}

#[laravel::test(app = registered)]
async fn a_dashboard_resolves_many_metrics_with_one_range(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    seed().await;
    user_at("5", "user", None, now() - laravel::time::ToSpan::hours(72)).await;
    let api = metrics().await?;

    let dashboard = api.dashboard(&["users", "balance"]).range(Period::Today);
    assert_eq!(dashboard.keys(), ["users", "balance"]);
    let envelope = dashboard.to_envelope().await?;
    assert_eq!(envelope.len(), 2);
    assert!(!envelope.is_empty());
    assert_eq!(envelope.keys().collect::<Vec<_>>(), ["users", "balance"]);
    let written: serde_json::Value = serde_json::to_value(&envelope)?;
    assert_eq!(written["users"]["result"]["value"], json!(3));
    assert_eq!(written["balance"]["result"]["value"], json!(60));
    assert_eq!(written["users"]["name"], json!("Users"));

    let custom = api
        .dashboard(&["users"])
        .custom_range("2023-03-07", "2023-03-07")
        .to_envelope()
        .await?;
    assert_eq!(
        custom.get("users").map(|users| users.result()["value"].clone()),
        Some(json!(1.0))
    );

    // Kiritimati (+14) starts the 11th at 10:00 UTC on the 10th: yesterday's UTC row drops out.
    let zoned = api
        .dashboard(&["users"])
        .range(Period::Days7)
        .timezone("Pacific/Kiritimati")
        .to_envelope()
        .await?;
    assert_eq!(
        zoned.get("users").map(|users| users.result()["value"].clone()),
        Some(json!(4.0))
    );
    let zoned = api
        .dashboard(&["users"])
        .range(Period::Yesterday)
        .timezone("Pacific/Kiritimati")
        .to_envelope()
        .await?;
    assert_eq!(
        zoned.get("users").map(|users| users.result()["value"].clone()),
        Some(json!(0.0))
    );

    assert!(api.dashboard(&["missing"]).to_envelope().await.is_err());
    Ok(())
}

#[laravel::test(app = registered)]
async fn every_builder_answers_its_typed_result(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    seed().await;
    let api = metrics().await?;
    assert_eq!(api.value().sum(User::query(), "balance").result().await?.value(), 60.0);
    assert_eq!(
        api.trend()
            .count(User::query())
            .range(Period::Days7)
            .result()
            .await?
            .values()
            .iter()
            .sum::<f64>(),
        3.0
    );
    let progress = api.progress().count(User::query()).target(6.0).result().await?;
    assert_eq!(
        (progress.progress(), progress.target(), progress.avoid()),
        (50.0, 6.0, false)
    );
    assert_eq!(
        api.partition().count(User::query(), "type").result().await?.values(),
        [2.0, 1.0]
    );

    let erased: Metric = api.partition().count(User::query(), "type").into();
    assert_eq!(erased.partition_result().await?.keys(), ["user", "admin"]);
    assert!(erased.value_result().await.is_err());
    let erased: Metric = api.progress().count(User::query()).into();
    assert_eq!(erased.progress_result().await?.value(), 3.0);
    let erased: Metric = api.trend().count(User::query()).into();
    assert_eq!(erased.trend_result().await?.values().len(), 1);
    assert!(erased.partition_result().await.is_err());
    Ok(())
}

#[laravel::test(app = registered)]
async fn a_metric_without_a_query_is_incomplete(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let error = ValueMetric::new().result().await.expect_err("incomplete");
    assert!(matches!(error, MetricsError::IncompleteMetric));
    assert!(TrendMetric::new().result().await.is_err());
    assert!(ProgressMetric::new().result().await.is_err());
    assert!(PartitionMetric::new().result().await.is_err());
    Ok(())
}

#[laravel::test(app = registered)]
async fn a_custom_metric_calculates_through_its_closure(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let metric = Metric::custom(|scope| async move {
        let (start, _) = scope.range.current()?;
        Ok(ValueResult::new(f64::from(start.day())).into())
    })
    .range(Period::Today)
    .name("Day");
    assert_eq!(metric.kind(), "custom");
    assert_eq!(metric.display_name(), "Day");
    assert_eq!(metric.value_result().await?.value(), 10.0);
    assert_eq!(
        Metric::custom(|_| async { Ok(TrendResult::default().into()) }).display_name(),
        "Metric"
    );

    let mistyped = Metric::custom(|_| async { Ok(MetricResult::Trend(TrendResult::default())) });
    let error = mistyped.value_result().await.expect_err("mistyped");
    assert_eq!(
        error.to_string(),
        "Metric [Metric] must calculate a [value], but calculated a [trend]."
    );
    Ok(())
}

#[laravel::test(app = registered)]
async fn an_event_reports_every_calculation(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let events = event::fake().only::<MetricCalculated>();
    metrics()
        .await?
        .get("users")?
        .range(Period::Today)
        .to_envelope()
        .await?;
    events.assert_dispatched_where::<MetricCalculated>(|event| {
        event.key.as_deref() == Some("users") && event.range == "TODAY" && !event.from_cache && event.duration_ms >= 0.0
    });

    ValueMetric::new().count(User::query()).result().await?;
    events.assert_dispatched_where::<MetricCalculated>(|event| event.key.is_none());
    Ok(())
}

#[laravel::test(app = cached)]
async fn a_cache_hit_restores_the_typed_result(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    seed().await;
    let metrics: Vec<Metric> = vec![
        ValueMetric::new()
            .count(User::query())
            .range(Period::Days7)
            .with_change_against_previous_period()
            .into(),
        TrendMetric::new()
            .count(User::query())
            .range(Period::Days7)
            .group_by("type")
            .into(),
        ProgressMetric::new()
            .count(User::query())
            .target(4.0)
            .range(Period::Days7)
            .into(),
        PartitionMetric::new()
            .count(User::query(), "type")
            .label_using(str::to_uppercase)
            .into(),
    ];
    for metric in metrics {
        let fresh = metric.result().await?;
        let events = event::fake().only::<MetricCalculated>();
        let cached = metric.result().await?;
        assert_eq!(cached, fresh);
        events.assert_dispatched_where::<MetricCalculated>(|event| event.from_cache);
    }

    // An entry that isn't a cached result is recalculated and replaced.
    let store = laravel::cache::manager().default_store()?;
    store
        .put(
            "users:legacy",
            json!({"value": 99.0}),
            std::time::Duration::from_secs(300),
        )
        .await?;
    let legacy = ValueMetric::new().count(User::query()).cache_key("users:legacy");
    assert_eq!(legacy.result().await?.value(), 3.0);
    let stored = store.get::<serde_json::Value>("users:legacy").await?.expect("stored");
    assert_eq!(stored["result"]["type"], json!("value"));
    Ok(())
}

fn faked() -> Application {
    configure_with(MetricsServiceProvider::new().metric(
        "signups",
        Registration::factory(|| {
            ValueMetric::new()
                .count(User::query())
                .name("Sign-ups")
                .description("New accounts")
                .prefix("#")
                .suffix(" users")
                .format_using(|value| format!("{value:.1}"))
        }),
    ))
    .create()
}

fn swap(app: &Application, fake: MetricsFake) -> MetricsFake {
    app.swap_as(Arc::new(fake.clone()) as Arc<dyn MetricsApi>);
    fake
}

#[laravel::test(app = faked)]
async fn the_fake_answers_canned_results_dressed_as_the_registered_metric(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let registry = metrics().await?.registry();
    let fake = swap(&app, MetricsFake::keeping(registry).with("signups", 42));
    fake.assert_nothing_resolved();
    fake.assert_not_resolved("signups");

    let api = metrics().await?;
    let envelope = api.get("signups")?.to_envelope().await?;
    let written = envelope.as_value();
    assert_eq!(written["name"], json!("Sign-ups"));
    assert_eq!(written["description"], json!("New accounts"));
    assert_eq!(written["prefix"], json!("#"));
    assert_eq!(written["suffix"], json!(" users"));
    assert_eq!(written["result"]["formatted"], json!("42.0"));
    let dashboard = api.dashboard(&["signups"]).to_envelope().await?;
    assert_eq!(
        dashboard
            .get("signups")
            .map(|signups| signups.as_value()["name"].clone()),
        Some(json!("Sign-ups"))
    );

    fake.assert_resolved("signups", None);
    fake.assert_resolved_times("signups", 2);
    assert_eq!(fake.resolved("signups"), 2);
    Ok(())
}

fn faked_with_a_range() -> Application {
    configure_with(MetricsServiceProvider::new().metric(
        "signups",
        Registration::factory(|| {
            ValueMetric::new()
                .count(User::query())
                .range(Period::Days30)
                .timezone("Europe/Bratislava")
        }),
    ))
    .create()
}

#[laravel::test(app = faked_with_a_range)]
async fn the_fake_stands_in_with_the_registered_range(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let real = metrics().await?.get("signups")?.to_envelope().await?;
    let registry = metrics().await?.registry();
    swap(&app, MetricsFake::keeping(registry).with("signups", 42));
    let faked = metrics().await?.get("signups")?.to_envelope().await?;
    assert_eq!(faked.as_value()["range"], real.as_value()["range"]);
    assert_eq!(faked.as_value()["range"]["current"], json!("30"));
    Ok(())
}

#[laravel::test(app = faked)]
async fn the_fake_accepts_every_canned_shape(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    seed().await;
    let fake = swap(
        &app,
        MetricsFake::new()
            .with("array", json!({"value": 5.0, "extra": true}))
            .with("result", ValueResult::new(7.0))
            .with("float", 1.5)
            .with("string", json!("hello"))
            .with("metric", ValueMetric::new().count(User::query()))
            .with("trend", TrendResult::default())
            .with("canned", MetricResult::from(ValueResult::new(2.0))),
    );
    let api = metrics().await?;
    assert_eq!(
        api.get("array")?.to_envelope().await?.result(),
        &json!({"value": 5.0, "extra": true})
    );
    assert_eq!(api.get("result")?.value_result().await?.value(), 7.0);
    assert_eq!(api.get("float")?.value_result().await?.value(), 1.5);
    assert_eq!(
        api.get("string")?.to_envelope().await?.result(),
        &json!({"value": "hello"})
    );
    assert_eq!(api.get("metric")?.kind(), "value");
    assert_eq!(api.get("metric")?.value_result().await?.value(), 3.0);
    assert_eq!(
        api.get("array")?.to_envelope().await?.as_value()["name"],
        json!("Fake Metric")
    );
    assert!(api.has("array"));
    assert_eq!(api.keys().len(), 7);
    assert_eq!(api.all()?.len(), 7);

    // A canned metric is never cached and is copied on every get.
    user_at("1", "user", None, now()).await;
    assert_eq!(api.get("metric")?.cache().value_result().await?.value(), 4.0);
    assert_eq!(api.get("array")?.range(Period::Today).current_range(), Period::Today);
    assert_eq!(api.get("array")?.current_range(), Period::All);

    api.unregister("array");
    assert!(!api.has("array"));
    fake.assert_resolved("metric", Some(4));
    Ok(())
}

#[laravel::test(app = faked)]
async fn the_fake_keeps_and_registers_real_metrics(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let registry = metrics().await?.registry();
    let fake = swap(&app, MetricsFake::keeping(registry).with("revenue", 5000));
    let api = metrics().await?;
    api.register(
        "real",
        Registration::factory(|| ValueMetric::new().count(User::query())),
    );
    assert_eq!(api.get("real")?.kind(), "value");
    assert_eq!(api.keys(), ["signups", "real", "revenue"]);
    assert_eq!(api.get("revenue")?.value_result().await?.value(), 5000.0);
    assert_eq!(api.get("revenue")?.key(), Some("revenue"));
    fake.assert_resolved("real", Some(1));
    Ok(())
}

#[laravel::test(app = faked)]
async fn the_fake_records_cache_invalidation(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let fake = swap(&app, MetricsFake::new().with("users", 1));
    fake.assert_nothing_forgotten();
    fake.assert_cache_not_flushed();

    let api = metrics().await?;
    api.forget("users").await?;
    api.forget_metric(&ValueMetric::new().into()).await?;
    api.flush_cache().await?;
    assert!(matches!(
        api.forget("missing").await,
        Err(MetricsError::UnknownMetric(_))
    ));

    fake.assert_forgotten("users");
    fake.assert_forgotten("value");
    fake.assert_not_forgotten("other");
    fake.assert_cache_flushed();
    let calculated = api.calculate(&api.get("users")?).await?;
    assert_eq!(calculated, MetricResult::from(ValueResult::new(1.0)));
    Ok(())
}

#[laravel::test(app = faked)]
async fn a_canned_value_stands_alone_when_the_registered_metric_is_missing(app: Application) -> laravel::Result<()> {
    let _ = &app;
    swap(&app, MetricsFake::new().with("signups", 7));
    let envelope = metrics().await?.get("signups")?.to_envelope().await?;
    assert_eq!(envelope.as_value()["name"], json!("Fake Metric"));
    assert_eq!(envelope.result()["value"], json!(7.0));
    Ok(())
}

macro_rules! fails {
    ($name:ident, $message:literal, $body:expr) => {
        #[test]
        #[should_panic(expected = $message)]
        fn $name() {
            let fake: MetricsFake = $body;
            let _ = fake;
        }
    };
}

fails!(
    assert_resolved_fails,
    "Expected metric [a] to be resolved, but it was not.",
    {
        let fake = MetricsFake::new().with("a", 1);
        fake.assert_resolved("a", None);
        fake
    }
);

fails!(
    assert_resolved_times_fails,
    "to be resolved 2 time(s), but it was resolved 1 time(s).",
    {
        let fake = MetricsFake::new().with("a", 1);
        let _ = fake.get("a");
        fake.assert_resolved_times("a", 2);
        fake
    }
);

fails!(
    assert_not_resolved_fails,
    "Expected metric [a] not to be resolved, but it was.",
    {
        let fake = MetricsFake::new().with("a", 1);
        let _ = fake.get("a");
        fake.assert_not_resolved("a");
        fake
    }
);

fails!(
    assert_nothing_resolved_fails,
    "Expected no metrics to be resolved, but some were.",
    {
        let fake = MetricsFake::new().with("a", 1);
        let _ = fake.get("a");
        fake.assert_nothing_resolved();
        fake
    }
);

fails!(
    assert_forgotten_fails,
    "Expected the cached results of metric [a] to be forgotten",
    {
        let fake = MetricsFake::new();
        fake.assert_forgotten("a");
        fake
    }
);

fails!(
    assert_cache_flushed_fails,
    "Expected the metric result cache to be flushed",
    {
        let fake = MetricsFake::new();
        fake.assert_cache_flushed();
        fake
    }
);

fn invalidated() -> MetricsFake {
    let fake = MetricsFake::new().with("a", 1);
    let runtime = tokio::runtime::Builder::new_current_thread().build().expect("runtime");
    runtime.block_on(async {
        fake.forget("a").await.expect("forget");
        fake.flush_cache().await.expect("flush");
    });
    fake
}

fails!(
    assert_not_forgotten_fails,
    "Expected the cached results of metric [a] not to be forgotten",
    {
        let fake = invalidated();
        fake.assert_not_forgotten("a");
        fake
    }
);

fails!(
    assert_nothing_forgotten_fails,
    "Expected no cached metric results to be forgotten",
    {
        let fake = invalidated();
        fake.assert_nothing_forgotten();
        fake
    }
);

fails!(
    assert_cache_not_flushed_fails,
    "Expected the metric result cache not to be flushed",
    {
        let fake = invalidated();
        fake.assert_cache_not_flushed();
        fake
    }
);

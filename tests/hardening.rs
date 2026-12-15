//! Fixes from the dual review: connections, cache identity, lazy config defaults, bucket caps,
//! multibyte offsets, sub-second rows, DATE group keys, NULL dates and failing generation reads.

#![allow(missing_docs, clippy::float_cmp)]

mod common;

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use laravel::cache::Store;
use laravel::config::cache::{Cache, StoreConfig};
use laravel::config::database::ConnectionConfig;
use laravel::db;
use laravel::testing::prelude::*;
use laravel::time::civil::Date;
use metrics_for_rust_laravel::{
    DateRange, MetricQuery, MetricsConfig, MetricsError, MetricsServiceProvider, PartitionMetric, Period, TrendMetric,
    Unit, ValueMetric, metrics,
};

use common::{User, configure, configure_with, now, user, user_at, utc};

/// Registers a second SQLite connection `other` (a file of its own) with a `users` table.
async fn other_connection(rows: usize) -> laravel::Result<()> {
    let path = std::env::temp_dir().join(format!("metrics-other-{}.sqlite", laravel::str::random(12)));
    db::manager().add_connection(
        "other",
        ConnectionConfig::new(format!("sqlite://{}?mode=rwc", path.display())),
    );
    db::connection("other")?
        .query(
            "create table users (id integer primary key autoincrement, balance numeric not null default 0, \
             type varchar not null default 'user', plan varchar null, created_at datetime null, \
             updated_at datetime null)",
        )
        .statement()
        .await?;
    for _ in 0..rows {
        db::connection("other")?
            .table("users")
            .insert(db::values! { "type": "user", "created_at": now(), "updated_at": now() })
            .await?;
    }
    Ok(())
}

fn sqlite_only() -> bool {
    std::env::var("DB_CONNECTION").map_or(true, |connection| connection == "sqlite")
}

#[laravel::test(app = common::create)]
async fn a_model_query_keeps_its_connection(app: Application) -> laravel::Result<()> {
    if !sqlite_only() {
        return Ok(());
    }
    app.travel_to(now());
    user("1", "user", None, "2023-03-01 00:00:00").await;
    other_connection(3).await?;
    let other = ValueMetric::new()
        .count(User::query().connection("other"))
        .result()
        .await?;
    assert_eq!(other.value(), 3.0);
    let default = ValueMetric::new().count(User::query()).result().await?;
    assert_eq!(default.value(), 1.0);
    Ok(())
}

fn cached() -> Application {
    configure().with_envs([("METRICS_CACHE_ENABLED", "true")]).create()
}

#[laravel::test(app = cached)]
async fn the_cache_key_knows_the_connection(app: Application) -> laravel::Result<()> {
    if !sqlite_only() {
        return Ok(());
    }
    app.travel_to(now());
    user("1", "user", None, "2023-03-01 00:00:00").await;
    other_connection(3).await?;
    let table = |query| ValueMetric::new().count(MetricQuery::table(query)).cache();
    assert_eq!(table(db::table("users")).result().await?.value(), 1.0);
    assert_eq!(
        table(db::table("users").connection("other")).result().await?.value(),
        3.0
    );
    let scoped = db::using_connection("other", Box::pin(async { table(db::table("users")).result().await })).await?;
    assert_eq!(scoped.value(), 3.0);
    Ok(())
}

fn configured_template() -> Application {
    configure_with(MetricsServiceProvider::new().metric("avg", ValueMetric::new().average(User::query(), "balance")))
        .with_config(|config, _env| {
            let metrics = config.section_mut::<MetricsConfig>();
            metrics.default_range = Period::Today;
            metrics.precision = 2;
        })
        .create()
}

#[laravel::test(app = configured_template)]
async fn a_registered_template_takes_the_configured_defaults(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    user("1.25", "user", None, "2023-03-10 08:00:00").await;
    user("1", "user", None, "2023-03-10 09:00:00").await;
    user("100", "user", None, "2022-01-01 00:00:00").await;
    let metric = metrics().await?.get("avg")?;
    assert_eq!(metric.current_range(), Period::Today);
    assert_eq!(metric.value_result().await?.value(), 1.13);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn gap_filling_is_capped(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let error = TrendMetric::new()
        .count(User::query())
        .per_minute()
        .custom_range("2022-01-01", "2023-01-01")
        .result()
        .await
        .expect_err("too many buckets");
    assert!(matches!(error, MetricsError::InvalidRange(_)), "{error}");
    Ok(())
}

// The clock needs an application; the check itself awaits nothing.
#[allow(clippy::unused_async)]
#[laravel::test(app = common::create)]
async fn a_multibyte_offset_is_an_invalid_range(_app: Application) -> laravel::Result<()> {
    for bound in ["2026-01-01 10:00+1é2", "2026-01-01 10:00+1é1"] {
        assert!(matches!(
            DateRange::custom(Some(bound), None).current(),
            Err(MetricsError::InvalidRange(_))
        ));
        assert!(Unit::Minute.parse(bound, false).is_err());
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_row_in_the_last_second_of_a_window_counts(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let late = utc("2023-03-09 23:59:59") + laravel::time::SignedDuration::from_millis(500);
    user_at("1", "user", None, late).await;
    let yesterday = ValueMetric::new().count(User::query()).range(Period::Yesterday);
    assert_eq!(yesterday.result().await?.value(), 1.0);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn date_columns_partition_by_their_dates(_app: Application) -> laravel::Result<()> {
    for day in ["2023-03-01", "2023-03-01", "2023-03-02"] {
        db::table("days")
            .insert(db::values! { "day": day.parse::<Date>().expect("date") })
            .await?;
    }
    let result = PartitionMetric::new()
        .count(MetricQuery::table(db::table("days")), "day")
        .range(Period::All)
        .result()
        .await?;
    assert_eq!(
        result.partitions(),
        &[("2023-03-01".to_owned(), 2.0), ("2023-03-02".to_owned(), 1.0)]
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn an_all_trend_skips_rows_without_a_date(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    db::table("occurrences")
        .insert(db::values! { "occurredAt": utc("2023-03-01 10:00:00") })
        .await?;
    db::table("occurrences")
        .insert(db::values! { "occurredAt": Option::<laravel::time::Timestamp>::None })
        .await?;
    let result = TrendMetric::new()
        .count(MetricQuery::table(db::table("occurrences")))
        .date_column("occurredAt")
        .daily()
        .range(Period::All)
        .result()
        .await?;
    assert_eq!(result.trends(), &[("2023-03-01".to_owned(), 1.0)]);
    Ok(())
}

static FAILING: AtomicBool = AtomicBool::new(false);

/// A memory-like store whose generation-token reads fail while [`FAILING`] is set.
#[derive(Default)]
struct Flaky(std::sync::Mutex<std::collections::HashMap<String, String>>);

// A store's trait methods are async; this in-memory one has nothing to await.
#[allow(clippy::unused_async_trait_impl)]
impl Store for Flaky {
    async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        if FAILING.load(Ordering::SeqCst) && key.contains(":generation") {
            return Err(laravel::Error::msg("the cache is unreachable"));
        }
        Ok(self.0.lock().ok().and_then(|values| values.get(key).cloned()))
    }

    async fn put(&self, key: &str, value: String, _ttl: Duration) -> laravel::Result<()> {
        if let Ok(mut values) = self.0.lock() {
            values.insert(key.to_owned(), value);
        }
        Ok(())
    }

    async fn add(&self, key: &str, value: String, ttl: Duration) -> laravel::Result<bool> {
        if self.get(key).await?.is_some() {
            return Ok(false);
        }
        self.put(key, value, ttl).await?;
        Ok(true)
    }

    async fn increment(&self, _key: &str, _by: i64) -> laravel::Result<Option<i64>> {
        Ok(None)
    }

    async fn forget(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.0.lock().is_ok_and(|mut values| values.remove(key).is_some()))
    }

    async fn flush(&self) -> laravel::Result<()> {
        if let Ok(mut values) = self.0.lock() {
            values.clear();
        }
        Ok(())
    }
}

fn flaky() -> Application {
    configure()
        .with_envs([("METRICS_CACHE_ENABLED", "true"), ("METRICS_CACHE_STORE", "flaky")])
        .with_config(|config, _env| {
            config
                .section_mut::<Cache>()
                .add_store("flaky", StoreConfig::custom("flaky"));
        })
        .with_services(|app| {
            app.cache()
                .extend("flaky", async |_app, _definition| Ok(Flaky::default()));
        })
        .create()
}

#[laravel::test(app = flaky)]
async fn a_failed_generation_read_never_serves_a_forgotten_result(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    user("1", "user", None, "2023-03-01 00:00:00").await;
    let metric = || ValueMetric::new().count(User::query());
    assert_eq!(metric().result().await?.value(), 1.0);
    metrics().await?.flush_cache().await?;
    user("1", "user", None, "2023-03-02 00:00:00").await;
    FAILING.store(true, Ordering::SeqCst);
    let read = metric().result().await;
    FAILING.store(false, Ordering::SeqCst);
    assert!(read.is_err(), "served {read:?}");
    Ok(())
}

#[test]
fn every_error_has_its_documented_status() {
    let status = |error: MetricsError| laravel::Error::from(error).status().as_u16();
    assert_eq!(status(MetricsError::InvalidConfiguration("x".to_owned())), 500);
    assert_eq!(status(MetricsError::IncompleteMetric), 500);
    assert_eq!(status(MetricsError::InvalidRange("x".to_owned())), 422);
    assert_eq!(status(MetricsError::UnknownMetric("x".to_owned())), 404);
}

#[laravel::test(app = common::create)]
async fn date_and_space_separated_rows_fall_inside_their_window(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    db::table("days")
        .insert(db::values! { "day": "2023-03-10".parse::<Date>().expect("date") })
        .await?;
    let days = || MetricQuery::table(db::table("days"));
    let today = ValueMetric::new().count(days()).date_column("day").range(Period::Today);
    assert_eq!(today.result().await?.value(), 1.0, "a DATE row counts today");
    let trend = TrendMetric::new()
        .count(days())
        .date_column("day")
        .daily()
        .range(Period::Days7)
        .result()
        .await?;
    let day = trend.trends().iter().find(|(key, _)| key == "2023-03-10");
    assert_eq!(day.map(|(_, value)| *value), Some(1.0));
    let partition = PartitionMetric::new()
        .count(days(), "day")
        .date_column("day")
        .range(Period::Today)
        .result()
        .await?;
    assert_eq!(partition.values(), [1.0]);

    if common::on_sqlite() {
        // Rows the PHP app or a CURRENT_TIMESTAMP default wrote: `YYYY-MM-DD HH:MM:SS` text.
        for at in ["2023-03-10 09:00:00", "2023-03-09 09:00:00"] {
            db::table("occurrences")
                .insert(db::values! { "occurredAt": at })
                .await?;
        }
        let occurrences = || MetricQuery::table(db::table("occurrences"));
        for period in [Period::Today, Period::Yesterday] {
            let value = ValueMetric::new()
                .count(occurrences())
                .date_column("occurredAt")
                .range(period)
                .result()
                .await?;
            assert_eq!(value.value(), 1.0, "{period}");
        }
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_null_group_ranks_last_on_every_engine(_app: Application) -> laravel::Result<()> {
    for (group, points) in [("a", Some(100)), ("a", Some(50)), ("b", None), ("c", Some(10))] {
        db::table("scores")
            .insert(db::values! { "grp": group, "points": points })
            .await?;
    }
    let result = PartitionMetric::new()
        .sum(MetricQuery::table(db::table("scores")), "grp", "points")
        .range(Period::All)
        .limit(1)
        .result()
        .await?;
    assert_eq!(
        result.partitions(),
        &[("a".to_owned(), 150.0), ("Other".to_owned(), 10.0)]
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn one_calculation_reads_the_clock_once(app: Application) -> laravel::Result<()> {
    // 23:59:59 in Bratislava: a second later it is tomorrow there.
    app.travel_to(utc("2023-03-10 22:59:59"));
    user_at("1", "user", None, utc("2023-03-10 11:00:00")).await;
    // Every query moves the clock a second on, as a slow database would.
    let clock = app.clone();
    db::manager().before_executing(move |_| {
        clock.travel(laravel::time::SignedDuration::from_secs(1));
        Ok(())
    });
    let trend = TrendMetric::new()
        .count(User::query())
        .unit(Unit::Hour)
        .range(Period::Today)
        .timezone("Europe/Bratislava")
        .result()
        .await?;
    assert_eq!(trend.trends().len(), 24, "{:?}", trend.trends());
    assert!(
        trend
            .trends()
            .iter()
            .any(|(key, value)| key.starts_with("2023-03-10 12") && *value == 1.0)
    );
    Ok(())
}

#[test]
fn a_date_range_resolves_outside_an_application() {
    let range = DateRange::new(Period::Today).timezone(Some("UTC"));
    let (start, end) = range.current().expect("today");
    assert!(start < end);
    assert!(range.previous().is_ok());
}

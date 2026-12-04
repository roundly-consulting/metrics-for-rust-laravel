//! Value, trend, progress and partition behaviour beyond the golden scenarios.

#![allow(missing_docs, clippy::float_cmp)]

mod common;

use laravel::db;
use laravel::testing::prelude::*;
use metrics_for_rust_laravel::{
    DateRange, Metric, MetricQuery, MetricResult, MetricsError, PartitionMetric, PartitionResult, Period,
    ProgressMetric, ProgressResult, TrendMetric, TrendResult, Unit, ValueMetric, ValueResult,
};
use serde_json::json;

use common::{User, create, now, user, utc};

fn pairs(result: &TrendResult) -> Vec<(&str, f64)> {
    result
        .trends()
        .iter()
        .map(|(key, value)| (key.as_str(), *value))
        .collect()
}

#[laravel::test(app = create)]
async fn every_unit_buckets_as_in_php(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for (balance, at) in [
        ("300", "2023-02-28 10:00:00"),
        ("200", "2023-02-28 11:00:00"),
        ("500", "2023-02-28 11:30:00"),
        ("900", "2023-02-28 11:40:00"),
        ("400", "2023-02-28 12:00:00"),
        ("650", "2023-02-28 12:59:59"),
    ] {
        user(balance, "user", None, at).await;
    }
    let hourly = TrendMetric::new()
        .max(User::query(), "balance")
        .hourly()
        .result()
        .await?;
    assert_eq!(
        pairs(&hourly),
        [
            ("2023-02-28 10:00", 300.0),
            ("2023-02-28 11:00", 900.0),
            ("2023-02-28 12:00", 650.0)
        ]
    );
    assert_eq!(
        hourly.labels(),
        ["2023-02-28 10:00", "2023-02-28 11:00", "2023-02-28 12:00"]
    );

    let minutely = TrendMetric::new()
        .min(User::query(), "balance")
        .per_minute()
        .without_gap_filling()
        .result()
        .await?;
    assert_eq!(minutely.trends()[0], ("2023-02-28 10:00:00".to_owned(), 300.0));

    let monthly = TrendMetric::new()
        .sum(User::query(), "balance")
        .monthly()
        .result()
        .await?;
    assert_eq!(pairs(&monthly), [("2023-02", 2950.0)]);
    let yearly = TrendMetric::new()
        .sum(User::query(), "balance")
        .yearly()
        .result()
        .await?;
    assert_eq!(pairs(&yearly), [("2023", 2950.0)]);
    let weekly = TrendMetric::new()
        .count(User::query())
        .weekly()
        .range(Period::Days30)
        .result()
        .await?;
    assert_eq!(
        pairs(&weekly),
        [
            ("2023-06", 0.0),
            ("2023-07", 0.0),
            ("2023-08", 0.0),
            ("2023-09", 6.0),
            ("2023-10", 0.0)
        ]
    );
    assert_eq!(weekly.series(), []);
    Ok(())
}

#[laravel::test(app = create)]
async fn an_empty_table_has_no_buckets_and_zero_values(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    assert_eq!(
        TrendMetric::new()
            .sum(User::query(), "balance")
            .result()
            .await?
            .trends(),
        []
    );
    let value = ValueMetric::new()
        .count(User::query())
        .range(Period::Today)
        .with_change_against_previous_period()
        .result()
        .await?;
    assert_eq!(
        (value.value(), value.previous(), value.change()),
        (0.0, Some(0.0), Some(0.0))
    );
    assert!(!value.is_increase());
    Ok(())
}

#[laravel::test(app = create)]
async fn an_ordered_query_still_buckets_in_ascending_order(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for at in ["2023-03-09 10:00:00", "2023-03-10 09:00:00", "2023-03-10 09:30:00"] {
        user("1", "user", None, at).await;
    }
    let latest = || User::query().order_by(User::created_at.desc());
    let trend = TrendMetric::new()
        .count(latest())
        .without_gap_filling()
        .group_by("type")
        .result()
        .await?;
    assert_eq!(pairs(&trend), [("2023-03-09", 1.0), ("2023-03-10", 2.0)]);
    assert_eq!(trend.series()[0].0, "user");
    assert_eq!(
        trend.series()[0].1,
        [("2023-03-09".to_owned(), 1.0), ("2023-03-10".to_owned(), 2.0)]
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_table_query_buckets_a_date_column_that_needs_quoting(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for at in ["2023-03-10 09:00:00", "2023-04-01 09:00:00"] {
        db::table("occurrences")
            .insert(db::values! { "order": utc(at), "occurredAt": utc(at) })
            .await?;
    }
    let query = MetricQuery::table(db::table("occurrences"));
    assert_eq!((query.key_column(), query.created_at_column()), ("id", "created_at"));
    assert!(format!("{query:?}").contains("MetricQuery"));

    for column in ["order", "occurredAt"] {
        for timezone in ["UTC", "Europe/Bratislava"] {
            for period in [Period::All, Period::Days7] {
                let trend = TrendMetric::new()
                    .count(MetricQuery::table(db::table("occurrences")))
                    .column("id")
                    .date_column(column)
                    .range(period)
                    .timezone(timezone)
                    .result()
                    .await?;
                let day = trend.trends().iter().find(|(key, _)| key == "2023-03-10");
                assert_eq!(day.map(|(_, value)| *value), Some(1.0), "{column} {timezone} {period}");
            }
        }
        let value = ValueMetric::new()
            .count(MetricQuery::table(db::table("occurrences")))
            .date_column(column)
            .range(Period::Days7)
            .result()
            .await?;
        assert_eq!(value.value(), 1.0);
        let partition = PartitionMetric::new()
            .count(MetricQuery::table(db::table("occurrences")), "id")
            .column("id")
            .date_column(column)
            .range(Period::Days7)
            .result()
            .await?;
        assert_eq!(partition.values(), [1.0]);
    }
    Ok(())
}

#[laravel::test(app = create)]
async fn a_boolean_group_is_keyed_zero_and_one_apart_from_null(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for active in [None, None, Some(false), Some(true)] {
        db::table("flags")
            .insert(db::values! { "active": active, "created_at": now(), "updated_at": now() })
            .await?;
    }
    let mut partitions = PartitionMetric::new()
        .count(MetricQuery::table(db::table("flags")), "active")
        .result()
        .await?
        .partitions()
        .to_vec();
    partitions.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        partitions,
        [(String::new(), 2.0), ("0".to_owned(), 1.0), ("1".to_owned(), 1.0)]
    );

    let trend = TrendMetric::new()
        .count(MetricQuery::table(db::table("flags")))
        .group_by("active")
        .range(Period::Today)
        .result()
        .await?;
    let mut series: Vec<_> = trend
        .series()
        .iter()
        .map(|(key, values)| (key.as_str(), values[0].1))
        .collect();
    series.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(series, [("", 2.0), ("0", 1.0), ("1", 1.0)]);
    Ok(())
}

#[laravel::test(app = create)]
async fn null_and_empty_groups_merge_and_rank_by_their_merged_value(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    for (balance, plan) in [("10", None), ("20", None), ("60", Some("")), ("5", Some("pro"))] {
        user(balance, "user", plan, "2023-03-10 09:00:00").await;
    }
    let partitions =
        |metric: PartitionMetric| async move { metric.result().await.map(|result| result.partitions().to_vec()) };
    let expect = |value: f64, pro: f64| vec![(String::new(), value), ("pro".to_owned(), pro)];
    assert_eq!(
        partitions(PartitionMetric::new().count(User::query(), "plan")).await?,
        expect(3.0, 1.0)
    );
    assert_eq!(
        partitions(PartitionMetric::new().sum(User::query(), "plan", "balance")).await?,
        expect(90.0, 5.0)
    );
    assert_eq!(
        partitions(PartitionMetric::new().average(User::query(), "plan", "balance")).await?,
        expect(30.0, 5.0)
    );
    assert_eq!(
        partitions(PartitionMetric::new().max(User::query(), "plan", "balance")).await?,
        expect(60.0, 5.0)
    );
    assert_eq!(
        partitions(PartitionMetric::new().min(User::query(), "plan", "balance")).await?,
        expect(10.0, 5.0)
    );
    Ok(())
}

#[laravel::test(app = create)]
async fn a_progress_carries_its_change(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    user("1", "user", None, "2023-03-10 09:00:00").await;
    user("1", "user", None, "2023-03-10 09:30:00").await;
    let result = ProgressMetric::new()
        .count(User::query())
        .target(4.0)
        .range(Period::Today)
        .with_change_against_previous_period()
        .result()
        .await?;
    assert_eq!(result.value(), 2.0);
    assert_eq!(result.previous(), Some(0.0));
    assert_eq!(result.change(), Some(100.0));
    assert_eq!(result.previous_progress(), Some(0.0));
    assert!(result.is_increase());
    assert_eq!(result.to_array()["change"]["progress"], json!(50.0));
    Ok(())
}

#[laravel::test(app = create)]
async fn a_bad_range_or_unit_is_refused(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let error = "UNKNOWN".parse::<Period>().expect_err("range");
    assert_eq!(error.to_string(), "Provided `UNKNOWN` could not be resolved.");
    let error = "DECADE".parse::<Unit>().expect_err("unit");
    assert_eq!(
        error.to_string(),
        "Provided `DECADE` could not be mapped to correct value."
    );
    assert!("Nearest".parse::<metrics_for_rust_laravel::RoundingMode>().is_err());
    assert_eq!(Period::MonthToDate.to_string(), "MTD");
    assert_eq!(Unit::Week.to_string(), "WEEK");

    assert!(
        DateRange::custom(Some("not a date"), Some("2023-03-01"))
            .current()
            .is_err()
    );
    // A missing bound is now, as `Carbon::parse(null)` is.
    assert!(DateRange::custom(None, None).current().is_ok());
    assert!(DateRange::new(Period::All).previous().is_err());
    assert_eq!(DateRange::new(Period::Today).period(), Period::Today);
    assert!(matches!(
        DateRange::new(Period::Today).timezone(Some("Mars/Olympus")).current(),
        Err(MetricsError::InvalidTimezone(_))
    ));
    let bad = ValueMetric::new()
        .count(User::query())
        .custom_range("tomorrow-ish", "2023-03-01")
        .result()
        .await;
    assert!(matches!(bad, Err(MetricsError::InvalidRange(_))));
    assert!(Unit::Week.parse("2023-xx", false).is_err());
    Ok(())
}

#[test]
fn results_read_and_write_their_parts() {
    let value = ValueResult::compared(3.0, 2.0, 50.0);
    assert_eq!(
        value.to_array(),
        json!({"value": 3.0, "previous": 2.0, "change": {"percentage": 50.0, "is_increase": true}})
    );
    let progress = ProgressResult::new(5.0, 10.0, 50.0, true, None, None, None);
    assert!(progress.avoid());
    assert_eq!(progress.target(), 10.0);
    let trend = TrendResult::new(
        vec![("2023-03-10".to_owned(), 1.0)],
        vec![("user".to_owned(), vec![("2023-03-10".to_owned(), 1.0)])],
    );
    assert_eq!(trend.to_array()["series"]["user"]["2023-03-10"], json!(1.0));
    let partition = PartitionResult::new(vec![("a".to_owned(), 1.0)], Vec::new());
    assert_eq!(partition.labels(), ["a"]);

    for (result, kind) in [
        (MetricResult::from(value), "value"),
        (MetricResult::from(progress), "progress"),
        (MetricResult::from(trend), "trend"),
        (MetricResult::from(partition), "partition"),
        (MetricResult::Raw(serde_json::Map::new()), "raw"),
    ] {
        assert_eq!(result.kind(), kind);
        let written = serde_json::to_value(&result).expect("serialize");
        assert_eq!(written["type"], json!(kind));
        assert_eq!(
            serde_json::from_value::<MetricResult>(written).expect("deserialize"),
            result
        );
    }
}

#[laravel::test(app = create)]
async fn a_metric_formats_any_result_shape(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let format = |result: serde_json::Value| async move {
        let envelope = Metric::custom(move |_| {
            let result = result.clone();
            async move { Ok(MetricResult::Raw(result.as_object().cloned().unwrap_or_default())) }
        })
        .format_using(|value| format!("<{value}>"))
        .to_envelope()
        .await?;
        Ok::<_, MetricsError>(envelope.into_value()["result"]["formatted"].clone())
    };
    assert_eq!(format(json!({"value": "12 apples"})).await?, json!("<12>"));
    assert_eq!(format(json!({"value": [1]})).await?, json!("<1>"));
    assert_eq!(format(json!({"value": {"a": 1}})).await?, json!("<1>"));
    assert_eq!(format(json!({"other": 1})).await?, json!(null));

    let progress = ProgressMetric::new().count(User::query()).target(0.0);
    assert!(format!("{progress:?}").contains("ProgressMetric"));
    let metric: Metric = PartitionMetric::new().count(User::query(), "type").into();
    assert!(format!("{metric:?}").contains("partition"));
    assert!(format!("{:?}", PartitionMetric::default()).contains("PartitionMetric"));
    assert_eq!(ValueMetric::default().key(), None);
    assert_eq!(TrendMetric::default().current_range(), Period::All);
    Ok(())
}

#[laravel::test(app = create)]
async fn a_mistyped_builder_never_answers(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    let fake = metrics_for_rust_laravel::MetricsFake::new().with("users", TrendResult::default());
    let metric = metrics_for_rust_laravel::MetricsApi::get(&fake, "users")?;
    assert!(metric.value_result().await.is_err());
    assert!(metric.progress_result().await.is_err());
    assert!(metric.trend_result().await.is_ok());
    Ok(())
}

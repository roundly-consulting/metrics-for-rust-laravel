//! The README's usage example, run as written.

#![allow(missing_docs, clippy::float_cmp)]

mod common;

use laravel::testing::prelude::*;
use metrics_for_rust_laravel::{MetricsServiceProvider, Period, ProgressMetric, ValueMetric, metrics};
use serde_json::json;

use common::{User, configure_with, now, user_at};

fn create() -> Application {
    configure_with(
        MetricsServiceProvider::new()
            .metric("signups", ValueMetric::new().name("Sign-ups").count(User::query()))
            .metric(
                "balance",
                ProgressMetric::new()
                    .name("Balance")
                    .sum(User::query(), "balance")
                    .target(10000.0),
            ),
    )
    .create()
}

#[laravel::test(app = create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    app.travel_to(now());
    user_at("15230", "user", Some("pro"), now()).await;

    let api = metrics().await?;
    let signups = api
        .value()
        .count(User::query())
        .range(Period::Today)
        .with_change_against_previous_period()
        .to_envelope()
        .await?;
    assert_eq!(signups.result()["value"], json!(1.0));
    assert_eq!(signups.result()["change"]["percentage"], json!(100.0));

    let daily = api
        .trend()
        .count(User::query())
        .daily()
        .range(Period::MonthToDate)
        .to_envelope()
        .await?;
    assert_eq!(daily.result()["trends"]["2023-03-10"], json!(1.0));
    let plans = api
        .partition()
        .count(User::query(), "plan")
        .limit(5)
        .to_envelope()
        .await?;
    assert_eq!(plans.result()["partitions"], json!({"pro": 1.0}));

    let balance = api
        .value()
        .sum(User::query(), "balance")
        .range(Period::ThisMonth)
        .result()
        .await?;
    assert_eq!(balance.value(), 15230.0);

    let dashboard = metrics()
        .await?
        .dashboard(&["signups", "balance"])
        .range(Period::ThisMonth)
        .to_envelope()
        .await?;
    let written = serde_json::to_value(&dashboard)?;
    assert_eq!(written["signups"]["name"], json!("Sign-ups"));
    assert_eq!(written["balance"]["result"]["progress"].as_f64(), Some(152.0));
    testing_for_rust_laravel::json::assert_no_class_names(&written);
    Ok(())
}

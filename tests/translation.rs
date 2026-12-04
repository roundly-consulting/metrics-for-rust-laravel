//! Labels go through the application's JSON lines, like the PHP twin's `__()`.
//!
//! Its own binary: the registered application lines are process-wide.

#![allow(missing_docs)]

mod common;

use enums_for_rust_laravel::Helpers;
use laravel::testing::prelude::*;
use metrics_for_rust_laravel::{PartitionMetric, Period, Unit};
use package_toolkit_for_rust_laravel::{locale, translation};

use common::{User, now, user_at};

static LANG: laravel::embed::Embedded = laravel::embed!("tests/fixtures/lang");

#[laravel::test(app = common::create)]
async fn the_other_bucket_and_the_labels_are_translated(app: Application) -> laravel::Result<()> {
    translation::register_app(&LANG);
    app.travel_to(now());
    for kind in ["user", "user", "admin"] {
        user_at("1", kind, None, now()).await;
    }
    let keys = || async {
        PartitionMetric::new()
            .count(User::query(), "type")
            .limit(1)
            .result()
            .await
            .map(|result| result.keys().into_iter().map(str::to_owned).collect::<Vec<_>>())
    };

    assert_eq!(keys().await?, ["user", "Other"]);
    assert_eq!(Period::Today.label(), "Today");

    locale::set("sk");
    assert_eq!(keys().await?, ["user", "Ostatné"]);
    assert_eq!(Period::Today.label(), "Dnes");
    assert_eq!(Unit::Day.label(), "Deň");
    assert_eq!(
        PartitionMetric::new()
            .other_label("Zvyšok")
            .count(User::query(), "type")
            .limit(1)
            .result()
            .await?
            .keys(),
        ["user", "Zvyšok"]
    );
    Ok(())
}

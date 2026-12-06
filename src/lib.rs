//! Dashboard metrics for Laravel Rust: value, trend, progress and partition metrics from any
//! query, over date ranges on a reporting clock, with caching and the PHP twin's JSON envelope.
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`metrics()`]: the facade stand-in, resolving the [`MetricsApi`] contract from the
//!   container (a test can swap in [`MetricsFake`]);
//! - [`MetricsManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! Register [`MetricsServiceProvider`] in your application:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(
//!         metrics_for_rust_laravel::MetricsServiceProvider::new()
//!             .metric("users", ValueMetric::new().count(User::query())),
//!     );
//! });
//! ```

use laravel::container::Inject;

pub mod actions;
mod builders;
mod cache;
mod commands;
mod compute;
mod config;
mod contract;
mod dashboard;
mod enums;
mod envelope;
mod error;
mod events;
mod expression;
mod fake;
mod manager;
pub mod math;
mod metric;
mod provider;
mod query;
mod range;
mod registry;
mod result;
mod settings;

pub use builders::{PartitionMetric, ProgressMetric, TrendMetric, ValueMetric};
pub use config::MetricsConfig;
pub use contract::MetricsApi;
pub use dashboard::Dashboard;
pub use enums::{Period, RoundingMode, Unit};
pub use envelope::{DashboardEnvelope, Envelope};
pub use error::MetricsError;
pub use events::MetricCalculated;
pub use expression::{Mysql, Postgres, QueryExpression, Sqlite};
pub use fake::{Canned, MetricsFake};
pub use manager::MetricsManager;
pub use metric::{Metric, MetricScope};
pub use provider::MetricsServiceProvider;
pub use query::MetricQuery;
pub use range::DateRange;
pub use registry::{MetricRegistry, Registration};
pub use result::{MetricResult, PartitionResult, ProgressResult, TrendResult, ValueResult};
pub use settings::CacheTtl;

/// The enum helpers (`label()`, `to_options()`) of [`Period`], [`Unit`] and [`RoundingMode`].
pub use enums_for_rust_laravel::Helpers;

/// The package's API, as registered in the container: the manager, or a fake in tests.
///
/// # Errors
///
/// [`NoApplication`](package_toolkit_for_rust_laravel::app::NoApplication) outside an
/// application, or an error before the provider registered.
pub async fn metrics() -> laravel::Result<Inject<dyn MetricsApi>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn MetricsApi>().await
}

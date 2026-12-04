//! The typed metric builders: [`ValueMetric`], [`ProgressMetric`], [`TrendMetric`] and
//! [`PartitionMetric`].

use std::fmt;
use std::sync::Arc;

use package_toolkit_for_rust_laravel::translation;

use crate::compute::{self, Aggregate, Comparison, Function, PartitionOptions, TrendOptions};
use crate::config::MetricsConfig;
use crate::error::MetricsError;
use crate::settings::{Settings, settings_methods};
use crate::{
    Envelope, Metric, MetricQuery, MetricResult, PartitionResult, Period, ProgressResult, TrendResult, Unit,
    ValueResult,
};

/// Resolves a partition key to a display label (`label_using`).
pub(crate) type LabelResolver = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Aggregate setters shared by the value and progress builders.
macro_rules! value_aggregates {
    () => {
        /// Counts the query's rows (its key column, or [`column`](Self::column)).
        #[must_use]
        pub fn count(self, query: impl Into<MetricQuery>) -> Self {
            self.aggregate(Function::Count, query.into(), None)
        }

        /// Sums `column`.
        #[must_use]
        pub fn sum(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
            self.aggregate(Function::Sum, query.into(), Some(column.into()))
        }

        /// Averages `column`.
        #[must_use]
        pub fn average(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
            self.aggregate(Function::Average, query.into(), Some(column.into()))
        }

        /// The largest `column`.
        #[must_use]
        pub fn max(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
            self.aggregate(Function::Max, query.into(), Some(column.into()))
        }

        /// The smallest `column`.
        #[must_use]
        pub fn min(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
            self.aggregate(Function::Min, query.into(), Some(column.into()))
        }

        /// Aggregates `column` instead of the default one (a count's key column).
        #[must_use]
        pub fn column(mut self, column: impl Into<String>) -> Self {
            if let Some(aggregate) = self.aggregate.as_mut() {
                aggregate.column = Some(column.into());
            }
            self
        }

        /// Filters the range on `column` instead of the query's `created_at`.
        #[must_use]
        pub fn date_column(mut self, column: impl Into<String>) -> Self {
            if let Some(aggregate) = self.aggregate.as_mut() {
                aggregate.date_column = Some(column.into());
            }
            self
        }

        /// Adds the previous period's value and the percentage change. A metric over
        /// [`Period::All`] has no previous period and ignores it.
        #[must_use]
        pub fn with_change_against_previous_period(mut self) -> Self {
            self.comparison.with_change = true;
            self
        }

        /// Compares against `period` instead of the previous period (implies the change).
        #[must_use]
        pub fn compare_to(mut self, period: Period) -> Self {
            self.comparison = Comparison {
                with_change: true,
                compare_to: Some(period),
                start: None,
                end: None,
            };
            self
        }

        /// Compares against an explicit window (implies the change).
        #[must_use]
        pub fn compare_to_custom(mut self, start: impl Into<String>, end: impl Into<String>) -> Self {
            self.comparison = Comparison {
                with_change: true,
                compare_to: Some(Period::Custom),
                start: Some(start.into()),
                end: Some(end.into()),
            };
            self
        }

        fn aggregate(mut self, function: Function, query: MetricQuery, column: Option<String>) -> Self {
            self.aggregate = Some(Aggregate::new(function, query, column));
            self
        }
    };
}

/// The calculation entry points shared by every builder.
macro_rules! calculation {
    ($result:ty, $variant:ident, $kind:literal) => {
        /// The result, calculated or restored from the result cache.
        ///
        /// # Errors
        ///
        /// [`MetricsError::IncompleteMetric`] without an aggregate, a range or timezone error,
        /// or a database error.
        pub async fn result(&self) -> Result<$result, MetricsError> {
            match Metric::from(self.clone()).result().await? {
                MetricResult::$variant(result) => Ok(result),
                other => Err(MetricsError::UnexpectedResult {
                    metric: self.settings().display_name(Self::DEFAULT_NAME),
                    expected: $kind,
                    actual: other.kind(),
                }),
            }
        }

        /// The JSON envelope: `{name, description, prefix, suffix, range, result}`.
        ///
        /// # Errors
        ///
        /// As [`result`](Self::result).
        pub async fn to_envelope(&self) -> Result<Envelope, MetricsError> {
            Metric::from(self.clone()).to_envelope().await
        }

        fn settings(&self) -> &Settings {
            &self.settings
        }

        fn settings_mut(&mut self) -> &mut Settings {
            &mut self.settings
        }
    };
}

/// A single number: a count, sum, average, maximum or minimum over a range, optionally
/// compared with another period.
///
/// ```ignore
/// let users = ValueMetric::new()
///     .count(User::query())
///     .range(Period::Days30)
///     .with_change_against_previous_period()
///     .result()
///     .await?;
/// ```
#[derive(Clone, Debug)]
pub struct ValueMetric {
    pub(crate) settings: Settings,
    pub(crate) aggregate: Option<Aggregate>,
    pub(crate) comparison: Comparison,
}

impl Default for ValueMetric {
    fn default() -> Self {
        Self::new()
    }
}

impl ValueMetric {
    pub(crate) const DEFAULT_NAME: &'static str = "Pending Value";

    /// A value metric with the configured defaults.
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            aggregate: None,
            comparison: Comparison::default(),
        }
    }

    settings_methods!();
    value_aggregates!();
    calculation!(ValueResult, Value, "value");

    pub(crate) async fn calculate(&self) -> Result<MetricResult, MetricsError> {
        let aggregate = self.aggregate.as_ref().ok_or(MetricsError::IncompleteMetric)?;
        Ok(compute::value(&self.settings, aggregate, &self.comparison)
            .await?
            .into())
    }

    pub(crate) fn cache_identity(&self) -> Result<Option<serde_json::Value>, MetricsError> {
        let Some(aggregate) = &self.aggregate else {
            return Ok(None);
        };
        Ok(Some(serde_json::json!([
            aggregate.identity(&[])?,
            self.comparison.discriminators()
        ])))
    }
}

/// A value measured against a target, as a percentage.
///
/// ```ignore
/// let signups = ProgressMetric::new().count(User::query()).range(Period::ThisMonth).target(100.0);
/// ```
#[derive(Clone, Debug)]
pub struct ProgressMetric {
    pub(crate) settings: Settings,
    pub(crate) aggregate: Option<Aggregate>,
    pub(crate) comparison: Comparison,
    pub(crate) target: f64,
    pub(crate) avoid: bool,
}

impl Default for ProgressMetric {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgressMetric {
    pub(crate) const DEFAULT_NAME: &'static str = "Pending Progress";

    /// A progress metric with the configured defaults and a target of 100.
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            aggregate: None,
            comparison: Comparison::default(),
            target: 100.0,
            avoid: false,
        }
    }

    settings_methods!();
    value_aggregates!();
    calculation!(ProgressResult, Progress, "progress");

    /// The value the progress is measured against.
    #[must_use]
    pub const fn target(mut self, target: f64) -> Self {
        self.target = target;
        self
    }

    /// Marks the target as a ceiling to stay under rather than a goal to reach.
    #[must_use]
    pub const fn should_be_avoided(mut self) -> Self {
        self.avoid = true;
        self
    }

    pub(crate) async fn calculate(&self) -> Result<MetricResult, MetricsError> {
        let aggregate = self.aggregate.as_ref().ok_or(MetricsError::IncompleteMetric)?;
        let value = compute::value(&self.settings, aggregate, &self.comparison).await?;
        Ok(compute::progress(&self.settings, &value, self.target, self.avoid).into())
    }

    pub(crate) fn cache_identity(&self) -> Result<Option<serde_json::Value>, MetricsError> {
        let Some(aggregate) = &self.aggregate else {
            return Ok(None);
        };
        Ok(Some(serde_json::json!([
            aggregate.identity(&[])?,
            {"target": self.target, "avoid": self.avoid},
            self.comparison.discriminators()
        ])))
    }
}

/// Buckets over time (minute to year), optionally split into series by a column.
///
/// ```ignore
/// let signups = TrendMetric::new().count(User::query()).range(Period::Days30).daily();
/// ```
#[derive(Clone, Debug)]
pub struct TrendMetric {
    pub(crate) settings: Settings,
    pub(crate) aggregate: Option<Aggregate>,
    pub(crate) options: TrendOptions,
}

impl Default for TrendMetric {
    fn default() -> Self {
        Self::new()
    }
}

impl TrendMetric {
    pub(crate) const DEFAULT_NAME: &'static str = "Pending Trend";

    /// A trend with the configured defaults (`default_unit`).
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            aggregate: None,
            options: TrendOptions {
                unit: MetricsConfig::current().default_unit,
                unit_set: false,
                gap_filling: true,
                series: None,
            },
        }
    }

    settings_methods!();
    calculation!(TrendResult, Trend, "trend");

    /// Counts the query's rows per bucket (its key column, or [`column`](Self::column)).
    #[must_use]
    pub fn count(self, query: impl Into<MetricQuery>) -> Self {
        self.aggregate(Function::Count, query.into(), None)
    }

    /// Sums `column` per bucket.
    #[must_use]
    pub fn sum(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Sum, query.into(), Some(column.into()))
    }

    /// Averages `column` per bucket.
    #[must_use]
    pub fn average(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Average, query.into(), Some(column.into()))
    }

    /// The largest `column` per bucket.
    #[must_use]
    pub fn max(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Max, query.into(), Some(column.into()))
    }

    /// The smallest `column` per bucket.
    #[must_use]
    pub fn min(self, query: impl Into<MetricQuery>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Min, query.into(), Some(column.into()))
    }

    /// Aggregates `column` instead of the default one.
    #[must_use]
    pub fn column(mut self, column: impl Into<String>) -> Self {
        if let Some(aggregate) = self.aggregate.as_mut() {
            aggregate.column = Some(column.into());
        }
        self
    }

    /// Buckets on `column` instead of the query's `created_at`.
    #[must_use]
    pub fn date_column(mut self, column: impl Into<String>) -> Self {
        if let Some(aggregate) = self.aggregate.as_mut() {
            aggregate.date_column = Some(column.into());
        }
        self
    }

    /// Sets the bucket unit.
    #[must_use]
    pub const fn unit(mut self, unit: Unit) -> Self {
        self.options.unit = unit;
        self.options.unit_set = true;
        self
    }

    /// One bucket per minute.
    #[must_use]
    pub const fn per_minute(self) -> Self {
        self.unit(Unit::Minute)
    }

    /// One bucket per hour.
    #[must_use]
    pub const fn hourly(self) -> Self {
        self.unit(Unit::Hour)
    }

    /// One bucket per day.
    #[must_use]
    pub const fn daily(self) -> Self {
        self.unit(Unit::Day)
    }

    /// One bucket per ISO week.
    #[must_use]
    pub const fn weekly(self) -> Self {
        self.unit(Unit::Week)
    }

    /// One bucket per month.
    #[must_use]
    pub const fn monthly(self) -> Self {
        self.unit(Unit::Month)
    }

    /// One bucket per year.
    #[must_use]
    pub const fn yearly(self) -> Self {
        self.unit(Unit::Year)
    }

    /// Returns only the buckets with rows, instead of every bucket of the range.
    #[must_use]
    pub const fn without_gap_filling(mut self) -> Self {
        self.options.gap_filling = false;
        self
    }

    /// Splits the trend into one series per value of `column`, under the result's `series`;
    /// `trends` stays the ungrouped trend.
    #[must_use]
    pub fn group_by(mut self, column: impl Into<String>) -> Self {
        self.options.series = Some(column.into());
        self
    }

    fn aggregate(mut self, function: Function, query: MetricQuery, column: Option<String>) -> Self {
        self.aggregate = Some(Aggregate::new(function, query, column));
        self
    }

    pub(crate) async fn calculate(&self) -> Result<MetricResult, MetricsError> {
        let aggregate = self.aggregate.as_ref().ok_or(MetricsError::IncompleteMetric)?;
        Ok(compute::trend(&self.settings, aggregate, &self.options).await?.into())
    }

    pub(crate) fn cache_identity(&self) -> Result<Option<serde_json::Value>, MetricsError> {
        let Some(aggregate) = &self.aggregate else {
            return Ok(None);
        };
        Ok(Some(serde_json::json!([
            aggregate.identity(&[])?,
            {
                "unit": self.options.unit.as_str(),
                "gap_filling": self.options.gap_filling,
                "series": self.options.series,
            }
        ])))
    }
}

/// A value per group of a column, largest first, optionally capped with the rest rolled into
/// one bucket.
///
/// ```ignore
/// let plans = PartitionMetric::new().count(User::query(), "plan").limit(5);
/// ```
#[derive(Clone)]
pub struct PartitionMetric {
    pub(crate) settings: Settings,
    pub(crate) aggregate: Option<Aggregate>,
    pub(crate) group: String,
    pub(crate) limit: Option<usize>,
    pub(crate) other_label: Option<String>,
    pub(crate) labels: Option<LabelResolver>,
}

impl fmt::Debug for PartitionMetric {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PartitionMetric")
            .field("settings", &self.settings)
            .field("aggregate", &self.aggregate)
            .field("group", &self.group)
            .field("limit", &self.limit)
            .field("other_label", &self.other_label)
            .finish_non_exhaustive()
    }
}

impl Default for PartitionMetric {
    fn default() -> Self {
        Self::new()
    }
}

impl PartitionMetric {
    pub(crate) const DEFAULT_NAME: &'static str = "Pending Partition";

    /// A partition with the configured defaults.
    pub fn new() -> Self {
        Self {
            settings: Settings::default(),
            aggregate: None,
            group: String::new(),
            limit: None,
            other_label: None,
            labels: None,
        }
    }

    settings_methods!();
    calculation!(PartitionResult, Partition, "partition");

    /// Counts the rows of each `group` value (or the non-null [`column`](Self::column)).
    #[must_use]
    pub fn count(self, query: impl Into<MetricQuery>, group: impl Into<String>) -> Self {
        self.aggregate(Function::Count, query.into(), group.into(), None)
    }

    /// Sums `column` per `group` value.
    #[must_use]
    pub fn sum(self, query: impl Into<MetricQuery>, group: impl Into<String>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Sum, query.into(), group.into(), Some(column.into()))
    }

    /// Averages `column` per `group` value.
    #[must_use]
    pub fn average(self, query: impl Into<MetricQuery>, group: impl Into<String>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Average, query.into(), group.into(), Some(column.into()))
    }

    /// The largest `column` per `group` value.
    #[must_use]
    pub fn max(self, query: impl Into<MetricQuery>, group: impl Into<String>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Max, query.into(), group.into(), Some(column.into()))
    }

    /// The smallest `column` per `group` value.
    #[must_use]
    pub fn min(self, query: impl Into<MetricQuery>, group: impl Into<String>, column: impl Into<String>) -> Self {
        self.aggregate(Function::Min, query.into(), group.into(), Some(column.into()))
    }

    /// Aggregates `column` instead of the default one.
    #[must_use]
    pub fn column(mut self, column: impl Into<String>) -> Self {
        if let Some(aggregate) = self.aggregate.as_mut() {
            aggregate.column = Some(column.into());
        }
        self
    }

    /// Filters the range on `column` instead of the query's `created_at`.
    #[must_use]
    pub fn date_column(mut self, column: impl Into<String>) -> Self {
        if let Some(aggregate) = self.aggregate.as_mut() {
            aggregate.date_column = Some(column.into());
        }
        self
    }

    /// Keeps the top `limit` groups and rolls the rest into one bucket.
    #[must_use]
    pub const fn limit(mut self, limit: usize) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Labels the rolled-up bucket `label` instead of the configured `Other`.
    #[must_use]
    pub fn other_label(mut self, label: impl Into<String>) -> Self {
        self.other_label = Some(label.into());
        self
    }

    /// Maps each raw group key to a display label, under the result's `labels`.
    #[must_use]
    pub fn label_using(mut self, resolver: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        self.labels = Some(Arc::new(resolver));
        self
    }

    fn aggregate(mut self, function: Function, query: MetricQuery, group: String, column: Option<String>) -> Self {
        self.aggregate = Some(Aggregate::new(function, query, column));
        self.group = group;
        self
    }

    /// The rolled-up bucket's label: the override, else the configured one, translated.
    pub(crate) fn resolved_other_label(&self) -> String {
        self.other_label
            .clone()
            .unwrap_or_else(|| translation::trans(MetricsConfig::current().other_label()))
    }

    pub(crate) async fn calculate(&self) -> Result<MetricResult, MetricsError> {
        let aggregate = self.aggregate.as_ref().ok_or(MetricsError::IncompleteMetric)?;
        let options = PartitionOptions {
            group: self.group.clone(),
            limit: self.limit,
            other_label: self.resolved_other_label(),
        };
        Ok(compute::partition(&self.settings, aggregate, &options).await?.into())
    }

    /// Display labels for a result's keys, resolved on every read (a closure has no identity
    /// to cache on). The rolled-up bucket keeps its own label.
    pub(crate) fn labelled(&self, result: PartitionResult) -> PartitionResult {
        let Some(resolver) = &self.labels else {
            return result;
        };
        let other = self.resolved_other_label();
        let rolled_up = self.limit.is_some_and(|limit| result.partitions().len() > limit);
        let labels = result
            .keys()
            .into_iter()
            .map(|key| {
                let label = if rolled_up && key == other {
                    other.clone()
                } else {
                    resolver(key)
                };
                (key.to_owned(), label)
            })
            .collect();
        result.with_labels(labels)
    }

    pub(crate) fn cache_identity(&self) -> Result<Option<serde_json::Value>, MetricsError> {
        let Some(aggregate) = &self.aggregate else {
            return Ok(None);
        };
        Ok(Some(serde_json::json!([
            aggregate.identity(&[Some(&self.group)])?,
            {
                "limit": self.limit,
                "other": self.limit.map(|_| self.resolved_other_label()),
            }
        ])))
    }
}

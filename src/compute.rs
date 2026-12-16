//! The aggregate SQL and the PHP twin's arithmetic on its rows: value, trend and partition
//! calculations.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use indexmap::IndexMap;
use laravel::db::AssertSqlSafe;
use laravel::db::{self, Builder};
use laravel::time::Timestamp;

use crate::error::MetricsError;
use crate::expression::{QueryExpression, for_driver, reporting_column};
use crate::math::{change_percentage, percentage, round};
use crate::query::{AggregateRow, Group, MetricQuery, Span};
use crate::range::{STORAGE_TIMEZONE, zone};
use crate::settings::Settings;
use crate::{DateRange, Period, Unit, ValueResult};

/// The aggregate a metric runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Function {
    Count,
    Sum,
    Average,
    Max,
    Min,
}

impl Function {
    /// The SQL function.
    pub(crate) const fn sql(self) -> &'static str {
        match self {
            Self::Count => "count",
            Self::Sum => "sum",
            Self::Average => "avg",
            Self::Max => "max",
            Self::Min => "min",
        }
    }
}

/// What a metric aggregates: the function, the query and its columns.
#[derive(Clone, Debug)]
pub(crate) struct Aggregate {
    pub(crate) function: Function,
    pub(crate) query: MetricQuery,
    pub(crate) column: Option<String>,
    pub(crate) date_column: Option<String>,
}

impl Aggregate {
    pub(crate) fn new(function: Function, query: MetricQuery, column: Option<String>) -> Self {
        Self {
            function,
            query,
            column,
            date_column: None,
        }
    }

    pub(crate) fn column(&self) -> String {
        self.column
            .clone()
            .filter(|column| !column.is_empty())
            .unwrap_or_else(|| self.query.key_column().to_owned())
    }

    pub(crate) fn date_column(&self) -> String {
        self.date_column
            .clone()
            .filter(|column| !column.is_empty())
            .unwrap_or_else(|| self.query.created_at_column().to_owned())
    }

    /// What the cache key knows the aggregate by.
    pub(crate) fn identity(&self, extra: &[Option<&str>]) -> Result<serde_json::Value, MetricsError> {
        Ok(serde_json::json!([
            self.function.sql(),
            self.column,
            self.date_column,
            extra,
            self.query.identity()?,
        ]))
    }
}

/// SQL built at run time from identifiers the grammar quoted.
fn raw(sql: String) -> db::Raw {
    db::raw!(AssertSqlSafe(sql))
}

/// The rows whose date column falls inside `bounds`. SQLite compares text: Laravel Rust stores
/// `2026-01-01T09:00:00+00:00`, a DATE column `2026-01-01` and the PHP app or a `CURRENT_TIMESTAMP`
/// default `2026-01-01 09:00:00`, which don't sort against each other. `datetime()` reads them
/// all as `YYYY-MM-DD HH:MM:SS`, compared with whole-second UTC bounds.
fn between(builder: Builder, grammar: &dyn QueryExpression, column: &str, bounds: (Timestamp, Timestamp)) -> Builder {
    let wrapped = grammar.wrap(column);
    let comparable = grammar.comparable(&wrapped);
    if comparable == wrapped {
        return builder.filter(db::col(column).between(bounds.0, bounds.1));
    }
    let text = |at: Timestamp| at.strftime("%Y-%m-%d %H:%M:%S").to_string();
    builder.filter(db::expr(raw(comparable)).between(text(bounds.0), text(bounds.1)))
}

/// `round()` with the metric's precision and mode.
fn rounded(settings: &Settings, value: f64) -> f64 {
    round(value, settings.precision, settings.rounding)
}

/// A value metric's number and, when asked, the comparison.
pub(crate) async fn value(
    settings: &Settings,
    aggregate: &Aggregate,
    comparison: &Comparison,
) -> Result<ValueResult, MetricsError> {
    let settings = &settings.pinned();
    let column = aggregate.column();
    let date_column = aggregate.date_column();

    if settings.range == Period::All {
        return Ok(ValueResult::new(
            single(settings, aggregate, &column, None, &date_column).await?,
        ));
    }

    let range = settings.date_range();
    let bounds = range.storage_bounds(false)?;
    let value = single(settings, aggregate, &column, Some(bounds), &date_column).await?;
    if !comparison.with_change {
        return Ok(ValueResult::new(value));
    }

    let previous_bounds = match comparison.compare_to {
        None => range.storage_bounds(true)?,
        Some(period) => {
            let compared = if period == Period::Custom {
                DateRange::custom(comparison.start.as_deref(), comparison.end.as_deref())
            } else {
                DateRange::new(period)
            };
            compared
                .timezone(settings.timezone.as_deref())
                .at(settings.now)
                .storage_bounds(false)?
        }
    };
    let previous = single(settings, aggregate, &column, Some(previous_bounds), &date_column).await?;
    Ok(ValueResult::compared(
        value,
        previous,
        change_percentage(value, previous, settings.precision, settings.rounding),
    ))
}

/// One aggregate over the query, rounded; no rows count as zero.
async fn single(
    settings: &Settings,
    aggregate: &Aggregate,
    column: &str,
    bounds: Option<(Timestamp, Timestamp)>,
    date_column: &str,
) -> Result<f64, MetricsError> {
    let grammar = for_driver(aggregate.query.driver()?);
    let mut query =
        aggregate
            .query
            .base()
            .select([raw(format!("{}({})", aggregate.function.sql(), grammar.wrap(column))).alias("aggregate")]);
    if let Some(bounds) = bounds {
        query = between(query, grammar, date_column, bounds);
    }
    let row: Option<AggregateRow> = query.first().await?;
    let value = row.and_then(|row| row.group.aggregate).unwrap_or(0.0);
    Ok(rounded(settings, value))
}

/// What a value is compared against.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) with_change: bool,
    pub(crate) compare_to: Option<Period>,
    pub(crate) start: Option<String>,
    pub(crate) end: Option<String>,
}

impl Comparison {
    pub(crate) fn discriminators(&self) -> serde_json::Value {
        serde_json::json!({
            "change": self.with_change,
            "compare": self.compare_to.map(Period::as_str),
            "compare_start": self.start,
            "compare_end": self.end,
        })
    }
}

/// A progress metric's percentage of its target.
pub(crate) fn progress(settings: &Settings, result: &ValueResult, target: f64, avoid: bool) -> crate::ProgressResult {
    let of_target = |value: f64| percentage(value, target, settings.precision, settings.rounding);
    crate::ProgressResult::new(
        result.value(),
        target,
        of_target(result.value()),
        avoid,
        result.previous(),
        result.previous().map(of_target),
        result.change(),
    )
}

/// A trend's options.
#[derive(Clone, Debug)]
pub(crate) struct TrendOptions {
    pub(crate) unit: Unit,
    /// Whether the builder set the unit (else it follows `default_unit`).
    pub(crate) unit_set: bool,
    pub(crate) gap_filling: bool,
    pub(crate) series: Option<String>,
}

/// A trend's buckets, and its series when grouped.
pub(crate) async fn trend(
    settings: &Settings,
    aggregate: &Aggregate,
    options: &TrendOptions,
) -> Result<crate::TrendResult, MetricsError> {
    let settings = &settings.pinned();
    let Some(series_column) = options.series.as_deref() else {
        let mut buckets = buckets(settings, aggregate, options.unit).await?;
        if settings.range == Period::All {
            // Rows without a date have no bucket: an `ALL` trend has no range to drop them.
            buckets.shift_remove("");
            let (Some(first), Some(last)) = (buckets.keys().next(), buckets.keys().last()) else {
                return Ok(crate::TrendResult::default());
            };
            let range = bucket_span(settings, options.unit, first, last)?;
            return Ok(crate::TrendResult::new(
                merge(settings, options, &range, &buckets)?,
                Vec::new(),
            ));
        }
        let range = settings.date_range();
        return Ok(crate::TrendResult::new(
            merge(settings, options, &range, &buckets)?,
            Vec::new(),
        ));
    };

    let mut rows = series_rows(settings, aggregate, options.unit, series_column).await?;
    if settings.range == Period::All {
        rows.retain(|row| row.date.as_deref().is_some_and(|date| !date.is_empty()));
    }

    let mut cells: IndexMap<String, IndexMap<String, Group>> = IndexMap::new();
    for row in &rows {
        let series = row.key.clone().unwrap_or_default();
        let date = row.date.clone().unwrap_or_default();
        let buckets = cells.entry(series).or_default();
        // NULL and '' are two series to the database but one key here: merge their buckets.
        let cell = match buckets.get(&date) {
            Some(existing) => merge_groups(aggregate.function, existing, &row.group),
            None => row.group.clone(),
        };
        buckets.insert(date, cell);
    }

    let range = if settings.range == Period::All {
        let mut dates: Vec<&str> = rows.iter().map(|row| row.date.as_deref().unwrap_or_default()).collect();
        dates.sort_unstable();
        let (Some(first), Some(last)) = (dates.first(), dates.last()) else {
            return Ok(crate::TrendResult::default());
        };
        bucket_span(settings, options.unit, first, last)?
    } else {
        settings.date_range()
    };

    let mut series = Vec::with_capacity(cells.len());
    for (name, buckets) in &cells {
        let values: IndexMap<String, Option<f64>> = buckets
            .iter()
            .map(|(date, group)| (date.clone(), Some(group.aggregate.unwrap_or(0.0))))
            .collect();
        series.push((name.clone(), merge(settings, options, &range, &values)?));
    }

    // The totals are the ungrouped trend over the same range: adding up the series is only
    // right for an unrounded sum or count.
    let mut totals = buckets(settings, aggregate, options.unit).await?;
    if settings.range == Period::All {
        totals.shift_remove("");
    }
    Ok(crate::TrendResult::new(
        merge(settings, options, &range, &totals)?,
        series,
    ))
}

/// The custom range from the first bucket's start to the last bucket's end, read on the
/// reporting clock (an `ALL` trend's axis).
fn bucket_span(settings: &Settings, unit: Unit, first: &str, last: &str) -> Result<DateRange, MetricsError> {
    let text = |datetime: laravel::time::civil::DateTime| datetime.strftime("%Y-%m-%d %H:%M:%S").to_string();
    let start = text(unit.parse(first, false)?);
    let end = text(unit.parse(last, true)?);
    Ok(DateRange::custom(Some(&start), Some(&end))
        .timezone(settings.timezone.as_deref())
        .at(settings.now))
}

/// The buckets with rows, keyed by the SQL bucket key, in the database's order.
async fn buckets(
    settings: &Settings,
    aggregate: &Aggregate,
    unit: Unit,
) -> Result<IndexMap<String, Option<f64>>, MetricsError> {
    let grammar = for_driver(aggregate.query.driver()?);
    let date_column = aggregate.date_column();
    let expression = bucket_expression(settings, aggregate, grammar, unit, &date_column).await?;
    let query = aggregate.query.base().select([
        raw(format!(
            "{}({})",
            aggregate.function.sql(),
            grammar.wrap(&aggregate.column())
        ))
        .alias("aggregate"),
        raw(expression.clone()).alias("aggregate_date"),
    ]);
    let query = ranged(settings, grammar, query, &date_column)?
        .group_by([raw(expression)])
        .order_by(db::col("aggregate_date").asc());

    let rows: Vec<AggregateRow> = query.get().await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.date.unwrap_or_default(), row.group.aggregate))
        .collect())
}

/// The grouped rows of a series trend.
async fn series_rows(
    settings: &Settings,
    aggregate: &Aggregate,
    unit: Unit,
    series: &str,
) -> Result<Vec<AggregateRow>, MetricsError> {
    let grammar = for_driver(aggregate.query.driver()?);
    let date_column = aggregate.date_column();
    let column = grammar.wrap(&aggregate.column());
    let series = grammar.wrap(series);
    let expression = bucket_expression(settings, aggregate, grammar, unit, &date_column).await?;

    let mut selections = vec![
        raw(format!("{}({column})", aggregate.function.sql())).alias("aggregate"),
        raw(expression.clone()).alias("aggregate_date"),
        raw(series.clone()).alias("aggregate_series"),
    ];
    if aggregate.function == Function::Average {
        selections.push(raw(format!("sum({column})")).alias("aggregate_sum"));
        selections.push(raw(format!("count({column})")).alias("aggregate_count"));
    }
    let query = ranged(
        settings,
        grammar,
        aggregate.query.base().select(selections),
        &date_column,
    )?
    .group_by([raw(expression), raw(series)])
    .order_by(db::col("aggregate_date").asc());
    Ok(query.get().await?)
}

/// The query limited to the metric's range, unless it covers everything.
fn ranged(
    settings: &Settings,
    grammar: &dyn QueryExpression,
    query: Builder,
    date_column: &str,
) -> Result<Builder, MetricsError> {
    if settings.range == Period::All {
        return Ok(query);
    }
    Ok(between(
        query,
        grammar,
        date_column,
        settings.date_range().storage_bounds(false)?,
    ))
}

/// The SQL bucket key of the date column, on the reporting clock.
async fn bucket_expression(
    settings: &Settings,
    aggregate: &Aggregate,
    grammar: &dyn QueryExpression,
    unit: Unit,
    date_column: &str,
) -> Result<String, MetricsError> {
    let wrapped = grammar.wrap(date_column);
    let reporting = settings.reporting_timezone();
    if reporting == STORAGE_TIMEZONE {
        return Ok(grammar.to_sql(unit, &wrapped));
    }
    let tz = zone(&reporting)?;

    let span = if settings.range == Period::All {
        stored_span(aggregate, &wrapped).await?
    } else {
        Some(settings.date_range().storage_bounds(false)?)
    };
    let column = match span {
        Some((from, to)) => reporting_column(grammar, &wrapped, &tz, from, to),
        None => wrapped,
    };
    Ok(grammar.to_sql(unit, &column))
}

/// The first and last stored value of the date column, or `None` without rows.
async fn stored_span(aggregate: &Aggregate, wrapped: &str) -> Result<Option<(Timestamp, Timestamp)>, MetricsError> {
    let span: Option<Span> = aggregate
        .query
        .base()
        .select([
            raw(format!("min({wrapped})")).alias("span_start"),
            raw(format!("max({wrapped})")).alias("span_end"),
        ])
        .first()
        .await?;
    Ok(span.and_then(|span| Some((span.start?, span.end?))))
}

/// The most buckets a gap-filled trend generates (per minute: about ten weeks).
pub(crate) const MAX_BUCKETS: usize = 100_000;

/// The buckets on the range's axis: every bucket from the one holding the range's start to the
/// range's end at zero, overwritten by the database's buckets (a key the axis didn't generate
/// stays visible), sorted as strings and rounded. Without gap filling, only the database's
/// buckets, in its order.
fn merge(
    settings: &Settings,
    options: &TrendOptions,
    range: &DateRange,
    buckets: &IndexMap<String, Option<f64>>,
) -> Result<Vec<(String, f64)>, MetricsError> {
    if !options.gap_filling {
        return Ok(buckets
            .iter()
            .map(|(key, value)| (key.clone(), rounded(settings, value.unwrap_or(0.0))))
            .collect());
    }

    let (start, end) = range.current()?;
    let mut dates: BTreeMap<String, f64> = BTreeMap::new();
    let mut step = options.unit.start_of_bucket(&start)?;
    while step <= end {
        // A wide window with a fine unit (a century per minute) would allocate without bound
        // and block the worker: refuse it like an unreadable range.
        if dates.len() >= MAX_BUCKETS {
            return Err(MetricsError::InvalidRange(format!(
                "more than {MAX_BUCKETS} {} buckets",
                options.unit.as_str()
            )));
        }
        dates.insert(options.unit.format(&step), 0.0);
        step = options.unit.step(&step)?;
    }
    for (key, value) in buckets {
        dates.insert(key.clone(), value.unwrap_or(0.0));
    }
    Ok(dates
        .into_iter()
        .map(|(key, value)| (key, rounded(settings, value)))
        .collect())
}

/// A partition's options.
#[derive(Clone)]
pub(crate) struct PartitionOptions {
    pub(crate) group: String,
    pub(crate) limit: Option<usize>,
    pub(crate) other_label: String,
}

/// A partition's groups, largest first, capped to the top `limit` with the rest rolled up.
pub(crate) async fn partition(
    settings: &Settings,
    aggregate: &Aggregate,
    options: &PartitionOptions,
) -> Result<crate::PartitionResult, MetricsError> {
    let settings = &settings.pinned();
    let groups = groups(settings, aggregate, &options.group).await?;
    let round_all = |groups: &[(String, Group)]| -> Vec<(String, f64)> {
        groups
            .iter()
            .map(|(key, group)| (key.clone(), rounded(settings, group.aggregate.unwrap_or(0.0))))
            .collect()
    };

    let Some(limit) = options.limit.filter(|limit| groups.len() > *limit) else {
        return Ok(crate::PartitionResult::new(round_all(&groups), Vec::new()));
    };

    // A real group named like the rolled-up bucket is never one of the top groups: it joins
    // the bucket, so the bucket can't overwrite it.
    let other = &options.other_label;
    let top: Vec<(String, Group)> = groups
        .iter()
        .filter(|(key, _)| key != other)
        .take(limit)
        .cloned()
        .collect();
    let tail: Vec<&Group> = groups
        .iter()
        .filter(|(key, _)| !top.iter().any(|(kept, _)| kept == key))
        .map(|(_, group)| group)
        .collect();

    let mut results = round_all(&top);
    let rolled = rounded(settings, roll_up(aggregate.function, &tail));
    match results.iter_mut().find(|(key, _)| key == other) {
        Some(entry) => entry.1 = rolled,
        None => results.push((other.clone(), rolled)),
    }
    Ok(crate::PartitionResult::new(results, Vec::new()))
}

/// One row per group, largest aggregate first. Without a value column, `count()` counts rows
/// (`count(*)`): counting the group column itself reports 0 for the NULL group.
async fn groups(settings: &Settings, aggregate: &Aggregate, group: &str) -> Result<Vec<(String, Group)>, MetricsError> {
    let driver = aggregate.query.driver()?;
    let grammar = for_driver(driver);
    let group = grammar.wrap(group);
    let value = match aggregate.column.as_deref().filter(|column| !column.is_empty()) {
        Some(column) => grammar.wrap(column),
        None if aggregate.function == Function::Count => "*".to_owned(),
        None => group.clone(),
    };
    // MySQL hands a DATE back as a date-time, so the key would read `2023-03-01 00:00:00`; its own
    // text (PDO's, as PHP reads it) is `2023-03-01`.
    let key = if matches!(driver, db::Driver::MySql | db::Driver::MariaDb) {
        format!("cast({group} as char)")
    } else {
        group
    };

    let mut selections = vec![
        raw(key).alias("aggregate_partition"),
        raw(format!("{}({value})", aggregate.function.sql())).alias("aggregate"),
    ];
    if aggregate.function == Function::Average {
        selections.push(raw(format!("sum({value})")).alias("aggregate_sum"));
        selections.push(raw(format!("count({value})")).alias("aggregate_count"));
    }
    let query = aggregate
        .query
        .base()
        .select(selections)
        .group_by(["aggregate_partition"])
        .order_by(db::col("aggregate").desc());
    let query = ranged(settings, grammar, query, &aggregate.date_column())?;
    let rows: Vec<AggregateRow> = query.get().await?;

    let mut groups: IndexMap<String, Group> = IndexMap::new();
    for row in rows {
        let key = row.key.unwrap_or_default();
        // NULL and '' are two groups to the database but one key here: merge them.
        if let Some(existing) = groups.get(&key) {
            let combined = merge_groups(aggregate.function, existing, &row.group);
            groups.insert(key, combined);
            continue;
        }
        groups.insert(key, row.group);
    }

    let mut groups: Vec<(String, Group)> = groups.into_iter().collect();
    // Ranked here, not only by the SQL: a merged group can outgrow the groups ranked above it, and
    // PostgreSQL sorts a NULL aggregate first where SQLite and MySQL sort it last. A stable sort,
    // largest first, NULL last, keeps the database's order among equals.
    groups.sort_by(|(_, a), (_, b)| match (a.aggregate, b.aggregate) {
        (Some(a), Some(b)) => b.partial_cmp(&a).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    Ok(groups)
}

/// Groups combined with the metric's own aggregate: a sum of sums or counts, the largest
/// maximum, the smallest minimum, or the average weighted by each group's rows.
fn roll_up(function: Function, groups: &[&Group]) -> f64 {
    let values: Vec<f64> = groups.iter().filter_map(|group| group.aggregate).collect();
    match function {
        Function::Max => values.iter().copied().reduce(f64::max).unwrap_or(0.0),
        Function::Min => values.iter().copied().reduce(f64::min).unwrap_or(0.0),
        Function::Average => {
            let sum: f64 = groups.iter().map(|group| group.sum.unwrap_or(0.0)).sum();
            let count: f64 = groups.iter().map(|group| group.count.unwrap_or(0.0)).sum();
            if count > 0.0 { sum / count } else { 0.0 }
        }
        Function::Count | Function::Sum => values.iter().sum(),
    }
}

/// Two rows whose keys collide, combined into one so no row is dropped.
fn merge_groups(function: Function, group: &Group, other: &Group) -> Group {
    let mut merged = group.clone();
    merged.aggregate = Some(roll_up(function, &[group, other]));
    if function == Function::Average {
        merged.sum = Some(group.sum.unwrap_or(0.0) + other.sum.unwrap_or(0.0));
        merged.count = Some(group.count.unwrap_or(0.0) + other.count.unwrap_or(0.0));
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(aggregate: Option<f64>, sum: f64, count: f64) -> Group {
        Group {
            aggregate,
            sum: Some(sum),
            count: Some(count),
        }
    }

    #[test]
    fn groups_roll_up_with_the_metric_aggregate() {
        let a = group(Some(10.0), 20.0, 2.0);
        let b = group(Some(1.0), 3.0, 3.0);
        let empty = group(None, 0.0, 0.0);
        assert!((roll_up(Function::Sum, &[&a, &b, &empty]) - 11.0).abs() < f64::EPSILON);
        assert!((roll_up(Function::Max, &[&a, &b]) - 10.0).abs() < f64::EPSILON);
        assert!((roll_up(Function::Min, &[&a, &b]) - 1.0).abs() < f64::EPSILON);
        assert!((roll_up(Function::Average, &[&a, &b]) - 4.6).abs() < 1e-12);
        assert!(roll_up(Function::Max, &[&empty]).abs() < f64::EPSILON);
        assert!(roll_up(Function::Average, &[&empty]).abs() < f64::EPSILON);

        let merged = merge_groups(Function::Average, &a, &b);
        assert_eq!(merged.sum, Some(23.0));
        assert_eq!(merged.count, Some(5.0));
    }
}

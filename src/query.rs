//! The query a metric aggregates, and the typed reads of its aggregate rows.

use std::fmt;

use laravel::db::{self, AnyRow, Builder, Decode, Driver, FromRow};
use laravel::model::Model;
use laravel::numeric::Decimal;
use laravel::time::{Timestamp, civil};
use laravel_database::db::BuilderInternals;

use crate::error::MetricsError;
use crate::math::string_float;

/// The rows a metric aggregates: a model query (`User::query()`, with its filters) or a table
/// query (`MetricQuery::table(db::table("users"))`).
///
/// A model query's default aggregate column is its qualified key (`users.id`) and its default
/// date column its qualified `created_at`; a table query's are `id` and `created_at`. Any
/// ordering on the query is dropped: it would rank the groups instead of the aggregate.
#[derive(Clone)]
pub struct MetricQuery {
    source: Builder,
    model: Option<&'static str>,
    key: String,
    created_at: String,
}

impl fmt::Debug for MetricQuery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MetricQuery")
            .field("model", &self.model)
            .field("key", &self.key)
            .field("created_at", &self.created_at)
            .finish_non_exhaustive()
    }
}

impl MetricQuery {
    /// A table query, aggregated as it is.
    pub fn table(query: Builder) -> Self {
        Self {
            source: query.unordered(),
            model: None,
            key: "id".to_owned(),
            created_at: "created_at".to_owned(),
        }
    }

    /// The column a metric aggregates when none is given.
    pub fn key_column(&self) -> &str {
        &self.key
    }

    /// The date column a ranged metric filters on when none is given.
    pub fn created_at_column(&self) -> &str {
        &self.created_at
    }

    /// A fresh copy of the query to add the aggregate to.
    pub(crate) fn base(&self) -> Builder {
        self.source.clone()
    }

    /// The driver the query runs on.
    pub(crate) fn driver(&self) -> Result<Driver, MetricsError> {
        Ok(self.source.driver()?)
    }

    /// What the cache key knows the query by: the connection it runs on, its model, SQL and
    /// bindings (the PHP twin's `queryIdentity()`), so two connections never share a result.
    pub(crate) fn identity(&self) -> Result<serde_json::Value, MetricsError> {
        let sql = self.source.to_sql()?;
        let bindings: Vec<String> = sql.bindings().iter().map(|value| format!("{value:?}")).collect();
        Ok(serde_json::json!([self.connection(), self.model, sql.text(), bindings]))
    }

    /// The connection the query runs on: a named one, a handle's name, or the default (or the
    /// `db::using_connection` override) resolved now.
    fn connection(&self) -> String {
        // The framework keeps a query's routing in a hidden field whose type isn't nameable
        // outside it; its `Debug` names the connection (`Named("reporting")`,
        // `Connection(Postgres(Connection { name: "reporting", .. }))`).
        let on = format!("{:?}", self.source.on);
        if on == "Default" {
            format!("Named({:?})", db::manager().default_connection_name())
        } else {
            on
        }
    }
}

impl<M: Model> From<Builder<M>> for MetricQuery {
    /// A model query, read as a derived table named like the model's table so qualified column
    /// names (`users.balance`) keep working.
    fn from(query: Builder<M>) -> Self {
        let table = M::META.table;
        // `db::sub` keeps only the statement, so carry the query's own routing over: the
        // connection it was put on (`.connection(..)`, a relation of a model read elsewhere), or
        // the model's static one.
        let on = query.on.clone();
        let mut source = db::table(db::sub(query.unordered(), table));
        source.on = on;
        if let Some(connection) = M::META.connection
            && format!("{:?}", source.on) == "Default"
        {
            source = source.connection(connection);
        }
        let created_at = M::META.created_at.as_ref().map_or("created_at", |stamp| stamp.name);
        Self {
            source,
            model: Some(M::META.name),
            key: format!("{table}.{}", M::META.key.name()),
            created_at: format!("{table}.{created_at}"),
        }
    }
}

/// A number from an aggregate column, whatever type the driver returns it as (an integer, a
/// float, a decimal or a numeric string); SQL NULL is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Number(pub(crate) Option<f64>);

impl Decode for Number {
    const NULLABLE: bool = true;

    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        if let Ok(value) = row.try_get::<Option<i64>>(index) {
            #[allow(clippy::cast_precision_loss)] // PHP reads the integer as a float too.
            return Ok(Self(value.map(|value| value as f64)));
        }
        if let Ok(value) = row.try_get::<Option<f64>>(index) {
            return Ok(Self(value));
        }
        if let Ok(value) = row.try_get::<Option<Decimal>>(index) {
            return Ok(Self(value.and_then(|value| value.to_string().parse().ok())));
        }
        if let Ok(value) = row.try_get::<Option<String>>(index) {
            return Ok(Self(value.and_then(|value| value.trim().parse().ok())));
        }
        Ok(Self(None))
    }
}

/// A group's key as the PHP twin's array key reads it: text as it is, an integer in decimal, a
/// boolean as `0`/`1`, a float as PHP casts it, a date, time or timestamp as PDO's text
/// (`2023-03-01`, `10:00:00`, `2023-03-01 10:00:00`), JSON as its text, NULL as `''`. A value of
/// any other type (a PostgreSQL enum, say) is an error rather than a silent `''`, which would fold
/// every row into the NULL group: cast such a column to text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GroupKey(pub(crate) String);

impl Decode for GroupKey {
    const NULLABLE: bool = true;

    fn decode(row: &AnyRow, index: usize) -> laravel::Result<Self> {
        let key = if let Ok(value) = row.try_get::<Option<String>>(index) {
            value.unwrap_or_default()
        } else if let Ok(value) = row.try_get::<Option<i64>>(index) {
            value.map_or_else(String::new, |value| value.to_string())
        } else if let Ok(value) = row.try_get::<Option<bool>>(index) {
            value.map_or_else(String::new, |value| if value { "1" } else { "0" }.to_owned())
        } else if let Ok(value) = row.try_get::<Option<f64>>(index) {
            value.map_or_else(String::new, string_float)
        } else if let Ok(value) = row.try_get::<Option<Decimal>>(index) {
            value.map_or_else(String::new, |value| value.to_string())
        } else if let Ok(value) = row.try_get::<Option<Timestamp>>(index) {
            value.map_or_else(String::new, |value| value.strftime("%Y-%m-%d %H:%M:%S").to_string())
        } else if let Ok(value) = row.try_get::<Option<civil::Date>>(index) {
            value.map_or_else(String::new, |value| value.strftime("%Y-%m-%d").to_string())
        } else if let Ok(value) = row.try_get::<Option<civil::DateTime>>(index) {
            value.map_or_else(String::new, |value| value.strftime("%Y-%m-%d %H:%M:%S").to_string())
        } else if let Ok(value) = row.try_get::<Option<civil::Time>>(index) {
            value.map_or_else(String::new, |value| value.strftime("%H:%M:%S").to_string())
        } else if let Ok(value) = row.try_get::<Option<serde_json::Value>>(index) {
            value.map_or_else(String::new, |value| value.to_string())
        } else {
            return Err(laravel::Error::msg(format!(
                "metrics can't read the type of group column {index}; cast it to text"
            )));
        };
        Ok(Self(key))
    }
}

/// One aggregate row: the group or bucket it belongs to, its aggregate and, for an average, the
/// sum and count it was taken over.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Group {
    pub(crate) aggregate: Option<f64>,
    pub(crate) sum: Option<f64>,
    pub(crate) count: Option<f64>,
}

/// A row of `aggregate[, aggregate_sum, aggregate_count]` plus key columns read by name.
pub(crate) struct AggregateRow {
    pub(crate) group: Group,
    pub(crate) date: Option<String>,
    pub(crate) key: Option<String>,
}

impl FromRow for AggregateRow {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        let names = row.column_names();
        let has = |name: &str| names.contains(&name);
        let number = |name: &str| -> laravel::Result<Option<f64>> {
            if has(name) {
                Ok(row.try_get::<Number>(name)?.0)
            } else {
                Ok(None)
            }
        };
        let text = |name: &str| -> laravel::Result<Option<String>> {
            if has(name) {
                Ok(Some(row.try_get::<GroupKey>(name)?.0))
            } else {
                Ok(None)
            }
        };
        Ok(Self {
            group: Group {
                aggregate: number("aggregate")?,
                sum: number("aggregate_sum")?,
                count: number("aggregate_count")?,
            },
            date: text("aggregate_date")?,
            key: text("aggregate_series")?.or(text("aggregate_partition")?),
        })
    }
}

/// The first and last stored value of a date column.
pub(crate) struct Span {
    pub(crate) start: Option<Timestamp>,
    pub(crate) end: Option<Timestamp>,
}

impl FromRow for Span {
    fn from_row(row: &AnyRow) -> laravel::Result<Self> {
        Ok(Self {
            start: row.try_get::<Option<Timestamp>>("span_start").ok().flatten(),
            end: row.try_get::<Option<Timestamp>>("span_end").ok().flatten(),
        })
    }
}

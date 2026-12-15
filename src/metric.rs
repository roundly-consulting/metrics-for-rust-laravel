//! [`Metric`]: any metric, as the registry, the dashboard and the commands hold it.

use std::fmt;
use std::sync::Arc;

use enums_for_rust_laravel::Helpers;
use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};

use crate::actions::CalculateMetric;
use crate::config::MetricsConfig;
use crate::error::MetricsError;
use crate::settings::{Settings, settings_methods};
use crate::{
    DateRange, Envelope, MetricResult, PartitionMetric, PartitionResult, Period, ProgressMetric, ProgressResult,
    RoundingMode, TrendMetric, TrendResult, ValueMetric, ValueResult,
};

/// What a [`Metric::custom`] calculation receives: the metric's resolved range settings.
#[derive(Clone, Debug)]
pub struct MetricScope {
    /// The metric's range, on its reporting clock.
    pub range: DateRange,
    /// The decimal places numbers round to.
    pub precision: i32,
    /// How numbers round.
    pub rounding: RoundingMode,
    /// The registry key, when resolved through the registry.
    pub key: Option<String>,
}

type Calculation = Arc<dyn Fn(MetricScope) -> BoxFuture<'static, Result<MetricResult, MetricsError>> + Send + Sync>;

#[derive(Clone)]
enum Kind {
    Value(ValueMetric),
    Progress(ProgressMetric),
    Trend(TrendMetric),
    Partition(PartitionMetric),
    Custom { settings: Settings, calculate: Calculation },
    Fake { settings: Settings, result: MetricResult },
}

/// Any metric: a typed builder, a [`custom`](Self::custom) calculation, or a fake's canned
/// result. The registry hands these out, and they answer with the same envelope as the typed
/// builders.
#[derive(Clone)]
pub struct Metric(Kind);

impl fmt::Debug for Metric {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Metric")
            .field("kind", &self.kind())
            .field("settings", self.settings())
            .finish_non_exhaustive()
    }
}

impl Metric {
    /// A metric whose result a closure calculates, the PHP twin's `calculate()` on a metric
    /// class. It's cached only under an explicit [`cache_key`](Self::cache_key): a closure has
    /// no identity to derive a key from.
    ///
    /// ```ignore
    /// let metric = Metric::custom(|scope| async move {
    ///     let (start, end) = scope.range.current()?;
    ///     Ok(ValueResult::new(count_between(start, end).await?).into())
    /// });
    /// ```
    pub fn custom<F, Fut>(calculate: F) -> Self
    where
        F: Fn(MetricScope) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<MetricResult, MetricsError>> + Send + 'static,
    {
        Self(Kind::Custom {
            settings: Settings::default(),
            calculate: Arc::new(move |scope| Box::pin(calculate(scope))),
        })
    }

    /// A metric answering with a canned result, never cached (a fake's stand-in).
    pub(crate) fn canned(result: MetricResult) -> Self {
        let settings = Settings {
            cache: Some(false),
            ..Settings::default()
        };
        Self(Kind::Fake { settings, result })
    }

    settings_methods!();

    /// Sets the range from a wire token and optional custom bounds, as a dashboard or the
    /// `metrics:show` command does.
    #[must_use]
    pub fn with_range(mut self, period: Period, start: Option<&str>, end: Option<&str>) -> Self {
        self.settings_mut()
            .set_range(period, start.map(str::to_owned), end.map(str::to_owned));
        self
    }

    /// The kind: `value`, `progress`, `trend`, `partition`, `custom` or `fake`.
    pub const fn kind(&self) -> &'static str {
        match &self.0 {
            Kind::Value(_) => "value",
            Kind::Progress(_) => "progress",
            Kind::Trend(_) => "trend",
            Kind::Partition(_) => "partition",
            Kind::Custom { .. } => "custom",
            Kind::Fake { .. } => "fake",
        }
    }

    /// The name shown in the envelope.
    pub fn display_name(&self) -> String {
        self.settings().display_name(self.default_name())
    }

    /// The result, calculated or restored from the result cache.
    ///
    /// # Errors
    ///
    /// [`MetricsError::IncompleteMetric`] without an aggregate, a range or timezone error, a
    /// database error, or the custom calculation's error.
    pub async fn result(&self) -> Result<MetricResult, MetricsError> {
        CalculateMetric::new().execute(self).await
    }

    /// The result of a value metric.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnexpectedResult`] when the metric calculates another kind, and the
    /// errors of [`result`](Self::result).
    pub async fn value_result(&self) -> Result<ValueResult, MetricsError> {
        match self.result().await? {
            MetricResult::Value(result) => Ok(result),
            other => Err(self.unexpected("value", &other)),
        }
    }

    /// The result of a progress metric.
    ///
    /// # Errors
    ///
    /// As [`value_result`](Self::value_result).
    pub async fn progress_result(&self) -> Result<ProgressResult, MetricsError> {
        match self.result().await? {
            MetricResult::Progress(result) => Ok(result),
            other => Err(self.unexpected("progress", &other)),
        }
    }

    /// The result of a trend metric.
    ///
    /// # Errors
    ///
    /// As [`value_result`](Self::value_result).
    pub async fn trend_result(&self) -> Result<TrendResult, MetricsError> {
        match self.result().await? {
            MetricResult::Trend(result) => Ok(result),
            other => Err(self.unexpected("trend", &other)),
        }
    }

    /// The result of a partition metric.
    ///
    /// # Errors
    ///
    /// As [`value_result`](Self::value_result).
    pub async fn partition_result(&self) -> Result<PartitionResult, MetricsError> {
        match self.result().await? {
            MetricResult::Partition(result) => Ok(result),
            other => Err(self.unexpected("partition", &other)),
        }
    }

    /// The JSON envelope: `{name, description, prefix, suffix, range, result}`.
    ///
    /// # Errors
    ///
    /// As [`result`](Self::result).
    pub async fn to_envelope(&self) -> Result<Envelope, MetricsError> {
        let metric = self.clone().following_config();
        let result = metric.result().await?;
        let settings = metric.settings();
        Ok(Envelope::new(json!({
            "name": self.display_name(),
            "description": settings.description,
            "prefix": settings.prefix,
            "suffix": settings.suffix,
            "range": {
                "current": settings.range.as_str(),
                "available": Value::Object(Period::to_options()),
                "custom": {
                    "start": settings.custom_start,
                    "end": settings.custom_end,
                },
            },
            "result": self.formatted(result.to_array()),
        })))
    }

    fn unexpected(&self, expected: &'static str, actual: &MetricResult) -> MetricsError {
        MetricsError::UnexpectedResult {
            metric: self.display_name(),
            expected,
            actual: actual.kind(),
        }
    }

    /// Adds `formatted` next to the value, the buckets or the groups.
    fn formatted(&self, result: Value) -> Value {
        let Some(formatter) = &self.settings().formatter else {
            return result;
        };
        let Value::Object(mut result) = result else {
            return result;
        };
        let format_map = |map: &Map<String, Value>| {
            Value::Object(
                map.iter()
                    .map(|(key, value)| (key.clone(), Value::String(formatter(php_float(value)))))
                    .collect(),
            )
        };
        let addition = if let Some(value) = result.get("value") {
            Some(Value::String(formatter(php_float(value))))
        } else if let Some(Value::Object(trends)) = result.get("trends") {
            Some(format_map(trends))
        } else if let Some(Value::Object(partitions)) = result.get("partitions") {
            Some(format_map(partitions))
        } else {
            None
        };
        if let Some(addition) = addition {
            result.insert("formatted".to_owned(), addition);
        }
        Value::Object(result)
    }

    pub(crate) fn settings(&self) -> &Settings {
        match &self.0 {
            Kind::Value(metric) => &metric.settings,
            Kind::Progress(metric) => &metric.settings,
            Kind::Trend(metric) => &metric.settings,
            Kind::Partition(metric) => &metric.settings,
            Kind::Custom { settings, .. } | Kind::Fake { settings, .. } => settings,
        }
    }

    pub(crate) fn settings_mut(&mut self) -> &mut Settings {
        match &mut self.0 {
            Kind::Value(metric) => &mut metric.settings,
            Kind::Progress(metric) => &mut metric.settings,
            Kind::Trend(metric) => &mut metric.settings,
            Kind::Partition(metric) => &mut metric.settings,
            Kind::Custom { settings, .. } | Kind::Fake { settings, .. } => settings,
        }
    }

    const fn default_name(&self) -> &'static str {
        match &self.0 {
            Kind::Value(_) => ValueMetric::DEFAULT_NAME,
            Kind::Progress(_) => ProgressMetric::DEFAULT_NAME,
            Kind::Trend(_) => TrendMetric::DEFAULT_NAME,
            Kind::Partition(_) => PartitionMetric::DEFAULT_NAME,
            Kind::Custom { .. } => "Metric",
            Kind::Fake { .. } => "Fake Metric",
        }
    }

    /// The metric with the running application's defaults for what its builder didn't set
    /// (`default_range`, `precision`, a trend's `default_unit`).
    pub(crate) fn following_config(mut self) -> Self {
        let config = MetricsConfig::current();
        self.settings_mut().follow_config(&config);
        if let Kind::Trend(trend) = &mut self.0
            && !trend.options.unit_set
        {
            trend.options.unit = config.default_unit;
        }
        self
    }

    /// Tags the metric with the registry key it was resolved under.
    pub(crate) fn with_key(mut self, key: &str) -> Self {
        self.settings_mut().key = Some(key.to_owned());
        self
    }

    /// Takes on the presentation and the range of the registered metric a canned stand-in
    /// replaces.
    pub(crate) fn standing_in_for(mut self, registered: &Self) -> Self {
        let name = registered.display_name();
        let source = registered.settings().clone();
        let settings = self.settings_mut();
        settings.name = Some(name);
        settings.description = source.description;
        settings.prefix = source.prefix;
        settings.suffix = source.suffix;
        settings.formatter = source.formatter;
        // The window too, so the envelope's `range` and `current_range()` match the real one.
        settings.range = source.range;
        settings.custom_start = source.custom_start;
        settings.custom_end = source.custom_end;
        settings.timezone = source.timezone;
        settings.from_config.range = source.from_config.range;
        self
    }

    pub(crate) const fn is_canned(&self) -> bool {
        matches!(self.0, Kind::Fake { .. })
    }

    /// Calculates the result, without the cache.
    pub(crate) async fn calculate(&self) -> Result<MetricResult, MetricsError> {
        match &self.0 {
            Kind::Value(metric) => metric.calculate().await,
            Kind::Progress(metric) => metric.calculate().await,
            Kind::Trend(metric) => metric.calculate().await,
            Kind::Partition(metric) => metric.calculate().await,
            Kind::Custom { settings, calculate } => {
                calculate(MetricScope {
                    range: settings.pinned().date_range(),
                    precision: settings.precision,
                    rounding: settings.rounding,
                    key: settings.key.clone(),
                })
                .await
            }
            Kind::Fake { result, .. } => Ok(result.clone()),
        }
    }

    /// Presentation applied after the cache: a partition's labels.
    pub(crate) fn finish(&self, result: MetricResult) -> MetricResult {
        match (&self.0, result) {
            (Kind::Partition(metric), MetricResult::Partition(result)) => {
                MetricResult::Partition(metric.labelled(result))
            }
            (_, result) => result,
        }
    }

    /// What the cache key knows the metric by, or `None` when it has no stable identity.
    pub(crate) fn cache_identity(&self) -> Result<Option<Value>, MetricsError> {
        match &self.0 {
            Kind::Value(metric) => metric.cache_identity(),
            Kind::Progress(metric) => metric.cache_identity(),
            Kind::Trend(metric) => metric.cache_identity(),
            Kind::Partition(metric) => metric.cache_identity(),
            Kind::Custom { .. } | Kind::Fake { .. } => Ok(None),
        }
    }

    /// The scope a metric's cached results are forgotten under: its registry key, or its kind
    /// when it was built ad hoc.
    pub(crate) fn cache_scope(&self) -> String {
        self.settings().key.clone().unwrap_or_else(|| self.kind().to_owned())
    }
}

/// PHP's `(float)` cast of a JSON value.
fn php_float(value: &Value) -> f64 {
    match value {
        Value::Number(number) => number.as_f64().unwrap_or(0.0),
        Value::Bool(flag) => f64::from(u8::from(*flag)),
        Value::String(text) => leading_number(text),
        Value::Array(items) => f64::from(u8::from(!items.is_empty())),
        Value::Object(_) => 1.0,
        Value::Null => 0.0,
    }
}

/// The number a string starts with, as PHP reads it (`"12abc"` is 12).
fn leading_number(text: &str) -> f64 {
    let text = text.trim_start();
    (1..=text.len())
        .rev()
        .filter(|end| text.is_char_boundary(*end))
        .find_map(|end| text[..end].parse::<f64>().ok().filter(|value| value.is_finite()))
        .unwrap_or(0.0)
}

impl From<ValueMetric> for Metric {
    fn from(metric: ValueMetric) -> Self {
        Self(Kind::Value(metric))
    }
}

impl From<ProgressMetric> for Metric {
    fn from(metric: ProgressMetric) -> Self {
        Self(Kind::Progress(metric))
    }
}

impl From<TrendMetric> for Metric {
    fn from(metric: TrendMetric) -> Self {
        Self(Kind::Trend(metric))
    }
}

impl From<PartitionMetric> for Metric {
    fn from(metric: PartitionMetric) -> Self {
        Self(Kind::Partition(metric))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_cast_like_php() {
        assert!((leading_number("12abc") - 12.0).abs() < f64::EPSILON);
        assert!(leading_number("abc").abs() < f64::EPSILON);
        assert!((php_float(&json!(true)) - 1.0).abs() < f64::EPSILON);
        assert!(php_float(&Value::Null).abs() < f64::EPSILON);
    }
}

//! What a metric calculates: one result type per kind, each with the PHP twin's array shape.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A single number, optionally with the previous period's value and the percentage change.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ValueResult {
    value: f64,
    previous: Option<f64>,
    change: Option<f64>,
}

impl ValueResult {
    /// A value without a comparison.
    pub const fn new(value: f64) -> Self {
        Self {
            value,
            previous: None,
            change: None,
        }
    }

    /// A value compared with the previous one, `change` percent apart.
    pub const fn compared(value: f64, previous: f64, change: f64) -> Self {
        Self {
            value,
            previous: Some(previous),
            change: Some(change),
        }
    }

    /// The value.
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// The previous period's value, when a comparison was requested.
    pub const fn previous(&self) -> Option<f64> {
        self.previous
    }

    /// The percentage change against the previous value, when a comparison was requested.
    pub const fn change(&self) -> Option<f64> {
        self.change
    }

    /// Whether the value rose against the previous one; false without a comparison.
    pub fn is_increase(&self) -> bool {
        self.previous.is_some_and(|previous| self.value > previous)
    }

    /// The PHP twin's `toArray()`.
    pub fn to_array(&self) -> Value {
        json!({
            "value": self.value,
            "previous": self.previous,
            "change": {
                "percentage": self.change,
                "is_increase": self.previous.map(|_| self.is_increase()),
            },
        })
    }
}

/// A value measured against a target.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProgressResult {
    value: f64,
    target: f64,
    progress: f64,
    avoid: bool,
    previous: Option<f64>,
    previous_progress: Option<f64>,
    change: Option<f64>,
}

impl ProgressResult {
    /// A progress result from its parts.
    #[allow(clippy::too_many_arguments)] // The PHP twin's constructor.
    pub const fn new(
        value: f64,
        target: f64,
        progress: f64,
        avoid: bool,
        previous: Option<f64>,
        previous_progress: Option<f64>,
        change: Option<f64>,
    ) -> Self {
        Self {
            value,
            target,
            progress,
            avoid,
            previous,
            previous_progress,
            change,
        }
    }

    /// The value.
    pub const fn value(&self) -> f64 {
        self.value
    }

    /// The target.
    pub const fn target(&self) -> f64 {
        self.target
    }

    /// The value as a percentage of the target.
    pub const fn progress(&self) -> f64 {
        self.progress
    }

    /// Whether the target is a ceiling to stay under rather than a goal to reach.
    pub const fn avoid(&self) -> bool {
        self.avoid
    }

    /// The previous period's value, when a comparison was requested.
    pub const fn previous(&self) -> Option<f64> {
        self.previous
    }

    /// The previous period's progress, when a comparison was requested.
    pub const fn previous_progress(&self) -> Option<f64> {
        self.previous_progress
    }

    /// The percentage change of the value, when a comparison was requested.
    pub const fn change(&self) -> Option<f64> {
        self.change
    }

    /// Whether the value rose against the previous one; false without a comparison.
    pub fn is_increase(&self) -> bool {
        self.previous.is_some_and(|previous| self.value > previous)
    }

    /// The PHP twin's `toArray()`.
    pub fn to_array(&self) -> Value {
        json!({
            "value": self.value,
            "progress": self.progress,
            "previous": self.previous,
            "previous_progress": self.previous_progress,
            "target": self.target,
            "avoid": self.avoid,
            "change": {
                "percentage": self.change,
                "is_increase": self.previous.map(|_| self.is_increase()),
                "progress": self.previous_progress.map(|previous| self.progress - previous),
                "value": self.previous.map(|previous| self.value - previous),
            },
        })
    }
}

/// Buckets over time, and per series when the trend is grouped.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrendResult {
    trends: Vec<(String, f64)>,
    series: Vec<(String, Vec<(String, f64)>)>,
}

impl TrendResult {
    /// A trend from its buckets and series.
    pub const fn new(trends: Vec<(String, f64)>, series: Vec<(String, Vec<(String, f64)>)>) -> Self {
        Self { trends, series }
    }

    /// The buckets, keyed by [`Unit::format`](crate::Unit::format).
    pub fn trends(&self) -> &[(String, f64)] {
        &self.trends
    }

    /// The buckets of each series, when the trend is grouped.
    pub fn series(&self) -> &[(String, Vec<(String, f64)>)] {
        &self.series
    }

    /// The bucket keys.
    pub fn labels(&self) -> Vec<&str> {
        self.trends.iter().map(|(key, _)| key.as_str()).collect()
    }

    /// The bucket values.
    pub fn values(&self) -> Vec<f64> {
        self.trends.iter().map(|(_, value)| *value).collect()
    }

    /// The PHP twin's `toArray()`.
    pub fn to_array(&self) -> Value {
        let mut data = Map::new();
        data.insert("trends".to_owned(), object(&self.trends));
        if !self.series.is_empty() {
            data.insert(
                "series".to_owned(),
                Value::Object(
                    self.series
                        .iter()
                        .map(|(name, buckets)| (name.clone(), object(buckets)))
                        .collect(),
                ),
            );
        }
        Value::Object(data)
    }
}

/// A value per group, largest first, with display labels when a label resolver is set.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PartitionResult {
    partitions: Vec<(String, f64)>,
    labels: Vec<(String, String)>,
}

impl PartitionResult {
    /// A partition from its groups and labels.
    pub const fn new(partitions: Vec<(String, f64)>, labels: Vec<(String, String)>) -> Self {
        Self { partitions, labels }
    }

    /// The groups, keyed by the raw group value (NULL and `''` share the key `''`).
    pub fn partitions(&self) -> &[(String, f64)] {
        &self.partitions
    }

    /// The display labels: the resolved ones when a label resolver is set, the raw keys
    /// otherwise.
    pub fn labels(&self) -> Vec<&str> {
        if self.labels.is_empty() {
            return self.keys();
        }
        self.labels.iter().map(|(_, label)| label.as_str()).collect()
    }

    /// The raw group keys.
    pub fn keys(&self) -> Vec<&str> {
        self.partitions.iter().map(|(key, _)| key.as_str()).collect()
    }

    /// The group values.
    pub fn values(&self) -> Vec<f64> {
        self.partitions.iter().map(|(_, value)| *value).collect()
    }

    /// The PHP twin's `toArray()`.
    pub fn to_array(&self) -> Value {
        let mut data = Map::new();
        data.insert("partitions".to_owned(), object(&self.partitions));
        if !self.labels.is_empty() {
            data.insert(
                "labels".to_owned(),
                Value::Object(
                    self.labels
                        .iter()
                        .map(|(key, label)| (key.clone(), Value::String(label.clone())))
                        .collect(),
                ),
            );
        }
        Value::Object(data)
    }

    pub(crate) fn with_labels(&self, labels: Vec<(String, String)>) -> Self {
        Self {
            partitions: self.partitions.clone(),
            labels,
        }
    }
}

/// A calculated result of any kind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum MetricResult {
    /// A value metric's.
    Value(ValueResult),
    /// A progress metric's.
    Progress(ProgressResult),
    /// A trend metric's.
    Trend(TrendResult),
    /// A partition metric's.
    Partition(PartitionResult),
    /// A canned result's raw shape (a fake's).
    Raw(Map<String, Value>),
}

impl MetricResult {
    /// The kind, as error messages and the cache name it: `value`, `progress`, `trend`,
    /// `partition` or `raw`.
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Value(_) => "value",
            Self::Progress(_) => "progress",
            Self::Trend(_) => "trend",
            Self::Partition(_) => "partition",
            Self::Raw(_) => "raw",
        }
    }

    /// The PHP twin's `toArray()`.
    pub fn to_array(&self) -> Value {
        match self {
            Self::Value(result) => result.to_array(),
            Self::Progress(result) => result.to_array(),
            Self::Trend(result) => result.to_array(),
            Self::Partition(result) => result.to_array(),
            Self::Raw(result) => Value::Object(result.clone()),
        }
    }
}

impl From<ValueResult> for MetricResult {
    fn from(result: ValueResult) -> Self {
        Self::Value(result)
    }
}

impl From<ProgressResult> for MetricResult {
    fn from(result: ProgressResult) -> Self {
        Self::Progress(result)
    }
}

impl From<TrendResult> for MetricResult {
    fn from(result: TrendResult) -> Self {
        Self::Trend(result)
    }
}

impl From<PartitionResult> for MetricResult {
    fn from(result: PartitionResult) -> Self {
        Self::Partition(result)
    }
}

fn object(entries: &[(String, f64)]) -> Value {
    Value::Object(
        entries
            .iter()
            .map(|(key, value)| (key.clone(), json!(*value)))
            .collect(),
    )
}

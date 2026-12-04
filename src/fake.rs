use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use indexmap::IndexMap;
use package_toolkit_for_rust_laravel::async_trait;
use serde_json::{Map, Value};

use crate::actions::{CalculateMetric, ResolveMetric};
use crate::error::MetricsError;
use crate::{
    Dashboard, Metric, MetricRegistry, MetricResult, MetricsApi, PartitionMetric, PartitionResult, ProgressMetric,
    ProgressResult, Registration, TrendMetric, TrendResult, ValueMetric, ValueResult,
};

/// A canned answer for a faked key: a number (a value result), any result, a metric (run as it
/// is, never cached) or a raw result shape.
#[derive(Clone, Debug)]
pub struct Canned(Metric);

impl From<f64> for Canned {
    fn from(value: f64) -> Self {
        Self::from(ValueResult::new(value))
    }
}

impl From<i64> for Canned {
    #[allow(clippy::cast_precision_loss)] // PHP reads the integer as a float too.
    fn from(value: i64) -> Self {
        Self::from(ValueResult::new(value as f64))
    }
}

impl From<MetricResult> for Canned {
    fn from(result: MetricResult) -> Self {
        Self(Metric::canned(result))
    }
}

impl From<Metric> for Canned {
    fn from(metric: Metric) -> Self {
        Self(metric.dont_cache())
    }
}

impl From<Value> for Canned {
    /// An object is the raw result; anything else is `{"value": …}`.
    fn from(value: Value) -> Self {
        let raw = match value {
            Value::Object(map) => map,
            other => Map::from_iter([("value".to_owned(), other)]),
        };
        Self::from(MetricResult::Raw(raw))
    }
}

macro_rules! canned_result {
    ($($result:ty),+) => {$(
        impl From<$result> for Canned {
            fn from(result: $result) -> Self {
                Self::from(MetricResult::from(result))
            }
        }
    )+};
}

canned_result!(ValueResult, ProgressResult, TrendResult, PartitionResult);

macro_rules! canned_metric {
    ($($builder:ty),+) => {$(
        impl From<$builder> for Canned {
            fn from(metric: $builder) -> Self {
                Self::from(Metric::from(metric))
            }
        }
    )+};
}

canned_metric!(ValueMetric, ProgressMetric, TrendMetric, PartitionMetric);

#[derive(Debug, Default)]
struct State {
    registry: MetricRegistry,
    canned: Mutex<IndexMap<String, Metric>>,
    resolved: Mutex<IndexMap<String, usize>>,
    forgotten: Mutex<Vec<String>>,
    flushes: AtomicUsize,
}

/// A recording stand-in for the package's API in host tests. It keeps the registry it's given,
/// answers canned keys with canned results, records every resolution, and records cache
/// invalidation without touching the cache.
///
/// ```ignore
/// let fake = MetricsFake::keeping(metrics().await?.registry()).with("users", 42);
/// app.swap_as(Arc::new(fake.clone()) as Arc<dyn MetricsApi>);
/// // … run the code under test …
/// fake.assert_resolved("users", Some(1));
/// ```
#[derive(Debug, Clone, Default)]
pub struct MetricsFake {
    state: Arc<State>,
}

impl MetricsFake {
    /// A fake with an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// A fake that keeps every metric of `registry` (the real manager's, from
    /// [`MetricsApi::registry`]).
    pub fn keeping(registry: MetricRegistry) -> Self {
        Self {
            state: Arc::new(State {
                registry,
                ..State::default()
            }),
        }
    }

    /// Answers `key` with `canned`.
    #[must_use]
    pub fn with(self, key: impl Into<String>, canned: impl Into<Canned>) -> Self {
        lock(&self.state.canned).insert(key.into(), canned.into().0);
        self
    }

    /// How many times `key` was resolved.
    pub fn resolved(&self, key: &str) -> usize {
        lock(&self.state.resolved).get(key).copied().unwrap_or(0)
    }

    /// Asserts `key` was resolved, `times` times when given.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_resolved(&self, key: &str, times: Option<usize>) {
        let count = self.resolved(key);
        assert!(count > 0, "Expected metric [{key}] to be resolved, but it was not.");
        if let Some(times) = times {
            assert_eq!(
                times, count,
                "Expected metric [{key}] to be resolved {times} time(s), but it was resolved {count} time(s)."
            );
        }
    }

    /// Asserts `key` was resolved exactly `times` times.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_resolved_times(&self, key: &str, times: usize) {
        self.assert_resolved(key, Some(times));
    }

    /// Asserts `key` was never resolved.
    ///
    /// # Panics
    ///
    /// When it was.
    #[track_caller]
    pub fn assert_not_resolved(&self, key: &str) {
        assert_eq!(
            0,
            self.resolved(key),
            "Expected metric [{key}] not to be resolved, but it was."
        );
    }

    /// Asserts nothing was resolved.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_resolved(&self) {
        assert!(
            lock(&self.state.resolved).is_empty(),
            "Expected no metrics to be resolved, but some were."
        );
    }

    /// Asserts the cached results of `key` were forgotten: a registry key, or an ad-hoc
    /// metric's kind.
    ///
    /// # Panics
    ///
    /// When they weren't.
    #[track_caller]
    pub fn assert_forgotten(&self, key: &str) {
        assert!(
            lock(&self.state.forgotten).iter().any(|forgotten| forgotten == key),
            "Expected the cached results of metric [{key}] to be forgotten, but they were not."
        );
    }

    /// Asserts the cached results of `key` weren't forgotten.
    ///
    /// # Panics
    ///
    /// When they were.
    #[track_caller]
    pub fn assert_not_forgotten(&self, key: &str) {
        assert!(
            !lock(&self.state.forgotten).iter().any(|forgotten| forgotten == key),
            "Expected the cached results of metric [{key}] not to be forgotten, but they were."
        );
    }

    /// Asserts nothing was forgotten.
    ///
    /// # Panics
    ///
    /// When something was.
    #[track_caller]
    pub fn assert_nothing_forgotten(&self) {
        assert!(
            lock(&self.state.forgotten).is_empty(),
            "Expected no cached metric results to be forgotten, but some were."
        );
    }

    /// Asserts the result cache was flushed.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    #[track_caller]
    pub fn assert_cache_flushed(&self) {
        assert!(
            self.state.flushes.load(Ordering::SeqCst) > 0,
            "Expected the metric result cache to be flushed, but it was not."
        );
    }

    /// Asserts the result cache wasn't flushed.
    ///
    /// # Panics
    ///
    /// When it was.
    #[track_caller]
    pub fn assert_cache_not_flushed(&self) {
        assert_eq!(
            0,
            self.state.flushes.load(Ordering::SeqCst),
            "Expected the metric result cache not to be flushed, but it was."
        );
    }

    fn resolve(&self, key: &str) -> Result<Metric, MetricsError> {
        *lock(&self.state.resolved).entry(key.to_owned()).or_insert(0) += 1;

        let canned = lock(&self.state.canned).get(key).cloned();
        let Some(canned) = canned else {
            return ResolveMetric::new(self.state.registry.clone()).execute(key);
        };
        let canned = canned.with_key(key);
        if !canned.is_canned() {
            return Ok(canned);
        }
        // Dressed as the registered metric, so a dashboard shows it as it would show the real
        // one; a registration that can't be resolved leaves it bare.
        match ResolveMetric::new(self.state.registry.clone()).execute(key) {
            Ok(registered) => Ok(canned.standing_in_for(&registered)),
            Err(_) => Ok(canned),
        }
    }
}

#[async_trait]
impl MetricsApi for MetricsFake {
    fn register(&self, key: &str, metric: Registration) {
        self.state.registry.register(key, metric);
    }

    fn unregister(&self, key: &str) {
        lock(&self.state.canned).shift_remove(key);
        self.state.registry.unregister(key);
    }

    fn get(&self, key: &str) -> Result<Metric, MetricsError> {
        self.resolve(key)
    }

    fn has(&self, key: &str) -> bool {
        lock(&self.state.canned).contains_key(key) || self.state.registry.has(key)
    }

    fn keys(&self) -> Vec<String> {
        let mut keys = self.state.registry.keys();
        for key in lock(&self.state.canned).keys() {
            if !keys.contains(key) {
                keys.push(key.clone());
            }
        }
        keys
    }

    fn all(&self) -> Result<Vec<(String, Metric)>, MetricsError> {
        self.keys()
            .into_iter()
            .map(|key| self.resolve(&key).map(|metric| (key, metric)))
            .collect()
    }

    fn dashboard(&self, keys: &[&str]) -> Dashboard {
        let fake = self.clone();
        Dashboard::new(keys, Arc::new(move |key: &str| fake.resolve(key)))
    }

    async fn calculate(&self, metric: &Metric) -> Result<MetricResult, MetricsError> {
        CalculateMetric::new().execute(metric).await
    }

    async fn forget(&self, key: &str) -> Result<(), MetricsError> {
        if !self.has(key) {
            return Err(MetricsError::UnknownMetric(key.to_owned()));
        }
        lock(&self.state.forgotten).push(key.to_owned());
        Ok(())
    }

    async fn forget_metric(&self, metric: &Metric) -> Result<(), MetricsError> {
        lock(&self.state.forgotten).push(metric.cache_scope());
        Ok(())
    }

    async fn flush_cache(&self) -> Result<(), MetricsError> {
        self.state.flushes.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    fn registry(&self) -> MetricRegistry {
        self.state.registry.clone()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

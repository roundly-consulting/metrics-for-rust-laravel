use package_toolkit_for_rust_laravel::async_trait;

use crate::error::MetricsError;
use crate::{
    Dashboard, Metric, MetricRegistry, MetricResult, PartitionMetric, ProgressMetric, Registration, TrendMetric,
    ValueMetric,
};

/// Everything the package offers an application: the metric registry, the ad-hoc builders and
/// the result cache.
#[async_trait]
pub trait MetricsApi: Send + Sync {
    /// Registers `metric` under `key`: a template (copied on every resolution) or a
    /// [`Registration::factory`].
    fn register(&self, key: &str, metric: Registration);

    /// Removes `key` from the registry; removing an unknown key does nothing.
    fn unregister(&self, key: &str);

    /// A fresh copy of the metric registered under `key`, tagged with it.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnknownMetric`] when nothing is registered under it.
    fn get(&self, key: &str) -> Result<Metric, MetricsError>;

    /// Whether `key` is registered.
    fn has(&self, key: &str) -> bool;

    /// Every registered key, without resolving the metrics.
    fn keys(&self) -> Vec<String>;

    /// Every registered metric, resolved.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    fn all(&self) -> Result<Vec<(String, Metric)>, MetricsError>;

    /// Many registered metrics resolved into one keyed envelope, sharing a range.
    fn dashboard(&self, keys: &[&str]) -> Dashboard;

    /// A new value metric.
    fn value(&self) -> ValueMetric {
        ValueMetric::new()
    }

    /// A new trend metric.
    fn trend(&self) -> TrendMetric {
        TrendMetric::new()
    }

    /// A new progress metric.
    fn progress(&self) -> ProgressMetric {
        ProgressMetric::new()
    }

    /// A new partition metric.
    fn partition(&self) -> PartitionMetric {
        PartitionMetric::new()
    }

    /// The result of `metric`, calculated or restored from the result cache.
    ///
    /// # Errors
    ///
    /// The metric's calculation errors.
    async fn calculate(&self, metric: &Metric) -> Result<MetricResult, MetricsError>;

    /// Forgets every cached result of the metric registered under `key`.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnknownMetric`] for a key that isn't registered, or a cache error.
    async fn forget(&self, key: &str) -> Result<(), MetricsError>;

    /// Forgets every cached result of `metric`: of its key, or of every ad-hoc metric of its
    /// kind.
    ///
    /// # Errors
    ///
    /// A cache error.
    async fn forget_metric(&self, metric: &Metric) -> Result<(), MetricsError>;

    /// Forgets every cached metric result.
    ///
    /// # Errors
    ///
    /// A cache error.
    async fn flush_cache(&self) -> Result<(), MetricsError>;

    /// The registry (shared: registering through it registers here).
    fn registry(&self) -> MetricRegistry;
}

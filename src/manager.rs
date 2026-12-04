use std::sync::Arc;

use package_toolkit_for_rust_laravel::async_trait;

use crate::actions::{CalculateMetric, FlushMetricCache, ForgetMetric, ResolveMetric};
use crate::error::MetricsError;
use crate::{Dashboard, Metric, MetricRegistry, MetricResult, MetricsApi, Registration};

/// The package's API over a registry: thin methods that run an action each.
#[derive(Debug, Clone, Default)]
pub struct MetricsManager {
    registry: MetricRegistry,
}

impl MetricsManager {
    /// A manager over `registry`.
    pub const fn new(registry: MetricRegistry) -> Self {
        Self { registry }
    }
}

#[async_trait]
impl MetricsApi for MetricsManager {
    fn register(&self, key: &str, metric: Registration) {
        self.registry.register(key, metric);
    }

    fn unregister(&self, key: &str) {
        self.registry.unregister(key);
    }

    fn get(&self, key: &str) -> Result<Metric, MetricsError> {
        ResolveMetric::new(self.registry.clone()).execute(key)
    }

    fn has(&self, key: &str) -> bool {
        self.registry.has(key)
    }

    fn keys(&self) -> Vec<String> {
        self.registry.keys()
    }

    fn all(&self) -> Result<Vec<(String, Metric)>, MetricsError> {
        self.keys()
            .into_iter()
            .map(|key| self.get(&key).map(|metric| (key, metric)))
            .collect()
    }

    fn dashboard(&self, keys: &[&str]) -> Dashboard {
        let resolve = ResolveMetric::new(self.registry.clone());
        Dashboard::new(keys, Arc::new(move |key: &str| resolve.execute(key)))
    }

    async fn calculate(&self, metric: &Metric) -> Result<MetricResult, MetricsError> {
        CalculateMetric::new().execute(metric).await
    }

    async fn forget(&self, key: &str) -> Result<(), MetricsError> {
        if !self.has(key) {
            return Err(MetricsError::UnknownMetric(key.to_owned()));
        }
        ForgetMetric::new().execute(key).await
    }

    async fn forget_metric(&self, metric: &Metric) -> Result<(), MetricsError> {
        ForgetMetric::new().execute(&metric.cache_scope()).await
    }

    async fn flush_cache(&self) -> Result<(), MetricsError> {
        FlushMetricCache::new().execute().await
    }

    fn registry(&self) -> MetricRegistry {
        self.registry.clone()
    }
}

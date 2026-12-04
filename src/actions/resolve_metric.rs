use crate::error::MetricsError;
use crate::{Metric, MetricRegistry};

/// Resolves a registered metric, tagged with its key. Every call returns a new metric — a
/// registered template is copied, a factory runs again — so configuring it never changes what
/// the next call returns.
#[derive(Debug, Clone)]
pub struct ResolveMetric {
    registry: MetricRegistry,
}

impl ResolveMetric {
    /// The action over `registry`.
    pub const fn new(registry: MetricRegistry) -> Self {
        Self { registry }
    }

    /// The metric registered under `key`.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnknownMetric`] when nothing is registered under it.
    pub fn execute(&self, key: &str) -> Result<Metric, MetricsError> {
        self.registry
            .build(key)
            .map(|metric| metric.with_key(key))
            .ok_or_else(|| MetricsError::UnknownMetric(key.to_owned()))
    }
}

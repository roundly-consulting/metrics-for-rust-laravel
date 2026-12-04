use crate::cache::ResultCache;
use crate::error::MetricsError;

/// Forgets every cached metric result, on any cache store.
#[derive(Debug, Clone, Copy, Default)]
pub struct FlushMetricCache;

impl FlushMetricCache {
    /// The action.
    pub const fn new() -> Self {
        Self
    }

    /// Flushes the result cache.
    ///
    /// # Errors
    ///
    /// A cache error.
    pub async fn execute(&self) -> Result<(), MetricsError> {
        ResultCache::new()?.flush().await
    }
}

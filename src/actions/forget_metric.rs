use crate::cache::ResultCache;
use crate::error::MetricsError;

/// Forgets every cached result of one scope — a registry key, or an ad-hoc metric's kind — under
/// every range, timezone and option it was cached with.
#[derive(Debug, Clone, Copy, Default)]
pub struct ForgetMetric;

impl ForgetMetric {
    /// The action.
    pub const fn new() -> Self {
        Self
    }

    /// Forgets `scope`.
    ///
    /// # Errors
    ///
    /// A cache error.
    pub async fn execute(&self, scope: &str) -> Result<(), MetricsError> {
        ResultCache::new()?.forget(scope).await
    }
}

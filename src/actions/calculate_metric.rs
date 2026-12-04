use std::time::Instant;

use crate::cache::ResultCache;
use crate::config::MetricsConfig;
use crate::error::MetricsError;
use crate::{Metric, MetricCalculated, MetricResult};

/// Resolves a metric's result: from the result cache when caching is on and the entry is
/// current, calculated otherwise. Dispatches [`MetricCalculated`] either way.
#[derive(Debug, Clone, Copy, Default)]
pub struct CalculateMetric;

impl CalculateMetric {
    /// The action.
    pub const fn new() -> Self {
        Self
    }

    /// The result of `metric`.
    ///
    /// # Errors
    ///
    /// The metric's calculation errors, and cache or event errors.
    pub async fn execute(&self, metric: &Metric) -> Result<MetricResult, MetricsError> {
        let started = Instant::now();
        let metric = &metric.clone().following_config();
        let settings = metric.settings();
        let caching = settings.cache.unwrap_or_else(|| MetricsConfig::current().cache_enabled);

        let cache = if caching { Some(ResultCache::new()?) } else { None };
        let key = match &cache {
            None => None,
            Some(cache) => match &settings.cache_key {
                Some(key) => Some(key.clone()),
                None => metric.cache_identity()?.map(|identity| {
                    let mut parts = settings.cache_parts(metric.kind());
                    if let Some(parts) = parts.as_array_mut() {
                        parts.push(serde_json::json!({ "identity": identity }));
                    }
                    cache.key(&parts)
                }),
            },
        };

        let (result, from_cache) = match (cache, key) {
            (Some(cache), Some(key)) => {
                let generation = cache.generation(&metric.cache_scope()).await?;
                if let Some(cached) = cache.restore(&key, &generation).await? {
                    (cached, true)
                } else {
                    let result = metric.calculate().await?;
                    cache.store(&key, &result, generation, settings.cache_ttl).await?;
                    (result, false)
                }
            }
            _ => (metric.calculate().await?, false),
        };

        laravel::event::dispatch(MetricCalculated {
            key: settings.key.clone(),
            range: settings.range.as_str().to_owned(),
            duration_ms: started.elapsed().as_secs_f64() * 1000.0,
            from_cache,
        })
        .await?;

        Ok(metric.finish(result))
    }
}

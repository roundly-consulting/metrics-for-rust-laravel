//! The package's event, with the PHP twin's name and payload.

use laravel::event::Event;

/// A metric's result was resolved, calculated or read from the cache: for instrumentation and
/// slow-metric logging.
#[derive(Debug, Clone, PartialEq, Event)]
#[event(at_dispatch)]
pub struct MetricCalculated {
    /// The registry key; `None` for an ad-hoc metric.
    pub key: Option<String>,
    /// The range's wire token.
    pub range: String,
    /// How long resolving took, in milliseconds.
    pub duration_ms: f64,
    /// Whether the result came from the cache.
    pub from_cache: bool,
}

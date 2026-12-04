//! A group of registered metrics resolved into one keyed envelope.

use std::fmt;
use std::sync::Arc;

use indexmap::IndexMap;

use crate::error::MetricsError;
use crate::{DashboardEnvelope, Metric, Period};

pub(crate) type Resolver = Arc<dyn Fn(&str) -> Result<Metric, MetricsError> + Send + Sync>;

/// Registered metrics sharing one range and timezone, answered as `{key: envelope, …}`.
/// Authorization stays the application's responsibility.
#[derive(Clone)]
pub struct Dashboard {
    keys: Vec<String>,
    range: Option<(Period, Option<String>, Option<String>)>,
    timezone: Option<String>,
    resolve: Resolver,
}

impl fmt::Debug for Dashboard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Dashboard")
            .field("keys", &self.keys)
            .field("range", &self.range)
            .field("timezone", &self.timezone)
            .finish_non_exhaustive()
    }
}

impl Dashboard {
    pub(crate) fn new(keys: &[&str], resolve: Resolver) -> Self {
        Self {
            keys: keys.iter().map(|key| (*key).to_owned()).collect(),
            range: None,
            timezone: None,
            resolve,
        }
    }

    /// Applies `period` to every metric.
    #[must_use]
    pub fn range(mut self, period: Period) -> Self {
        self.range = Some((period, None, None));
        self
    }

    /// Applies an explicit window to every metric.
    #[must_use]
    pub fn custom_range(mut self, start: impl Into<String>, end: impl Into<String>) -> Self {
        self.range = Some((Period::Custom, Some(start.into()), Some(end.into())));
        self
    }

    /// Resolves every metric in `timezone`.
    #[must_use]
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.timezone = Some(timezone.into());
        self
    }

    /// The keys, in order.
    pub fn keys(&self) -> &[String] {
        &self.keys
    }

    /// Every metric's envelope, keyed by its registry key.
    ///
    /// # Errors
    ///
    /// [`MetricsError::UnknownMetric`] for a key that isn't registered, and any metric's
    /// calculation error.
    pub async fn to_envelope(&self) -> Result<DashboardEnvelope, MetricsError> {
        let mut envelopes = IndexMap::with_capacity(self.keys.len());
        for key in &self.keys {
            let mut metric = (self.resolve)(key)?;
            if let Some((period, start, end)) = &self.range {
                metric = metric.with_range(*period, start.as_deref(), end.as_deref());
            }
            if let Some(timezone) = &self.timezone {
                metric = metric.timezone(timezone.clone());
            }
            envelopes.insert(key.clone(), metric.to_envelope().await?);
        }
        Ok(DashboardEnvelope::new(envelopes))
    }
}

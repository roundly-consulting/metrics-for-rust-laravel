//! What every metric has: its presentation, range, rounding and cache switches.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use laravel::time::Timestamp;
use serde_json::Value;

use crate::config::MetricsConfig;
use crate::range::reporting_timezone;
use crate::{DateRange, Period, RoundingMode};

/// Formats a metric's numbers for display (`format_using`).
pub(crate) type Formatter = Arc<dyn Fn(f64) -> String + Send + Sync>;

/// How long a cached result lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheTtl {
    /// A number of seconds.
    Seconds(u64),
    /// Until a moment; a moment already past stores nothing.
    Until(Timestamp),
}

impl From<Duration> for CacheTtl {
    fn from(duration: Duration) -> Self {
        Self::Seconds(duration.as_secs())
    }
}

impl From<Timestamp> for CacheTtl {
    fn from(moment: Timestamp) -> Self {
        Self::Until(moment)
    }
}

/// The settings every metric shares.
#[derive(Clone)]
pub(crate) struct Settings {
    pub(crate) name: Option<String>,
    pub(crate) description: String,
    pub(crate) prefix: String,
    pub(crate) suffix: String,
    pub(crate) range: Period,
    pub(crate) custom_start: Option<String>,
    pub(crate) custom_end: Option<String>,
    pub(crate) timezone: Option<String>,
    pub(crate) precision: i32,
    pub(crate) rounding: RoundingMode,
    pub(crate) formatter: Option<Formatter>,
    pub(crate) cache: Option<bool>,
    pub(crate) cache_ttl: Option<CacheTtl>,
    pub(crate) cache_key: Option<String>,
    pub(crate) key: Option<String>,
    /// Which values still are the configured defaults (not set on the builder): they follow the
    /// running application's config when the metric runs, so a metric built before the config
    /// existed (a provider's template) doesn't freeze the built-in defaults.
    pub(crate) from_config: FromConfig,
    /// The instant one calculation resolves its ranges against (see [`Settings::pinned`]).
    pub(crate) now: Option<Timestamp>,
}

/// The settings a builder hasn't set yet.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FromConfig {
    pub(crate) range: bool,
    pub(crate) precision: bool,
}

impl fmt::Debug for Settings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Settings")
            .field("name", &self.name)
            .field("range", &self.range)
            .field("custom_start", &self.custom_start)
            .field("custom_end", &self.custom_end)
            .field("timezone", &self.timezone)
            .field("precision", &self.precision)
            .field("rounding", &self.rounding)
            .field("cache", &self.cache)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

impl Default for Settings {
    /// The configured defaults (`default_range`, `precision`).
    fn default() -> Self {
        let config = MetricsConfig::current();
        Self {
            name: None,
            description: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            range: config.default_range,
            custom_start: None,
            custom_end: None,
            timezone: None,
            precision: config.precision,
            rounding: RoundingMode::default(),
            formatter: None,
            cache: None,
            cache_ttl: None,
            cache_key: None,
            key: None,
            from_config: FromConfig {
                range: true,
                precision: true,
            },
            now: None,
        }
    }
}

impl Settings {
    /// Takes the running application's `default_range` and `precision` for what the builder
    /// didn't set.
    pub(crate) fn follow_config(&mut self, config: &MetricsConfig) {
        if self.from_config.range {
            self.range = config.default_range;
        }
        if self.from_config.precision {
            self.precision = config.precision;
        }
    }

    /// The metric's range on its reporting clock.
    pub(crate) fn date_range(&self) -> DateRange {
        let range = if self.range == Period::Custom {
            DateRange::custom(self.custom_start.as_deref(), self.custom_end.as_deref())
        } else {
            DateRange::new(self.range)
        };
        range.timezone(self.timezone.as_deref()).at(self.now)
    }

    /// A copy with the clock read once: every range the calculation resolves (the SQL filter,
    /// the bucket expression, the comparison and the gap-filled axis) uses the same "now".
    pub(crate) fn pinned(&self) -> Self {
        let mut pinned = self.clone();
        pinned.now = Some(self.now.unwrap_or_else(crate::range::clock_now));
        pinned
    }

    /// The reporting timezone's name.
    pub(crate) fn reporting_timezone(&self) -> String {
        reporting_timezone(self.timezone.as_deref())
    }

    /// Sets the range as the PHP twin's `range()` does: a custom period takes the bounds,
    /// another keeps the last ones (which only a custom period reads).
    pub(crate) fn set_range(&mut self, period: Period, start: Option<String>, end: Option<String>) {
        self.range = period;
        self.from_config.range = false;
        if period == Period::Custom {
            self.custom_start = start;
            self.custom_end = end;
        }
    }

    /// The name shown in the envelope: the given one, else `default`.
    pub(crate) fn display_name(&self, default: &str) -> String {
        self.name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| default.to_owned())
    }

    /// The shared head of every cache key.
    pub(crate) fn cache_parts(&self, kind: &str) -> Value {
        serde_json::json!([
            kind,
            self.key,
            self.range.as_str(),
            self.custom_start,
            self.custom_end,
            {
                "timezone": self.reporting_timezone(),
                "storage_timezone": crate::range::STORAGE_TIMEZONE,
                "precision": self.precision,
                "rounding": self.rounding.name(),
            },
        ])
    }
}

/// The fluent settings every metric builder shares.
macro_rules! settings_methods {
    () => {
        /// Sets the name shown in the envelope.
        #[must_use]
        pub fn name(mut self, name: impl Into<String>) -> Self {
            self.settings_mut().name = Some(name.into());
            self
        }

        /// Sets the description shown in the envelope.
        #[must_use]
        pub fn description(mut self, description: impl Into<String>) -> Self {
            self.settings_mut().description = description.into();
            self
        }

        /// Sets the prefix shown before the value (`$`).
        #[must_use]
        pub fn prefix(mut self, prefix: impl Into<String>) -> Self {
            self.settings_mut().prefix = prefix.into();
            self
        }

        /// Sets the suffix shown after the value (` USD`).
        #[must_use]
        pub fn suffix(mut self, suffix: impl Into<String>) -> Self {
            self.settings_mut().suffix = suffix.into();
            self
        }

        /// Sets the range. [`Period::Custom`](crate::Period::Custom) without bounds runs up to
        /// now from now; use [`custom_range`](Self::custom_range) to give the bounds.
        #[must_use]
        pub fn range(mut self, period: crate::Period) -> Self {
            self.settings_mut().set_range(period, None, None);
            self
        }

        /// Sets an explicit window: wall-clock bounds on the reporting clock (see
        /// [`DateRange::custom`](crate::DateRange::custom)).
        #[must_use]
        pub fn custom_range(mut self, start: impl Into<String>, end: impl Into<String>) -> Self {
            self.settings_mut()
                .set_range(crate::Period::Custom, Some(start.into()), Some(end.into()));
            self
        }

        /// Resolves the ranges, and labels trend buckets, in `timezone` instead of the
        /// configured one.
        #[must_use]
        pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
            self.settings_mut().timezone = Some(timezone.into());
            self
        }

        /// Rounds every number to `precision` decimal places in `mode` (PHP's `round()`).
        #[must_use]
        pub fn precision(mut self, precision: i32, mode: crate::RoundingMode) -> Self {
            let settings = self.settings_mut();
            settings.precision = precision;
            settings.rounding = mode;
            settings.from_config.precision = false;
            self
        }

        /// Formats the value, buckets or groups for display, under the result's `formatted`.
        #[must_use]
        pub fn format_using(mut self, formatter: impl Fn(f64) -> String + Send + Sync + 'static) -> Self {
            self.settings_mut().formatter = Some(std::sync::Arc::new(formatter));
            self
        }

        /// Caches the result for the configured time, whatever `METRICS_CACHE_ENABLED` says.
        #[must_use]
        pub fn cache(mut self) -> Self {
            self.settings_mut().cache = Some(true);
            self
        }

        /// Caches the result for `ttl`: a [`Duration`](std::time::Duration) or until a
        /// [`Timestamp`](laravel::time::Timestamp).
        #[must_use]
        pub fn cache_for(mut self, ttl: impl Into<crate::CacheTtl>) -> Self {
            let settings = self.settings_mut();
            settings.cache = Some(true);
            settings.cache_ttl = Some(ttl.into());
            self
        }

        /// Stores the result under `key` instead of a key derived from the metric.
        #[must_use]
        pub fn cache_key(mut self, key: impl Into<String>) -> Self {
            self.settings_mut().cache_key = Some(key.into());
            self
        }

        /// Never caches the result, whatever the configuration says.
        #[must_use]
        pub fn dont_cache(mut self) -> Self {
            self.settings_mut().cache = Some(false);
            self
        }

        /// The registry key the metric was resolved under; `None` for an ad-hoc metric.
        pub fn key(&self) -> Option<&str> {
            self.settings().key.as_deref()
        }

        /// The current range.
        pub fn current_range(&self) -> crate::Period {
            self.settings().range
        }
    };
}

pub(crate) use settings_methods;

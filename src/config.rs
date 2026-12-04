use laravel::config::Section;
use laravel::context::Context;
use package_toolkit_for_rust_laravel::config::Ranged;

use crate::error::MetricsError;
use crate::{Period, Unit};

/// The `metrics` settings: the PHP twin's environment variables, plus its code-only defaults
/// (changed with `config.section_mut::<MetricsConfig>()`).
#[derive(Clone, Debug, Section)]
pub struct MetricsConfig {
    /// The reporting timezone ranges are resolved and trend buckets labelled in
    /// (`METRICS_TIMEZONE`); unset or blank means UTC, the clock Laravel Rust stores in.
    #[env("METRICS_TIMEZONE")]
    pub timezone: Option<String>,

    /// Whether results are cached (`METRICS_CACHE_ENABLED`, off by default). A metric can
    /// still opt in or out with `cache()` / `dont_cache()`.
    #[env("METRICS_CACHE_ENABLED", default = false)]
    pub cache_enabled: bool,

    /// The cache store; unset or blank uses the default store (`METRICS_CACHE_STORE`).
    #[env("METRICS_CACHE_STORE")]
    pub cache_store: Option<String>,

    /// How long a cached result lives, in seconds, from one second to one year
    /// (`METRICS_CACHE_TTL`, default 300).
    #[env("METRICS_CACHE_TTL", default = "300")]
    pub cache_ttl: Ranged<1, 31_536_000>,

    /// The prefix of every cache key (`cache.prefix`); blank means `metrics`.
    #[section(default = "metrics")]
    pub cache_prefix: String,

    /// The range a new metric starts with (`default_range`).
    #[section(default = Period::All)]
    pub default_range: Period,

    /// The bucket unit a new trend starts with (`default_unit`).
    #[section(default = Unit::Day)]
    pub default_unit: Unit,

    /// The decimal places a new metric rounds to (`precision`).
    #[section(default = 0)]
    pub precision: i32,

    /// The label of a partition's rolled-up bucket (`partition.other_label`), translated through
    /// the application's JSON lines; blank means `Other`.
    #[section(default = "Other")]
    pub other_label: String,
}

impl MetricsConfig {
    /// The running application's settings; the defaults outside one.
    pub fn current() -> Self {
        Context::current()
            .and_then(|_| laravel::config().get::<Self>().cloned())
            .unwrap_or_default()
    }

    /// The reporting timezone, when one is set.
    pub fn timezone(&self) -> Option<&str> {
        self.timezone.as_deref().map(str::trim).filter(|zone| !zone.is_empty())
    }

    /// The cache store, when one is set.
    pub fn cache_store(&self) -> Option<&str> {
        self.cache_store
            .as_deref()
            .map(str::trim)
            .filter(|store| !store.is_empty())
    }

    /// The cache key prefix.
    pub fn cache_prefix(&self) -> &str {
        or_default(&self.cache_prefix, "metrics")
    }

    /// The untranslated label of a partition's rolled-up bucket.
    pub fn other_label(&self) -> &str {
        or_default(&self.other_label, "Other")
    }

    /// Checks what the types can't: the reporting timezone exists.
    ///
    /// # Errors
    ///
    /// [`MetricsError::InvalidConfiguration`] naming the setting.
    pub fn validate(&self) -> Result<(), MetricsError> {
        if let Some(zone) = self.timezone()
            && laravel::time::tz::TimeZone::get(zone).is_err()
        {
            return Err(MetricsError::InvalidConfiguration(format!(
                "Configuration value [metrics.timezone] must be a timezone name, [{zone}] given."
            )));
        }
        Ok(())
    }
}

/// `value`, or `default` when it's blank.
fn or_default<'a>(value: &'a str, default: &'a str) -> &'a str {
    if value.trim().is_empty() { default } else { value }
}

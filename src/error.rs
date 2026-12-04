//! The package's errors (the PHP `MetricsException` family).

/// Everything the package can fail with.
#[derive(Debug, Clone, thiserror::Error, laravel::errors::Status)]
pub enum MetricsError {
    /// A `metrics` setting is present but unusable (`InvalidConfigurationException`).
    #[error("{0}")]
    #[status(500)]
    InvalidConfiguration(String),

    /// A range that isn't a [`Period`](crate::Period), or a bound that can't be read
    /// (`InvalidRangeException`).
    #[error("Provided `{0}` could not be resolved.")]
    #[status(422)]
    InvalidRange(String),

    /// A bucket unit that isn't a [`Unit`](crate::Unit) (`InvalidUnitException`).
    #[error("Provided `{0}` could not be mapped to correct value.")]
    #[status(422)]
    InvalidUnit(String),

    /// A builder resolved before an aggregate was chosen (`IncompleteMetricException`).
    #[error(
        "No query was provided. Call one of count(), sum(), average(), max() or min() before resolving the metric."
    )]
    #[status(500)]
    IncompleteMetric,

    /// A metric calculated another result type than its reader expects
    /// (`UnexpectedResultException`).
    #[error("Metric [{metric}] must calculate a [{expected}], but calculated a [{actual}].")]
    #[status(500)]
    UnexpectedResult {
        /// The metric's name.
        metric: String,
        /// The result kind the reader expects.
        expected: &'static str,
        /// The result kind it calculated.
        actual: &'static str,
    },

    /// No metric is registered under the key (`UnknownMetricException`).
    #[error("No metric is registered under the `{0}` key.")]
    #[status(404)]
    UnknownMetric(String),

    /// A timezone name the timezone database doesn't know.
    #[error("Unknown timezone `{0}`.")]
    #[status(422)]
    InvalidTimezone(String),

    /// A database or framework failure.
    #[error("{0}")]
    Framework(laravel::Error),
}

impl From<laravel::Error> for MetricsError {
    fn from(error: laravel::Error) -> Self {
        Self::lift(error)
    }
}

impl MetricsError {
    /// The error as it is, when a framework error wraps one of ours.
    #[must_use]
    pub fn lift(error: laravel::Error) -> Self {
        error.downcast_ref::<Self>().cloned().unwrap_or(Self::Framework(error))
    }
}

impl MetricsError {
    /// The error as a framework error, for a seam that returns `laravel::Result`.
    pub fn into_framework(self) -> laravel::Error {
        laravel::Error::from(self)
    }
}

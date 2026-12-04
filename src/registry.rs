//! The metric registry: metrics registered under string keys, for dashboards and commands.

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

use indexmap::IndexMap;

use crate::{Metric, PartitionMetric, ProgressMetric, TrendMetric, ValueMetric};

type Factory = Arc<dyn Fn() -> Metric + Send + Sync>;

#[derive(Clone)]
enum Source {
    Template(Box<Metric>),
    Factory(Factory),
}

/// What a key is registered with: a template metric (copied on every resolution) or a factory
/// (run on every resolution).
#[derive(Clone)]
pub struct Registration(Source);

impl Registration {
    /// A factory, run on every resolution: the PHP twin's class-string or closure.
    pub fn factory<F, M>(factory: F) -> Self
    where
        F: Fn() -> M + Send + Sync + 'static,
        M: Into<Metric>,
    {
        Self(Source::Factory(Arc::new(move || factory().into())))
    }

    fn build(&self) -> Metric {
        match &self.0 {
            Source::Template(metric) => (**metric).clone().following_config(),
            Source::Factory(factory) => factory().following_config(),
        }
    }
}

impl fmt::Debug for Registration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Source::Template(metric) => formatter.debug_tuple("Template").field(metric).finish(),
            Source::Factory(_) => formatter.write_str("Factory"),
        }
    }
}

impl From<Metric> for Registration {
    fn from(metric: Metric) -> Self {
        Self(Source::Template(Box::new(metric)))
    }
}

macro_rules! template {
    ($($builder:ty),+) => {$(
        impl From<$builder> for Registration {
            fn from(metric: $builder) -> Self {
                Self(Source::Template(Box::new(metric.into())))
            }
        }
    )+};
}

template!(ValueMetric, ProgressMetric, TrendMetric, PartitionMetric);

/// The registered metrics, in registration order. Clones share the same registrations.
#[derive(Clone, Default)]
pub struct MetricRegistry(Arc<RwLock<IndexMap<String, Registration>>>);

impl fmt::Debug for MetricRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_list().entries(self.keys()).finish()
    }
}

impl MetricRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `metric` under `key`, replacing what was there.
    pub fn register(&self, key: impl Into<String>, metric: impl Into<Registration>) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.into(), metric.into());
    }

    /// Removes `key`; removing a key that isn't registered does nothing.
    pub fn unregister(&self, key: &str) {
        self.0.write().unwrap_or_else(PoisonError::into_inner).shift_remove(key);
    }

    /// Whether `key` is registered.
    pub fn has(&self, key: &str) -> bool {
        self.0.read().unwrap_or_else(PoisonError::into_inner).contains_key(key)
    }

    /// Every registered key, in registration order.
    pub fn keys(&self) -> Vec<String> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .cloned()
            .collect()
    }

    /// A fresh metric from the registration under `key`.
    pub(crate) fn build(&self, key: &str) -> Option<Metric> {
        let registration = self.0.read().unwrap_or_else(PoisonError::into_inner).get(key).cloned();
        registration.map(|registration| registration.build())
    }
}

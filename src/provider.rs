use std::sync::Arc;

use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::error::MetricsError;
use crate::{MetricRegistry, MetricsApi, MetricsConfig, MetricsManager, Registration};

/// Registers the package: its config, the `metrics:*` commands and the API, with the metrics
/// the application registers up front.
///
/// ```ignore
/// providers.add(
///     MetricsServiceProvider::new()
///         .metric("users", ValueMetric::new().count(User::query()))
///         .metric("signups", Registration::factory(|| TrendMetric::new().count(User::query()).daily())),
/// );
/// ```
#[derive(Debug, Clone, Default)]
pub struct MetricsServiceProvider {
    registry: MetricRegistry,
}

impl MetricsServiceProvider {
    /// A provider with no metrics registered yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `metric` under `key`.
    #[must_use]
    pub fn metric(self, key: impl Into<String>, metric: impl Into<Registration>) -> Self {
        self.registry.register(key, metric);
        self
    }
}

impl ServiceProvider for MetricsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let manager = MetricsManager::new(self.registry.clone());
        app.instance(self.registry.clone());
        app.instance(manager.clone());
        app.instance_as(Arc::new(manager) as Arc<dyn MetricsApi>);
        app.discover(env!("CARGO_CRATE_NAME"));
    }

    // The trait's `boot` is async; the check only reads the configuration.
    #[allow(clippy::unused_async_trait_impl)]
    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        app.config()
            .section::<MetricsConfig>()
            .validate()
            .map_err(MetricsError::into_framework)?;
        Ok(())
    }
}

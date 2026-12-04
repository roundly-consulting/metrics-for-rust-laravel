//! The result cache: entries carry the generation they were written under, so forgetting a
//! metric or flushing the cache works on every store, with tags or without.

use laravel::cache::Repository;
use laravel::time::SignedDuration;
use serde::{Deserialize, Serialize};

use crate::config::MetricsConfig;
use crate::error::MetricsError;
use crate::{CacheTtl, MetricResult};

/// How long a generation token lives: in effect forever.
const FOREVER: SignedDuration = SignedDuration::from_hours(24 * 365 * 10);

/// A cached result and the generation it was written under.
#[derive(Serialize, Deserialize)]
struct Entry {
    result: MetricResult,
    generation: String,
}

/// The configured cache store, under the configured prefix.
pub(crate) struct ResultCache {
    repository: Repository,
    prefix: String,
    ttl: i64,
}

impl ResultCache {
    /// The configured store.
    pub(crate) fn new() -> Result<Self, MetricsError> {
        let config = MetricsConfig::current();
        let repository = match config.cache_store() {
            Some(store) => laravel::cache::store(store)?,
            None => laravel::cache::manager().default_store()?,
        };
        Ok(Self {
            repository,
            prefix: config.cache_prefix().to_owned(),
            ttl: config.cache_ttl.get(),
        })
    }

    /// `prefix:md5(identity)`.
    pub(crate) fn key(&self, identity: &serde_json::Value) -> String {
        let digest = <md5::Md5 as md5::Digest>::digest(identity.to_string().as_bytes());
        format!("{}:{}", self.prefix, hex::encode(digest))
    }

    /// The current generation of a scope: changes whenever the scope is forgotten or the whole
    /// cache is flushed. A failed read is an error, never the initial generation: that would
    /// serve an entry written before the last `forget`.
    pub(crate) async fn generation(&self, scope: &str) -> Result<String, MetricsError> {
        let tokens: Vec<Option<String>> = self.repository.many([self.global_key(), self.scope_key(scope)]).await?;
        let token = |index: usize| tokens.get(index).cloned().flatten().unwrap_or_else(|| "0".to_owned());
        Ok(format!("{}.{}", token(0), token(1)))
    }

    /// The cached result under `key`, unless it's missing, malformed or from an older
    /// generation.
    pub(crate) async fn restore(&self, key: &str, generation: &str) -> Result<Option<MetricResult>, MetricsError> {
        let entry = self.repository.get::<serde_json::Value>(key).await?;
        Ok(entry
            .and_then(|entry| serde_json::from_value::<Entry>(entry).ok())
            .filter(|entry| entry.generation == generation)
            .map(|entry| entry.result))
    }

    /// Stores `result` under `key` for `ttl` (the configured time when `None`); a moment
    /// already past stores nothing.
    pub(crate) async fn store(
        &self,
        key: &str,
        result: &MetricResult,
        generation: String,
        ttl: Option<CacheTtl>,
    ) -> Result<(), MetricsError> {
        let lifetime = match ttl {
            None => SignedDuration::from_secs(self.ttl),
            Some(CacheTtl::Seconds(seconds)) => SignedDuration::from_secs(i64::try_from(seconds).unwrap_or(i64::MAX)),
            Some(CacheTtl::Until(moment)) => moment.duration_since(laravel::now().timestamp()),
        };
        if lifetime <= SignedDuration::ZERO {
            return Ok(());
        }
        let entry = Entry {
            result: result.clone(),
            generation,
        };
        self.repository.put(key, &entry, lifetime).await?;
        Ok(())
    }

    /// Invalidates every cached result of one scope.
    pub(crate) async fn forget(&self, scope: &str) -> Result<(), MetricsError> {
        self.repository
            .put(&self.scope_key(scope), laravel::str::random(16), FOREVER)
            .await?;
        Ok(())
    }

    /// Invalidates every cached result.
    pub(crate) async fn flush(&self) -> Result<(), MetricsError> {
        self.repository
            .put(&self.global_key(), laravel::str::random(16), FOREVER)
            .await?;
        Ok(())
    }

    fn global_key(&self) -> String {
        format!("{}:generation", self.prefix)
    }

    fn scope_key(&self, scope: &str) -> String {
        let digest = <md5::Md5 as md5::Digest>::digest(scope.as_bytes());
        format!("{}:generation:{}", self.prefix, hex::encode(digest))
    }
}

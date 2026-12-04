//! The `metrics:*` console commands: the PHP twin's names, arguments, options and messages.

use laravel::console::{Console, command};
use laravel::container::Inject;
use serde::Serialize;

use crate::{MetricsApi, Period};

/// Symfony's `Command::FAILURE`.
const FAILURE: u8 = 1;

/// List every registered metric key.
#[command("metrics:list")]
pub async fn list(console: &mut Console, metrics: Inject<dyn MetricsApi>) -> laravel::Result<u8> {
    let keys = metrics.keys();
    if keys.is_empty() {
        console.warn("No metrics are registered.");
        return Ok(0);
    }
    let mut rows = Vec::with_capacity(keys.len());
    for key in keys {
        // The kind stands where PHP prints the metric's class: no class names in output.
        let kind = metrics.get(&key)?.kind();
        rows.push([key, kind.to_owned()]);
    }
    console.table(["Key", "Metric"], rows);
    Ok(0)
}

/// Resolve a registered metric and print its envelope.
#[command("metrics:show")]
pub async fn show(
    /// The registered metric key.
    key: String,
    /// Override the metric range.
    #[arg(long)]
    range: Option<String>,
    console: &mut Console,
    metrics: Inject<dyn MetricsApi>,
) -> laravel::Result<u8> {
    if !metrics.has(&key) {
        console.error(format!("No metric is registered under the [{key}] key."));
        return Ok(FAILURE);
    }
    let mut metric = metrics.get(&key)?;
    if let Some(range) = range.filter(|range| !range.is_empty()) {
        metric = metric.range(range.parse::<Period>()?);
    }
    let envelope = metric.to_envelope().await?;
    console.line(pretty(&envelope)?);
    Ok(0)
}

/// PHP's `JSON_PRETTY_PRINT`: four-space indentation.
fn pretty(value: &impl Serialize) -> laravel::Result<String> {
    let mut buffer = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut buffer, formatter);
    value.serialize(&mut serializer)?;
    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

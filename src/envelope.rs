//! The JSON a metric answers with, written as the PHP twin's `JsonResponse` writes it.

use indexmap::IndexMap;
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::Value;
use serde_json::value::RawValue;

use crate::math::json_float;

/// A metric's envelope: `{name, description, prefix, suffix, range, result}`.
///
/// It serializes exactly as the PHP twin's response: keyed maps are objects, and floats are
/// written as PHP writes them (`15`, not `15.0`). Return it from a handler with `Json(envelope)`.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope(Value);

impl Envelope {
    pub(crate) const fn new(value: Value) -> Self {
        Self(value)
    }

    /// The envelope as a JSON value (floats as Rust keeps them: `15.0`).
    pub const fn as_value(&self) -> &Value {
        &self.0
    }

    /// The envelope as a JSON value.
    pub fn into_value(self) -> Value {
        self.0
    }

    /// The `result` part.
    pub fn result(&self) -> &Value {
        &self.0["result"]
    }

    /// The envelope as the PHP twin's JSON text.
    ///
    /// # Errors
    ///
    /// When serialization fails, which a JSON value doesn't.
    pub fn to_json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
}

impl Serialize for Envelope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        PhpJson(&self.0).serialize(serializer)
    }
}

/// Every metric of a dashboard, keyed by its registry key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DashboardEnvelope(IndexMap<String, Envelope>);

impl DashboardEnvelope {
    pub(crate) const fn new(envelopes: IndexMap<String, Envelope>) -> Self {
        Self(envelopes)
    }

    /// The envelope of the metric under `key`.
    pub fn get(&self, key: &str) -> Option<&Envelope> {
        self.0.get(key)
    }

    /// The keys, in the dashboard's order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// The number of metrics.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the dashboard has no metrics.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Serialize for DashboardEnvelope {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, envelope) in &self.0 {
            map.serialize_entry(key, envelope)?;
        }
        map.end()
    }
}

/// A JSON value written with PHP's float format.
pub(crate) struct PhpJson<'a>(pub(crate) &'a Value);

impl Serialize for PhpJson<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Number(number) => match number.as_f64() {
                Some(float) if number.is_f64() && float.is_finite() => {
                    let raw = RawValue::from_string(json_float(float)).map_err(serde::ser::Error::custom)?;
                    raw.serialize(serializer)
                }
                _ => number.serialize(serializer),
            },
            Value::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(&PhpJson(item))?;
                }
                seq.end()
            }
            Value::Object(entries) => {
                let mut map = serializer.serialize_map(Some(entries.len()))?;
                for (key, value) in entries {
                    map.serialize_entry(key, &PhpJson(value))?;
                }
                map.end()
            }
            other => other.serialize(serializer),
        }
    }
}

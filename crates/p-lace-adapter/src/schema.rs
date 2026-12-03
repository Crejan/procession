//! A JSON Schema, compiled once: a capability's settings and an action's parameters. No reference is ever fetched.

use std::collections::BTreeMap;
use std::fmt;

use p_ermit::text;
use serde_json::{Map, Value};

/// A compiled schema.
#[derive(Clone)]
pub struct Schema(std::sync::Arc<jsonschema::Validator>);

impl fmt::Debug for Schema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Schema")
    }
}

/// Why a value does not fit, or a schema cannot be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaError {
    /// Where in the value (a JSON pointer, escaped and cut: names in it came from outside).
    pub at: String,
    /// The schema's keyword that failed.
    pub keyword: String,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = if self.at.is_empty() { "the value" } else { &self.at };
        write!(f, "{at} does not fit the schema ({})", self.keyword)
    }
}

impl std::error::Error for SchemaError {}

fn error(e: &jsonschema::ValidationError<'_>) -> SchemaError {
    SchemaError {
        at: text::escape_clipped(&e.instance_path().to_string(), 120).text,
        keyword: e.kind().keyword().to_owned(),
    }
}

impl Schema {
    /// Compile `schema`, which must be a JSON object.
    ///
    /// # Errors
    /// Not an object, not a valid schema, or a reference to something outside it.
    pub fn compile(schema: &Value) -> Result<Self, SchemaError> {
        if !schema.is_object() {
            return Err(SchemaError { at: String::new(), keyword: "type".to_owned() });
        }
        let built = jsonschema::options().offline().build(schema).map_err(|e| error(&e))?;
        Ok(Self(std::sync::Arc::new(built)))
    }

    /// Whether `value` fits.
    ///
    /// # Errors
    /// The first thing that does not.
    pub fn check(&self, value: &Value) -> Result<(), SchemaError> {
        self.0.validate(value).map_err(|e| error(&e))
    }
}

/// Parameters that arrive as strings (a command line's `k=v`), typed as the properties of `schema` say: `integer` and
/// `number` as a number, `boolean` as `true` or `false`, `array` and `object` as JSON; anything else, and a string that
/// does not read as its type, stays a string, which the schema check then refuses.
#[must_use]
pub fn params_from_strings(schema: &Value, params: &BTreeMap<String, String>) -> Value {
    let mut out = Map::new();
    for (name, text) in params {
        let kind =
            schema.get("properties").and_then(|p| p.get(name)).and_then(|p| p.get("type")).and_then(Value::as_str);
        let parsed = match kind {
            Some("integer" | "number" | "boolean" | "array" | "object") => p_ermit::json::parse(text).ok(),
            _ => None,
        };
        out.insert(name.clone(), parsed.unwrap_or_else(|| Value::String(text.clone())));
    }
    Value::Object(out)
}

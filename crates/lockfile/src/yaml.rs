use serde::Deserialize;
use serde_yaml::{Deserializer, Value};

use crate::error::LockfileError;

/// Reads every YAML document of `content` in file order.
///
/// All lockfile YAML goes through this reader. A lockfile can hold more than
/// one document, and `serde_yaml::from_str` rejects such input. An empty input
/// gives an empty list.
pub fn read_documents(content: &str) -> Result<Vec<Value>, LockfileError> {
    Deserializer::from_str(content)
        .map(|document| {
            Value::deserialize(document).map_err(|error| LockfileError::Parse(error.to_string()))
        })
        .collect()
}

/// Reads the only YAML document of `content`.
///
/// Returns a parse error when `content` holds more than one document.
pub fn read_single_document(content: &str) -> Result<Value, LockfileError> {
    let mut documents = read_documents(content)?;
    match documents.len() {
        0 => Ok(Value::Null),
        1 => Ok(documents.remove(0)),
        count => Err(LockfileError::Parse(format!(
            "expected one YAML document, found {count}"
        ))),
    }
}

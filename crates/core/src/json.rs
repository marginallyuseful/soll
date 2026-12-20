use serde::Serialize;
use serde_json::{Map, Value};

pub fn to_sorted_value<T: Serialize + ?Sized>(value: &T) -> Result<Value, serde_json::Error> {
    let mut value = serde_json::to_value(value)?;
    value.sort_all_objects();
    Ok(value)
}

#[allow(clippy::disallowed_methods)]
pub fn to_string<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string(&to_sorted_value(value)?)
}

#[allow(clippy::disallowed_methods)]
pub fn to_string_pretty<T: Serialize + ?Sized>(value: &T) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(&to_sorted_value(value)?)
}

#[allow(clippy::disallowed_methods)]
pub fn sorted_entries(map: &Map<String, Value>) -> Vec<(&String, &Value)> {
    let mut entries: Vec<(&String, &Value)> = map.iter().collect();
    entries.sort_unstable_by(|a, b| a.0.cmp(b.0));
    entries
}

#[allow(clippy::disallowed_methods)]
pub fn entries_in_specified_file_order(map: &Map<String, Value>) -> serde_json::map::Iter<'_> {
    map.iter()
}

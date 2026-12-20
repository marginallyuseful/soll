use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::Path;

/// Reads a cycle baseline: the JSON file `file_name` at `root`, a list of cycles, each a list of paths.
/// A file that does not exist is an empty baseline.
/// A file that exists but cannot be read or does not parse is an error that names the file.
pub(crate) fn read_baseline(root: &Path, file_name: &str) -> Result<Vec<BTreeSet<String>>, String> {
    let text = match std::fs::read_to_string(root.join(file_name)) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{file_name}: {error}")),
    };
    serde_json::from_str(&text).map_err(|error| format!("{file_name}: {error}"))
}

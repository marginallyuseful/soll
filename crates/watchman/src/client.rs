//! Watchman JSON-over-socket client.
//!
//! Implements synchronous communication with a Watchman daemon via
//! newline-delimited JSON over a Unix domain socket. Each request is a
//! single JSON array written as one line, and each response is a single
//! JSON object terminated by a newline.

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde::Deserialize;

use crate::socket::discover_socket;

/// Response from a Watchman `watch-project` command.
///
/// Contains the canonical watch root and the relative path from that root
/// to the directory that was requested.
#[derive(Debug, Deserialize)]
struct WatchProjectResponse {
    /// The canonical root that Watchman is watching.
    watch: String,
    /// Relative path from `watch` to the requested directory (may be empty
    /// or absent in the response).
    #[allow(dead_code)]
    #[serde(default)]
    relative_path: String,
}

/// Response from a Watchman `query` command.
///
/// When a single field is requested (e.g. `["name"]`), Watchman may return
/// file entries as plain strings instead of objects. We use `serde_json::Value`
/// and extract the name from either representation.
#[derive(Debug, Deserialize)]
struct QueryResponse {
    /// List of files matching the query — may be strings or `{"name": "..."}` objects.
    files: Vec<serde_json::Value>,
}

/// Synchronous Watchman client that communicates over a Unix domain socket.
///
/// Wraps a connected Unix stream to a Watchman daemon and provides methods
/// for issuing `watch-project` and `query` commands. Construct via
/// [`WatchmanClient::connect`] (explicit socket path) or
/// [`WatchmanClient::connect_auto`] (auto-discover via
/// [`discover_socket`]).
pub struct WatchmanClient {
    /// Buffered reader over the Unix socket for line-oriented reading.
    reader: BufReader<UnixStream>,
    /// Cloned write handle to the same Unix socket.
    writer: UnixStream,
}

impl WatchmanClient {
    /// Connects to a Watchman daemon at the given Unix socket path.
    ///
    /// `connect_timeout` bounds the initial socket connection. Read/write
    /// timeouts are set to 5 seconds to accommodate large query responses
    /// (e.g. 93K files on personio-web). Returns an I/O error if the
    /// socket cannot be reached.
    pub fn connect(sock_path: &Path, connect_timeout: Duration) -> io::Result<Self> {
        let stream = UnixStream::connect(sock_path)?;
        // Use generous read/write timeouts for potentially large query
        // responses (e.g. 93K files). The connect_timeout bounds the initial
        // socket connection attempt; I/O gets at least 5s.
        let io_timeout = connect_timeout.max(Duration::from_secs(5));
        stream.set_read_timeout(Some(io_timeout))?;
        stream.set_write_timeout(Some(io_timeout))?;
        let reader = BufReader::new(stream.try_clone()?);
        let writer = stream;
        Ok(Self { reader, writer })
    }

    /// Auto-discovers the Watchman socket and connects.
    ///
    /// Returns `None` if no Watchman socket is found or if the connection
    /// fails. This is a convenience wrapper around [`discover_socket`] +
    /// [`WatchmanClient::connect`].
    pub fn connect_auto(timeout: Duration) -> Option<Self> {
        let sock_path = discover_socket()?;
        Self::connect(&sock_path, timeout).ok()
    }

    /// Queries Watchman for all tracked files under `root`.
    ///
    /// Performs a two-step protocol exchange:
    /// 1. `watch-project` — tells Watchman to watch the given root.
    /// 2. `query` — asks for all files under the watch root.
    ///
    /// Returns a list of file paths relative to the watched root.
    pub fn query_all_files(&mut self, root: &Path) -> io::Result<Vec<String>> {
        let root_str = root.to_string_lossy();

        // Step 1: watch-project
        let watch_cmd = format!("[\"watch-project\", \"{root_str}\"]\n");
        self.writer.write_all(watch_cmd.as_bytes())?;
        self.writer.flush()?;

        let watch_resp: WatchProjectResponse = self.read_response()?;

        // Step 2: query — request all regular files, excluding .git/.
        // The expression filter reduces the response size by excluding directories,
        // symlinks, and the .git directory contents.
        // Exclude .git and node_modules server-side to keep the response
        // small. Without this, a repo like personio-web returns 485K files
        // (vs 93K tracked) because Watchman sees everything including
        // node_modules. The extension/exclude filters downstream handle the
        // rest, but transferring hundreds of thousands of paths over the
        // socket is the bottleneck.
        let query_cmd = format!(
            "[\"query\", \"{}\", {{\"expression\": [\"allof\", [\"type\", \"f\"], [\"not\", [\"dirname\", \".git\"]], [\"not\", [\"dirname\", \"node_modules\"]], [\"not\", [\"dirname\", \"dist\"]], [\"not\", [\"dirname\", \"build\"]], [\"not\", [\"dirname\", \".next\"]], [\"not\", [\"dirname\", \"coverage\"]]], \"fields\": [\"name\"]}}]\n",
            watch_resp.watch,
        );
        self.writer.write_all(query_cmd.as_bytes())?;
        self.writer.flush()?;

        let query_resp: QueryResponse = self.read_response()?;
        Ok(query_resp
            .files
            .into_iter()
            .filter_map(|v| match v {
                serde_json::Value::String(s) => Some(s),
                serde_json::Value::Object(ref o) => {
                    o.get("name").and_then(|n| n.as_str()).map(String::from)
                }
                _ => None,
            })
            .collect())
    }

    /// Reads a single newline-delimited JSON response and deserializes it.
    ///
    /// Watchman sends one JSON object per line. This reads until the first
    /// newline and parses the result into the requested type.
    fn read_response<T: serde::de::DeserializeOwned>(&mut self) -> io::Result<T> {
        let mut line = String::new();
        self.reader.read_line(&mut line)?;
        serde_json::from_str(&line)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
    }
}

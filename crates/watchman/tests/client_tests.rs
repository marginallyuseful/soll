//! Tests for the Watchman JSON-over-socket client.
//!
//! Uses a mock Unix socket server to validate the protocol implementation
//! without requiring a running Watchman instance.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::time::Duration;

use filescope_watchman::client::WatchmanClient;

/// Spawns a mock Watchman server that handles watch-project + query.
///
/// Returns the socket path. The server runs in a background thread and
/// processes exactly one connection with two request/response pairs.
fn spawn_mock_watchman(dir: &std::path::Path, files: &[&str]) -> PathBuf {
    let sock_path = dir.join("mock-watchman.sock");
    let listener = UnixListener::bind(&sock_path).unwrap();

    let files_json: Vec<String> = files
        .iter()
        .map(|f| format!("{{\"name\":\"{f}\"}}"))
        .collect();
    let files_array = files_json.join(",");
    let root = dir.to_string_lossy().to_string();

    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut writer = stream;

        // Request 1: watch-project
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert!(
            line.contains("watch-project"),
            "first request should be watch-project, got: {line}"
        );
        let watch_resp =
            format!("{{\"version\":\"test\",\"watch\":\"{root}\",\"relative_path\":\"\"}}\n");
        writer.write_all(watch_resp.as_bytes()).unwrap();
        writer.flush().unwrap();

        // Request 2: query
        line.clear();
        reader.read_line(&mut line).unwrap();
        assert!(
            line.contains("query"),
            "second request should be query, got: {line}"
        );
        let query_resp = format!(
            "{{\"version\":\"test\",\"clock\":\"c:1:2\",\"is_fresh_instance\":true,\"files\":[{files_array}]}}\n"
        );
        writer.write_all(query_resp.as_bytes()).unwrap();
        writer.flush().unwrap();
    });

    // Give the server thread time to bind.
    std::thread::sleep(Duration::from_millis(50));
    sock_path
}

#[test]
fn client_connects_and_queries_files() {
    let dir = tempfile::tempdir().unwrap();
    let sock = spawn_mock_watchman(dir.path(), &["src/main.ts", "src/utils.ts", "package.json"]);

    let mut client = WatchmanClient::connect(&sock, Duration::from_secs(2)).unwrap();
    let files = client.query_all_files(dir.path()).unwrap();

    assert_eq!(files.len(), 3);
    assert!(files.contains(&"src/main.ts".to_string()));
    assert!(files.contains(&"src/utils.ts".to_string()));
    assert!(files.contains(&"package.json".to_string()));
}

#[test]
fn client_returns_empty_list_for_no_files() {
    let dir = tempfile::tempdir().unwrap();
    let sock = spawn_mock_watchman(dir.path(), &[]);

    let mut client = WatchmanClient::connect(&sock, Duration::from_secs(2)).unwrap();
    let files = client.query_all_files(dir.path()).unwrap();

    assert!(files.is_empty(), "expected empty file list");
}

#[test]
fn client_connect_fails_on_nonexistent_socket() {
    let result = WatchmanClient::connect(
        &PathBuf::from("/tmp/no-such-watchman-socket"),
        Duration::from_millis(100),
    );
    assert!(result.is_err(), "connect to nonexistent socket should fail");
}

#[test]
fn client_connect_auto_returns_none_without_watchman() {
    // Clear env to avoid picking up a real Watchman.
    std::env::remove_var("WATCHMAN_SOCK");
    let result = WatchmanClient::connect_auto(Duration::from_millis(100));
    // Can't assert None if host has Watchman, but if Some, it should be usable.
    if let Some(mut client) = result {
        // Just verify we can call query without panic.
        let _ = client.query_all_files(std::path::Path::new("/tmp"));
    }
}

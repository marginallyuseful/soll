//! Tests for Watchman socket path discovery.
//!
//! Validates the socket discovery logic: env var → well-known paths → None.

use std::os::unix::net::UnixListener;

use filescope_watchman::socket::discover_socket;

#[test]
fn discover_socket_returns_none_when_no_watchman() {
    // Ensure WATCHMAN_SOCK is not set for this test.
    std::env::remove_var("WATCHMAN_SOCK");
    // With no env var and no socket files at well-known paths,
    // discover_socket should return None.
    // (This test relies on the test environment not having Watchman installed
    // at the probed paths — acceptable for CI.)
    let result = discover_socket();
    // We can't assert None unconditionally because the CI host might have
    // Watchman. Instead, if we get Some, verify it's a valid path.
    if let Some(path) = result {
        assert!(
            path.exists(),
            "discovered socket path should exist: {path:?}"
        );
    }
}

#[test]
fn discover_socket_respects_watchman_sock_env() {
    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("test.sock");

    // Bind a real Unix socket so the path exists and is a socket.
    let _listener = UnixListener::bind(&sock_path).unwrap();

    // Set WATCHMAN_SOCK to our test socket.
    std::env::set_var("WATCHMAN_SOCK", &sock_path);
    let result = discover_socket();
    // Clean up env before assertions so other tests aren't affected.
    std::env::remove_var("WATCHMAN_SOCK");

    assert_eq!(
        result,
        Some(sock_path),
        "discover_socket should return the WATCHMAN_SOCK path"
    );
}

#[test]
fn discover_socket_ignores_nonexistent_env_path() {
    std::env::set_var("WATCHMAN_SOCK", "/tmp/definitely-not-a-real-watchman-sock");
    let result = discover_socket();
    std::env::remove_var("WATCHMAN_SOCK");

    // The path doesn't exist, so env var should be ignored.
    // Result depends on whether Watchman is installed on the host.
    if let Some(path) = result {
        // If we get a result, it must NOT be the bogus path.
        assert_ne!(
            path,
            std::path::PathBuf::from("/tmp/definitely-not-a-real-watchman-sock")
        );
    }
}

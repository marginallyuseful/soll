#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;

use soll_cli::trace_audit::TraceSession;

#[test]
fn the_trace_directory_is_private_to_the_user() {
    let session = TraceSession::create().expect("create trace session");
    let mode = std::fs::metadata(session.trace_dir())
        .expect("stat trace directory")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "mode is {:o}", mode & 0o777);
}

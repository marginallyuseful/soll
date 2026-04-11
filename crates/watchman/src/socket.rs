//! Watchman Unix domain socket discovery.
//!
//! Locates the Watchman daemon socket by checking the `WATCHMAN_SOCK` env var
//! first, then probing well-known filesystem paths in priority order (Homebrew,
//! system-local, system). Returns the first path that exists on disk.

use std::path::PathBuf;

/// Well-known base directories where Watchman stores its state, ordered by
/// likelihood on modern macOS/Linux systems.
const WATCHMAN_STATE_DIRS: &[&str] = &[
    "/opt/homebrew/var/run/watchman",
    "/usr/local/var/run/watchman",
    "/var/run/watchman",
];

/// Discovers the Watchman Unix domain socket path.
///
/// Resolution order:
/// 1. `$WATCHMAN_SOCK` env var — returned immediately if the path exists.
/// 2. Well-known paths using the current username (`$USER`, falling back to
///    `$LOGNAME`): `{state_dir}/{user}-state/sock` for each state directory.
/// 3. `None` if no socket is found.
///
/// # Examples
///
/// ```no_run
/// use filescope_watchman::socket::discover_socket;
///
/// if let Some(sock) = discover_socket() {
///     println!("Watchman socket at: {}", sock.display());
/// }
/// ```
pub fn discover_socket() -> Option<PathBuf> {
    // 1. Explicit env override takes highest priority.
    if let Ok(sock) = std::env::var("WATCHMAN_SOCK") {
        let path = PathBuf::from(&sock);
        if path.exists() {
            return Some(path);
        }
    }

    // 2. Probe well-known paths using the current username.
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .ok()?;

    for base in WATCHMAN_STATE_DIRS {
        let path = PathBuf::from(base)
            .join(format!("{user}-state"))
            .join("sock");
        if path.exists() {
            return Some(path);
        }
    }

    None
}

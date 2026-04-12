# soll-watchman

Watchman socket discovery and client communication for Soll.

## Why this crate exists

Soll can use [Watchman](https://facebook.github.io/watchman/) as a
high-performance file-change notification source. Instead of walking directories
and stat-ing every file, Soll asks the Watchman daemon which files changed
since a given clock, dramatically reducing I/O on large repositories.

This crate encapsulates all Watchman-specific logic: finding the daemon socket,
speaking its JSON-over-Unix-socket protocol, and translating responses into
Soll-native types.

## Where it sits in the architecture

```
discovery ──→ watchman (socket discovery + client)
                │
                └──→ Watchman daemon (external process)
```

The `discovery` crate calls into `soll-watchman` to detect whether Watchman
is available and to query for changed files. No other crate depends on Watchman
directly.

## How to use it

```rust
use soll_watchman::socket::discover_socket;

// Check if Watchman is available
if let Some(sock_path) = discover_socket() {
    println!("Watchman daemon socket: {}", sock_path.display());
}
```

## How to develop

```bash
cargo xtask verify --filter socket_tests   # run socket discovery tests
cargo xtask verify                         # full pipeline
```

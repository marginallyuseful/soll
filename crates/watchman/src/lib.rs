//! Watchman integration for FileScope.
//!
//! Provides socket discovery and (future) JSON-over-socket client communication
//! with a [Watchman](https://facebook.github.io/watchman/) daemon. FileScope
//! uses Watchman as an efficient file-change notification source, replacing
//! `stat`-heavy directory walks with push-based change events.

pub mod client;
pub mod socket;

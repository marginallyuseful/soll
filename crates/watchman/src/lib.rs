//! Watchman integration for Soll.
//!
//! Provides socket discovery and (future) JSON-over-socket client communication
//! with a [Watchman](https://facebook.github.io/watchman/) daemon. Soll
//! uses Watchman as an efficient file-change notification source, replacing
//! `stat`-heavy directory walks with push-based change events.

pub mod client;
pub mod socket;

//! Shared test infrastructure for the filescope integration test suite.
//!
//! Provides re-usable helpers for the Layer 4 OSS repository test suite:
//! - [`harness`] — `RepoFixture` (pinned git clone) and `RepoSpec` (expected values)
//! - [`suite`] — `run_standard_suite` (5-step verification) and `collect_ts_files`
//! - [`repos`] — pinned OSS repository constants

pub mod harness;
pub mod parse_helper;
pub mod repos;
pub mod suite;

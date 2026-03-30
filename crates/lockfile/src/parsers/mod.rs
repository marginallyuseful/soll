//! Format-specific lockfile parser adapters.
//!
//! Each sub-module implements [`crate::parser::LockfileParser`] for one lockfile
//! format. All adapters normalise their format's native structure into the common
//! [`crate::types::ParsedLockfile`] representation.

pub mod bun;
pub mod npm;
pub mod pnpm;
pub mod yarn_berry;
pub mod yarn_classic;

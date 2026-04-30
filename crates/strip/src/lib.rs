//! `soll-strip` — strip non-essential edits (trivia, formatter noise, optionally
//! comments) between two versions of a TypeScript/TSX file.
//!
//! Given a `before` and `after` source pair, [`strip`] returns a single output
//! file: the `after` content, but with byte ranges that contain only
//! non-essential changes reverted to the `before` bytes. The output is a
//! regular file the caller can write to disk, feed to an LLM, or hash to
//! classify the change.
//!
//! See `docs/superpowers/specs/2026-04-30-soll-strip-design.md` for the full
//! design.

pub mod canonical;
pub mod emit;
pub mod error;
pub mod lcs;
pub mod options;
pub mod pair_walk;
pub mod parse;

pub use error::{ParseSide, StripError};
pub use options::{Language, StripOptions, StripOutput};

/// Strips non-essential changes between `before` and `after`, returning the
/// reconstructed file.
///
/// Stage 1 only in this scaffold: returns the `before` bytes verbatim when
/// the inputs are byte-identical, and returns `StripError::NotImplemented`
/// otherwise. Subsequent tasks fill in the real algorithm.
pub fn strip(
    before: &[u8],
    after: &[u8],
    _options: &StripOptions,
) -> Result<StripOutput, StripError> {
    if before == after {
        return Ok(StripOutput {
            bytes: before.to_vec(),
            essential_byte_count: 0,
            total_byte_count: before.len() as u64,
        });
    }
    Err(StripError::NotImplemented)
}

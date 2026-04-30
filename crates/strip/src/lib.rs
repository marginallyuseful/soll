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

use crate::emit::reconstruct;
use crate::pair_walk::pair_walk;
use crate::parse::parse_with_side;

pub use error::{ParseSide, StripError};
pub use options::{Language, StripOptions, StripOutput};

/// Strips non-essential changes between `before` and `after`, returning the
/// reconstructed file.
///
/// The pipeline:
/// 1. Validates both inputs are UTF-8 (`InvalidEncoding` on failure).
/// 2. Short-circuits when `before` is empty: returns `after` verbatim with
///    all bytes counted as essential (new-file case).
/// 3. Parses both sides with tree-sitter (`ParseFailed` on error).
/// 4. Runs [`pair_walk`] to identify essential and non-essential ranges.
/// 5. Runs [`reconstruct`] to splice before-bytes into non-essential ranges.
/// 6. Returns a [`StripOutput`] with byte counts.
pub fn strip(
    before: &[u8],
    after: &[u8],
    options: &StripOptions,
) -> Result<StripOutput, StripError> {
    if std::str::from_utf8(before).is_err() {
        return Err(StripError::InvalidEncoding {
            side: ParseSide::Before,
        });
    }
    if std::str::from_utf8(after).is_err() {
        return Err(StripError::InvalidEncoding {
            side: ParseSide::After,
        });
    }

    // Empty before means "no prior version" — emit after verbatim. Avoids
    // edge cases in tree-sitter parsing of empty input and matches the
    // spec's "new file" rule.
    if before.is_empty() {
        return Ok(StripOutput {
            bytes: after.to_vec(),
            essential_byte_count: after.len() as u64,
            total_byte_count: after.len() as u64,
        });
    }

    let before_tree = parse_with_side(before, options.language, ParseSide::Before)?;
    let after_tree = parse_with_side(after, options.language, ParseSide::After)?;

    let walk = pair_walk(
        &before_tree,
        before,
        &after_tree,
        after,
        options.strip_comments,
    );

    let bytes = reconstruct(before, after, &walk.essential_ranges, &walk.pairing);
    let essential_byte_count = walk
        .essential_ranges
        .iter()
        .map(|(s, e)| (*e as u64) - (*s as u64))
        .sum();
    let total_byte_count = bytes.len() as u64;

    Ok(StripOutput {
        bytes,
        essential_byte_count,
        total_byte_count,
    })
}

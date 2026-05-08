//! Tests for segment file format constants.
//!
//! These tests verify that the format constants match the documented layout
//! and that derived sizes are consistent.

use soll_store::segment::format::{
    Key, COMPRESSION_RAW, ENTRY_SIZE, FOOTER_SIZE, FORMAT_VERSION, HEADER_SIZE, MAGIC,
    TRAILER_MAGIC,
};

#[test]
fn magic_bytes_match() {
    assert_eq!(MAGIC, b"SLLB", "MAGIC must be b\"SLLB\"");
}

#[test]
fn trailer_magic_bytes_match() {
    assert_eq!(TRAILER_MAGIC, b"SLLE", "TRAILER_MAGIC must be b\"SLLE\"");
}

#[test]
fn format_version_is_one() {
    assert_eq!(FORMAT_VERSION, 1, "FORMAT_VERSION must be 1");
}

#[test]
fn compression_raw_is_zero() {
    assert_eq!(COMPRESSION_RAW, 0, "COMPRESSION_RAW must be 0");
}

#[test]
fn header_size_matches_layout() {
    assert_eq!(
        HEADER_SIZE, 12,
        "HEADER_SIZE must be 12 (4 magic + 4 version + 1 compression + 3 reserved)"
    );
}

#[test]
fn entry_size_matches_layout() {
    assert_eq!(
        ENTRY_SIZE, 20,
        "ENTRY_SIZE must be 20 (8 key + 8 offset + 4 len)"
    );
}

#[test]
fn footer_size_matches_layout() {
    assert_eq!(
        FOOTER_SIZE, 24,
        "FOOTER_SIZE must be 24 (8 index_off + 8 index_len + 4 entry_count + 4 trailer_magic)"
    );
}

#[test]
fn key_alias_is_eight_bytes() {
    assert_eq!(
        std::mem::size_of::<Key>(),
        8,
        "Key type alias must be exactly 8 bytes"
    );
}

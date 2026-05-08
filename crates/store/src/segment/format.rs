//! Segment file format constants and types.
//!
//! This module defines the v1 inline segment-file format: magic bytes, version,
//! header layout, footer offsets, and compression byte.
//!
//! ## Inline layout (little-endian, single file, single rename to publish)
//!
//! ```text
//! [magic:4][version:u32][compression:u8][reserved:[u8;3]][payloads:..][index_off:u64][index_len:u64][entry_count:u32][trailer_magic:4]
//! ```
//!
//! Index entries are fixed-size: `[key:[u8;8], offset:u64, len:u32]`.

/// Magic bytes identifying a soll segment file.
pub const MAGIC: &[u8; 4] = b"SLLB";

/// Trailer magic bytes at the end of the segment file.
pub const TRAILER_MAGIC: &[u8; 4] = b"SLLE";

/// Format version number. v1 uses raw postcard serialization.
pub const FORMAT_VERSION: u32 = 1;

/// Compression byte value for raw postcard (v1). All other values trigger skip-unparseable.
pub const COMPRESSION_RAW: u8 = 0;

/// Size of the segment file header: magic + version + compression + reserved.
pub const HEADER_SIZE: usize = 4 + 4 + 1 + 3;

/// Size of each index entry: key + offset + len.
pub const ENTRY_SIZE: usize = 8 + 8 + 4;

/// Size of the footer: index_off + index_len + entry_count + trailer_magic.
pub const FOOTER_SIZE: usize = 8 + 8 + 4 + 4;

/// Type alias for the 8-byte content hash key used in segment files.
pub type Key = [u8; 8];

/// Minimal read-only git object database.
///
/// This crate provides everything Soll needs to read git data without
/// depending on the git CLI or the gix crate:
///
/// - **Loose object reader** — zlib-decompressed files under `.git/objects/`
/// - **Pack file reader** — index v2 lookup, base objects, and delta resolution
///   (OFS_DELTA + REF_DELTA with full chain support)
/// - **Ref resolver** — loose refs, symbolic refs, packed-refs fallback
/// - **Commit parser** — extracts tree OID and parent OIDs
/// - **Tree parser + diff** — binary tree parsing, recursive merge-walk diff
/// - **Merge-base** — two-frontier BFS for common ancestor computation
///
/// The main entry point is [`GitOdb`], which composes all modules behind
/// a simple high-level API.
///
/// # Example
///
/// ```no_run
/// use soll_git_odb::GitOdb;
/// use std::path::Path;
///
/// let odb = GitOdb::open(Path::new("/path/to/repo")).unwrap();
/// let head = odb.resolve_ref("HEAD").unwrap();
/// ```
mod commit;
mod loose;
mod merge_base;
mod odb;
mod pack;
mod refs;
mod rev;
mod tree;
mod types;
mod util;

pub use odb::GitOdb;
pub use rev::RevError;
pub use tree::TreeEntry;
pub use types::{GitObject, ObjectKind};
pub use util::{bytes_to_hex, hex_to_bytes};

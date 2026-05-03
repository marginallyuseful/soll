//! Root-relative path type for stable, portable file addressing within a workspace.
//!
//! All paths in soll are stored as root-relative strings with forward-slash separators.
//! This ensures that graph keys, cache keys, and serialized output are consistent across
//! operating systems and reproducible across working-directory changes.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A path relative to the workspace root, stored as a forward-slash-separated string.
///
/// Why a newtype: raw `String` or `PathBuf` do not convey whether a path has been
/// normalised or made relative. `RootRelativePath` encodes both invariants in the type,
/// preventing callers from accidentally mixing absolute paths, OS-native separators, or
/// un-rooted fragments.
///
/// Use `RootRelativePath::from_absolute` to derive one from an absolute OS path, or
/// `RootRelativePath::new` when you already have a normalised relative string (e.g. when
/// deserialising from the cache).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RootRelativePath(String);

impl RootRelativePath {
    /// Create a `RootRelativePath` from a known-relative, already-normalised string.
    ///
    /// This constructor does **not** validate or normalise the input. Callers are
    /// responsible for ensuring the string uses forward slashes and is relative (no
    /// leading `/`). When constructing from an OS path, prefer `from_absolute` instead.
    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    /// Create a `RootRelativePath` from a forward-slash-separated string.
    ///
    /// Identical to [`new`](Self::new) but with a name that makes the intent explicit
    /// at call sites where the string is known to already use forward slashes (e.g.
    /// test fixtures, deserialized values from the cache).
    pub fn from_forward_slash(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    /// Return the inner path string as a `&str`.
    ///
    /// Use this when you need the normalised relative path for display, hashing, or
    /// cache-key construction without allocating.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Derive a root-relative path by stripping `root` from `absolute`.
    ///
    /// Returns `None` when `absolute` is not underneath `root`, making it safe to call
    /// on arbitrary OS paths without panicking. On success the returned path uses
    /// forward-slash separators so it is portable across platforms.
    ///
    /// # Example
    /// ```
    /// # use soll_core::path::RootRelativePath;
    /// # use std::path::Path;
    /// let rel = RootRelativePath::from_absolute(
    ///     Path::new("/ws/project/src/lib.rs"),
    ///     Path::new("/ws/project"),
    /// );
    /// assert_eq!(rel.unwrap().as_str(), "src/lib.rs");
    /// ```
    pub fn from_absolute(absolute: &Path, root: &Path) -> Option<Self> {
        let stripped = absolute.strip_prefix(root).ok()?;
        // Convert OS-native separators to forward slashes for portability.
        let forward_slashed = stripped
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        Some(Self(forward_slashed))
    }

    /// Reconstruct an absolute `PathBuf` by joining this relative path onto `root`.
    ///
    /// Useful when you need to open a file on disk and only have the root-relative key.
    /// The resulting path uses the OS-native separator as returned by `PathBuf::join`.
    pub fn to_path(&self, root: &Path) -> PathBuf {
        if self.0.is_empty() {
            root.to_path_buf()
        } else {
            root.join(&self.0)
        }
    }
}

/// Normalises a path by resolving `.` and `..` components lexically.
///
/// Unlike [`std::fs::canonicalize`], this does not touch the filesystem and does
/// not resolve symlinks, so it works on paths that may not exist yet. Use it to
/// ensure that two paths referring to the same file produce the same string when
/// interned, which is critical for correct `imported_by` reverse-index lookups.
///
/// # Examples
/// ```
/// # use std::path::{Path, PathBuf};
/// # use soll_core::path::normalize_path;
/// assert_eq!(
///     normalize_path(Path::new("/a/b/../c/./d.ts")),
///     PathBuf::from("/a/c/d.ts"),
/// );
/// ```
pub fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut components: Vec<std::ffi::OsString> = Vec::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                components.pop();
            }
            Component::CurDir => {}
            _ => components.push(c.as_os_str().to_owned()),
        }
    }
    components.iter().collect()
}

impl std::fmt::Display for RootRelativePath {
    /// Format the path as its inner forward-slash string, suitable for user-facing output.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for RootRelativePath {
    /// Borrow the inner string slice, enabling use in generic string APIs.
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// A caller-supplied path normalised against a workspace root.
///
/// Bundles the workspace root with the root-relative form of the path so
/// consumers can ask for either representation without re-passing the root
/// or re-deriving the relative form. Constructed from any caller-supplied
/// string via [`WorkspacePath::from_input`] — that constructor accepts both
/// absolute paths (stripped of `root`) and root-relative paths (used as-is).
///
/// # Why this exists
///
/// Several call sites need both the root-relative form (for interner lookups,
/// graph keys, hash table membership) and the absolute form (for `vfs.read`
/// or `std::fs` calls) of the same input. Without this type, every site does
/// `to_root_relative(...)` followed by `root.join(...)` or
/// [`RootRelativePath::to_path`] passing the same root twice. `WorkspacePath`
/// hoists the root into the value, so the conversions are field accesses.
///
/// # Lifetime
///
/// Borrows the root for the lifetime of the value. Designed for transient,
/// per-call use within a function body — not for long-term storage. For a
/// long-lived identifier use [`RootRelativePath`] directly.
pub struct WorkspacePath<'a> {
    /// Root-relative form of the path.
    rel: RootRelativePath,
    /// Workspace root the path is anchored to.
    root: &'a Path,
}

impl<'a> WorkspacePath<'a> {
    /// Build a `WorkspacePath` from any caller-supplied path string.
    ///
    /// Always tries to strip `root` from the input (after lexical
    /// `.`/`..` normalisation). Concretely:
    ///
    /// - **Absolute paths under `root`** → `root` prefix stripped, separators
    ///   converted to forward slashes for portability.
    /// - **Relative paths whose first components match `root`** (e.g. test
    ///   fixtures using `"project/foo.ts"` with root `"project"`) → the same
    ///   prefix-strip applies.
    /// - **Anything else** (truly root-relative input, or paths outside
    ///   `root`) → preserved verbatim as the rel form.
    ///
    /// The strip-prefix is implemented via `RootRelativePath::from_absolute`,
    /// which is a misnomer — it works on any path that has `root` as a
    /// component prefix, not just absolute ones.
    ///
    /// # Example
    /// ```
    /// # use soll_core::path::WorkspacePath;
    /// # use std::path::{Path, PathBuf};
    /// let root = Path::new("/ws/project");
    /// let p = WorkspacePath::from_input("/ws/project/src/lib.rs", root);
    /// assert_eq!(p.as_rel_str(), "src/lib.rs");
    /// assert_eq!(p.to_abs(), PathBuf::from("/ws/project/src/lib.rs"));
    /// ```
    pub fn from_input(path: &str, root: &'a Path) -> Self {
        // Always normalise then strip-prefix. Falls back to the input
        // string when stripping fails (path is not under root, or is
        // already root-relative without a root prefix).
        let rel = RootRelativePath::from_absolute(&normalize_path(Path::new(path)), root)
            .unwrap_or_else(|| RootRelativePath::new(path));
        Self { rel, root }
    }

    /// Consume the `WorkspacePath` and return the owned root-relative form.
    ///
    /// Useful when the caller needs to store the relative path beyond the
    /// lifetime of the borrow on `root` (e.g. inserting into a hash table or
    /// constructing a [`FileNode`]). When you only need a borrowed view,
    /// prefer [`as_rel`](Self::as_rel) or [`as_rel_str`](Self::as_rel_str).
    pub fn into_rel(self) -> RootRelativePath {
        self.rel
    }

    /// The workspace-root-relative form (e.g. `"src/lib.rs"`).
    pub fn as_rel(&self) -> &RootRelativePath {
        &self.rel
    }

    /// The workspace-root-relative form as a string slice.
    pub fn as_rel_str(&self) -> &str {
        self.rel.as_str()
    }

    /// Reconstruct the absolute `PathBuf` by joining the relative form onto
    /// the workspace root.
    ///
    /// Equivalent to `self.as_rel().to_path(self.root())` but avoids the need
    /// for the caller to re-pass the root.
    pub fn to_abs(&self) -> PathBuf {
        self.rel.to_path(self.root)
    }

    /// The workspace root this path is anchored to.
    pub fn root(&self) -> &Path {
        self.root
    }
}

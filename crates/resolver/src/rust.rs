//! Rust module resolver — intra-crate and cross-crate.
//!
//! Maps Rust module paths to concrete `.rs` source files within a single crate
//! or across workspace crates.  The resolver handles all path kinds recognised
//! by the Rust module system:
//!
//! - `mod` declarations (`ModDeclaration`)
//! - `crate::` paths (`CrateRelative`)
//! - `super::` paths (`SuperRelative`)
//! - `self::` paths (`SelfRelative`)
//! - external crate use paths (`ExternCrate`)
//! - `extern crate foo;` items (`ExternCrateDecl`)
//! - `#[macro_use] extern crate foo;` items (`MacroUse`)
//!
//! `#[path = "…"]` overrides on `mod` declarations are also supported.
//!
//! # How module directories work
//!
//! Rust's module system ties a file's "module directory" (the directory in which
//! its child modules live) to its filename:
//!
//! | File                | Module directory |
//! |---------------------|-----------------|
//! | `src/lib.rs`        | `src/`          |
//! | `src/main.rs`       | `src/`          |
//! | `tests/foo.rs`      | `tests/`        |
//! | `tests/foo/main.rs` | `tests/foo/`    |
//! | `src/foo/mod.rs`    | `src/foo/`      |
//! | `src/foo.rs`        | `src/foo/`      |
//!
//! All resolution kinds use this rule when deriving the starting directory.
//!
//! # Cross-crate resolution
//!
//! `ExternCrate` and `ExternCrateDecl` look up the first `::` segment of the
//! specifier in `workspace_crates`.  When found, the crate's entry point
//! (`src/lib.rs` preferred, `src/main.rs` as fallback) is returned as
//! [`ResolvedModule::Source`].  When not found, [`ResolvedModule::External`] is
//! returned so the graph engine can record the third-party dependency.
//!
//! `MacroUse` always returns [`ResolvedModule::External`].  Proc-macro crates
//! are never walked as source import edges — only the use site matters.
//!
//! ## DepScope and workspace_crates pre-filtering
//!
//! The `workspace_crates` map passed to [`RustResolver::new`] is expected to be
//! **already filtered by the caller (reducer)** according to `dep_scope`:
//!
//! - `DepScope::Prod` → `workspace_crates` contains only production crates.
//! - `DepScope::Dev` → `workspace_crates` contains both production and dev crates.
//!
//! The resolver itself does not re-filter; it resolves whatever is present in the
//! map and returns `External` for anything absent.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use soll_core::vfs::Vfs;
use soll_core::{Diagnostic, ErrorCode, FileId, Interner};
use soll_parser::rust::{inline_segment_parts, split_mod_declaration_specifier};

use crate::cargo_targets::{cargo_targets, TargetKind};
use crate::types::{Resolve, ResolvedModule};

/// Whether a crate is a production or development dependency.
///
/// Carried by [`RustResolver`] so the graph engine can later decide whether
/// to include dev-only edges in the affected-set computation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DepScope {
    /// The crate is a regular (non-dev) dependency.
    Prod,
    /// The crate is a dev-only dependency (e.g. `[dev-dependencies]`).
    Dev,
}

/// Classifies the syntactic origin of a Rust import specifier.
///
/// The Rust parser (RUST-P01) attaches one of these variants to every import
/// it extracts so the resolver knows which resolution algorithm to apply.
/// Having an explicit kind avoids ambiguous heuristics such as "does this
/// specifier start with `crate`?".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RustImportKind {
    /// A bare `mod bar;` or `mod bar { … }` declaration inside a file.
    ///
    /// The module `bar` is looked up relative to the declaring file's module
    /// directory (see module-level docs). A `#[path = "…"]` attribute may
    /// redirect the lookup.
    ModDeclaration,
    /// A `use crate::…` path or a `crate::foo::bar` type reference.
    ///
    /// Resolution starts from the crate source directory (`crate_src_dir`).
    CrateRelative,
    /// A `use super::…` path.
    ///
    /// Resolution starts from the parent module directory of the calling file.
    SuperRelative,
    /// A `use self::…` path.
    ///
    /// Resolution starts from the current module's own directory (same as the
    /// calling file's module directory).
    SelfRelative,
    /// A `use serde::…` path that refers to an external crate.
    ///
    /// The first `::` segment is looked up in `workspace_crates`.  When found,
    /// the crate's entry point is returned as [`ResolvedModule::Source`].
    /// When not found, [`ResolvedModule::External`] is returned with the first
    /// segment as the package name.
    ExternCrate,
    /// An `extern crate foo;` item declaration.
    ///
    /// Resolved identically to [`ExternCrate`](Self::ExternCrate): the crate
    /// name is looked up in `workspace_crates` and returns `Source` or
    /// `External` accordingly.
    ExternCrateDecl,
    /// A `#[macro_use] extern crate foo;` declaration.
    ///
    /// Always returns [`ResolvedModule::External`].  Proc-macro crates are not
    /// walked as source import edges — the macro use site is the relevant node.
    MacroUse,
}

/// Resolves Rust module paths to source files within a single crate or across
/// workspace crates.
///
/// Constructed once per crate being analysed and reused across all import
/// edges in that crate.  All filesystem access goes through the [`Vfs`] trait
/// object, enabling in-memory testing without touching the real disk.
///
/// # Usage
///
/// ```ignore
/// use std::collections::HashMap;
/// use std::path::PathBuf;
/// use soll_resolver::rust::{DepScope, RustImportKind, RustResolver};
///
/// let resolver = RustResolver::new(
///     PathBuf::from("/repo/src/lib.rs"),
///     PathBuf::from("/repo/src"),
///     HashMap::new(), // populate with workspace crates for cross-crate edges
///     DepScope::Prod,
/// );
/// ```
#[derive(Debug)]
pub struct RustResolver {
    /// Absolute path to the crate entry file (`src/lib.rs` or `src/main.rs`).
    ///
    /// Used to determine whether a file is the crate root (which has `src/`
    /// as its module directory rather than a sibling directory named after
    /// the file stem).
    crate_root: PathBuf,

    /// Absolute path to the crate source directory (e.g. `/repo/src`).
    ///
    /// `CrateRelative` paths start resolution from this directory.
    crate_src_dir: PathBuf,

    /// Absolute paths of the other Cargo target roots of the package
    /// (`tests/<stem>.rs`, `tests/<name>/main.rs`, `src/bin/…`, `benches/…`,
    /// `examples/…`, declared `path`s). Each is a module root like `crate_root`.
    target_roots: Vec<PathBuf>,

    /// Map from crate name to the root directory of that crate within the
    /// workspace.  Pre-filtered by the caller according to `dep_scope` — see
    /// module-level docs for the filtering contract.
    workspace_crates: Arc<HashMap<String, PathBuf>>,

    /// Whether this crate is a production or development dependency.
    ///
    /// Carried so the graph engine can inspect it when deciding whether to
    /// include dev-only edges in the affected-set computation.  The resolver
    /// itself does not filter `workspace_crates` by scope.
    #[allow(dead_code)]
    dep_scope: DepScope,

    path_loaded_files: Arc<HashSet<PathBuf>>,

    lib_entries: LibEntries,
}

type EntryMap = HashMap<PathBuf, Option<PathBuf>>;

#[derive(Debug, Clone, Default)]
pub struct LibEntries {
    entries: Option<Arc<Mutex<EntryMap>>>,
}

impl LibEntries {
    pub fn enabled() -> Self {
        Self {
            entries: Some(Arc::default()),
        }
    }

    fn entry_of(&self, crate_dir: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
        let entries = self.entries.as_ref()?;
        entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(crate_dir.to_path_buf())
            .or_insert_with(|| custom_lib_entry(crate_dir, vfs))
            .clone()
    }
}

impl RustResolver {
    /// Creates a new `RustResolver` for a single crate.
    ///
    /// * `crate_root` — absolute path to `src/lib.rs` or `src/main.rs`.
    /// * `crate_src_dir` — absolute path to the crate's source directory.
    /// * `workspace_crates` — map of crate names to their root directories for
    ///   cross-crate resolution (RUST-009).
    /// * `dep_scope` — whether the crate is a prod or dev dependency.
    pub fn new(
        crate_root: PathBuf,
        crate_src_dir: PathBuf,
        workspace_crates: impl Into<Arc<HashMap<String, PathBuf>>>,
        dep_scope: DepScope,
    ) -> Self {
        Self {
            crate_root,
            crate_src_dir,
            target_roots: Vec::new(),
            workspace_crates: workspace_crates.into(),
            dep_scope,
            path_loaded_files: Arc::default(),
            lib_entries: LibEntries::default(),
        }
    }

    pub fn with_lib_entries(mut self, lib_entries: LibEntries) -> Self {
        self.lib_entries = lib_entries;
        self
    }

    /// Declares the Cargo target roots of the package so that `mod` and
    /// `self::` resolution treats each as a module root, like `crate_root`.
    pub fn with_target_roots(mut self, target_roots: Vec<PathBuf>) -> Self {
        self.target_roots = target_roots;
        self
    }

    pub fn with_path_loaded_files(mut self, files: Arc<HashSet<PathBuf>>) -> Self {
        self.path_loaded_files = files;
        self
    }

    /// Resolves a module specifier with an explicit import kind and optional
    /// `#[path]` override.
    ///
    /// This is the primary entry point for the reducer, which has already
    /// extracted the kind from the parser annotation.  The `Resolve` trait's
    /// `resolve()` method is a lower-fidelity fallback for callers that lack
    /// kind information.
    ///
    /// * `specifier` — the raw module path string (e.g. `"bar"`, `"models::user"`).
    /// * `from_file` — absolute path of the file containing the import.
    /// * `kind` — syntactic origin of the import.
    /// * `path_override` — value of `#[path = "…"]` if present, `None` otherwise.
    /// * `interner` — used to intern the resolved path into a [`FileId`].
    /// * `vfs` — filesystem abstraction for probing candidate paths.
    pub fn resolve_with_kind(
        &self,
        specifier: &str,
        from_file: &Path,
        kind: RustImportKind,
        path_override: Option<&str>,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        match kind {
            RustImportKind::ModDeclaration => {
                self.resolve_mod_declaration(specifier, from_file, path_override, interner, vfs)
            }
            RustImportKind::CrateRelative => {
                self.resolve_crate_relative(specifier, from_file, interner, vfs)
            }
            RustImportKind::SuperRelative => {
                self.resolve_super_relative(specifier, from_file, interner, vfs)
            }
            RustImportKind::SelfRelative => {
                self.resolve_self_relative(specifier, from_file, interner, vfs)
            }
            RustImportKind::ExternCrate | RustImportKind::ExternCrateDecl => {
                self.resolve_extern_crate(specifier, from_file, interner, vfs)
            }
            RustImportKind::MacroUse => {
                // Proc-macro crates are not walked as source import edges.
                // Return External so the graph engine records the dependency
                // without trying to traverse the macro crate's source tree.
                let pkg = first_segment(specifier);
                Ok(ResolvedModule::External {
                    package_name: pkg.to_string(),
                })
            }
        }
    }

    pub fn included_mod_declaration_alternative(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Option<ResolvedModule> {
        let (inline_modules, name) = split_mod_declaration_specifier(specifier);
        if !inline_modules.is_empty() {
            return None;
        }
        let file_dir = from_file.parent()?;
        if self.has_parent_module_file(file_dir, vfs) {
            return None;
        }
        let module_dir = self.module_dir_of(from_file);
        included_module_candidate(name, from_file, &module_dir, vfs)
            .map(|candidate| make_source(candidate, interner))
    }

    fn has_parent_module_file(&self, dir: &Path, vfs: &dyn Vfs) -> bool {
        let is_root_dir = |root: &Path| root.parent() == Some(dir);
        if is_root_dir(&self.crate_root) || self.target_roots.iter().any(|root| is_root_dir(root)) {
            return true;
        }
        vfs.is_file(&dir.with_extension("rs")) || vfs.is_file(&dir.join("mod.rs"))
    }

    // ──────────────────────────────────────────────────────────────────────────
    // ExternCrate / ExternCrateDecl
    // ──────────────────────────────────────────────────────────────────────────

    /// Resolves a cross-crate specifier (`use foo::bar` or `extern crate foo`).
    ///
    /// Extracts the first `::` segment (the crate name) and looks it up in
    /// `workspace_crates`.  When found, probes for the crate's entry point:
    ///
    /// 1. `{crate_dir}/src/lib.rs` — library crate (preferred).
    /// 2. `{crate_dir}/src/main.rs` — binary crate (fallback).
    ///
    /// Returns [`ResolvedModule::Source`] when an entry point is found,
    /// [`ResolvedModule::External`] when the crate name is not in
    /// `workspace_crates`, and [`Err`] when the crate is in the workspace but
    /// has no recognisable entry point (indicates a misconfigured workspace).
    fn resolve_extern_crate(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        let pkg = without_raw_prefix(first_segment(specifier));

        let Some(crate_dir) = self.workspace_crates.get(pkg) else {
            // Not a workspace crate — record as an external dependency.
            return Ok(ResolvedModule::External {
                package_name: pkg.to_string(),
            });
        };

        // Probe lib.rs first (library crate), then main.rs (binary crate).
        for entry in &["src/lib.rs", "src/main.rs"] {
            let candidate = crate_dir.join(entry);
            if vfs.is_file(&candidate) {
                return Ok(make_source(candidate, interner));
            }
        }

        if let Some(candidate) = self.lib_entries.entry_of(crate_dir, vfs) {
            return Ok(make_source(candidate, interner));
        }

        // The crate is listed in the workspace but has no entry point — this
        // indicates a misconfigured workspace rather than a missing dependency.
        Err(unresolved(
            pkg,
            from_file,
            format!(
                "workspace crate '{}' found at '{}' but has no src/lib.rs or src/main.rs",
                pkg,
                crate_dir.display()
            ),
        ))
    }

    // ──────────────────────────────────────────────────────────────────────────
    // ModDeclaration
    // ──────────────────────────────────────────────────────────────────────────

    /// Resolves a `mod <name>;` declaration.
    ///
    /// The candidate paths are derived from the declaring file's *module directory*:
    /// - `<module_dir>/<name>.rs` — the inline module file.
    /// - `<module_dir>/<name>/mod.rs` — the directory module file.
    ///
    /// A `name` of the form `mod a::b` is a `mod b;` inside the inline module `a`,
    /// and its module directory is `<module_dir>/a`.
    ///
    /// When a `#[path]` override is present the relative `path_override` value is
    /// joined to the folder of the declaring file, as rustc does for a `mod`
    /// outside an inline module, and to the module directory for a `mod` inside
    /// an inline module, instead of probing the two conventional candidates.
    ///
    /// If **both** `<name>.rs` and `<name>/mod.rs` exist, `<name>.rs` wins and a
    /// warning is signalled via the returned `Ok(Source)` path (the warning itself
    /// is logged at the call site; the return value is the resolved path).
    fn resolve_mod_declaration(
        &self,
        name: &str,
        from_file: &Path,
        path_override: Option<&str>,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        let (inline_modules, name) = split_mod_declaration_specifier(name);
        let module_dir = self.inline_module_dir(inline_modules, from_file);

        if let Some(override_path) = path_override {
            let base = if inline_modules.is_empty() {
                from_file.parent().unwrap_or(Path::new("."))
            } else {
                module_dir.as_path()
            };
            let candidate = base.join(override_path);
            if vfs.is_file(&candidate) {
                return Ok(make_source(candidate, interner));
            }
            return Err(unresolved(
                name,
                from_file,
                format!("path override '{}' not found", override_path),
            ));
        }

        let name = without_raw_prefix(name);
        let file_candidate = module_dir.join(format!("{}.rs", name));
        let mod_candidate = module_dir.join(name).join("mod.rs");

        let file_exists = vfs.is_file(&file_candidate);
        let mod_exists = vfs.is_file(&mod_candidate);

        match (file_exists, mod_exists) {
            (true, _) => {
                // file_candidate wins; ambiguous case (both exist) also resolved here
                // — the caller can detect ambiguity by checking whether mod_candidate
                // also exists when it needs to emit a diagnostic.
                Ok(make_source(file_candidate, interner))
            }
            (false, true) => Ok(make_source(mod_candidate, interner)),
            (false, false) => match included_module_candidate(name, from_file, &module_dir, vfs) {
                Some(candidate) => Ok(make_source(candidate, interner)),
                None => Err(unresolved(
                    name,
                    from_file,
                    format!(
                        "neither '{}.rs' nor '{}/mod.rs' found in '{}'",
                        name,
                        name,
                        module_dir.display()
                    ),
                )),
            },
        }
    }

    fn inline_module_dir(&self, inline_modules: &str, from_file: &Path) -> PathBuf {
        let mut dir: Option<PathBuf> = None;
        for segment in inline_modules.split("::").filter(|part| !part.is_empty()) {
            let (name, path) = inline_segment_parts(segment);
            dir = Some(match (path, dir) {
                (Some(path), Some(dir)) => dir.join(path),
                (Some(path), None) => from_file.parent().unwrap_or(Path::new(".")).join(path),
                (None, dir) => dir
                    .unwrap_or_else(|| self.module_dir_of(from_file))
                    .join(without_raw_prefix(name)),
            });
        }
        dir.unwrap_or_else(|| self.module_dir_of(from_file))
    }

    // ──────────────────────────────────────────────────────────────────────────
    // CrateRelative
    // ──────────────────────────────────────────────────────────────────────────

    /// Resolves a `crate::seg1::seg2` path.
    ///
    /// Segments separated by `::` are walked as directories from
    /// `crate_src_dir`.  The final segment is probed as `<seg>.rs` then
    /// `<seg>/mod.rs`.
    fn resolve_crate_relative(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        self.resolve_crate_relative_from(&self.crate_src_dir, specifier, from_file, interner, vfs)
    }

    pub fn resolve_crate_relative_from(
        &self,
        base_dir: &Path,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        let segments: Vec<&str> = specifier.split("::").collect();
        self.probe_segments(base_dir, &segments, specifier, from_file, interner, vfs)
    }

    // ──────────────────────────────────────────────────────────────────────────
    // SuperRelative
    // ──────────────────────────────────────────────────────────────────────────

    /// Resolves a `super::name` path.
    ///
    ///
    ///
    fn resolve_super_relative(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        let (super_dir, segments) = super_dir_and_segments(specifier, from_file);
        let probed =
            self.probe_segments(&super_dir, &segments, specifier, from_file, interner, vfs);
        if probed.is_ok() || segments != [""] {
            return probed;
        }
        match file_module_of_dir(&super_dir) {
            Some(module_file) if vfs.is_file(&module_file) => {
                Ok(make_source(module_file, interner))
            }
            _ => probed,
        }
    }

    pub fn resolve_super_relative_from_grandparent_dir(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Option<ResolvedModule> {
        let containing_dir = from_file.parent()?;
        let mut dir = containing_dir
            .parent()
            .unwrap_or(containing_dir)
            .to_path_buf();
        let segments: Vec<&str> = specifier.split("::").collect();
        let (last, parents) = segments.split_last()?;
        for seg in parents {
            dir = dir.join(without_raw_prefix(seg));
        }
        let last = without_raw_prefix(last);
        [
            dir.join(format!("{last}.rs")),
            dir.join(last).join("mod.rs"),
        ]
        .into_iter()
        .find(|candidate| vfs.is_file(candidate))
        .map(|candidate| make_source(candidate, interner))
    }

    pub fn module_file_of_item(
        &self,
        specifier: &str,
        from_file: &Path,
        kind: RustImportKind,
        vfs: &dyn Vfs,
    ) -> Option<PathBuf> {
        match kind {
            RustImportKind::CrateRelative => self
                .in_crate_root_tree(from_file)
                .then(|| self.crate_root.clone()),
            RustImportKind::SuperRelative => {
                let (super_dir, _) = super_dir_and_segments(specifier, from_file);
                self.module_file_of_dir(&super_dir, vfs)
            }
            _ => None,
        }
    }

    fn in_crate_root_tree(&self, file: &Path) -> bool {
        let Some(root_dir) = self.crate_root.parent() else {
            return false;
        };
        file.starts_with(root_dir)
            && !file.starts_with(root_dir.join("bin"))
            && !self.target_roots.iter().any(|root| root == file)
    }

    fn module_file_of_dir(&self, dir: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
        if self.crate_root.parent() == Some(dir) {
            return Some(self.crate_root.clone());
        }
        let name = dir.file_name()?.to_str()?;
        let file = dir.with_file_name(format!("{name}.rs"));
        if vfs.is_file(&file) {
            return Some(file);
        }
        let mod_file = dir.join("mod.rs");
        vfs.is_file(&mod_file).then_some(mod_file)
    }

    // ──────────────────────────────────────────────────────────────────────────
    // SelfRelative
    // ──────────────────────────────────────────────────────────────────────────

    /// Resolves a `self::name` path.
    ///
    /// `self` refers to the current module itself, so child items live inside
    /// the current file's module directory.
    ///
    /// - For `src/foo.rs` (module `foo`): module dir is `src/foo/`.
    /// - For `src/foo/mod.rs` (module `foo`): module dir is `src/foo/`.
    fn resolve_self_relative(
        &self,
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        let module_dir = self.module_dir_of(from_file);
        let segments: Vec<&str> = specifier.split("::").collect();
        self.probe_segments(&module_dir, &segments, specifier, from_file, interner, vfs)
    }

    // ──────────────────────────────────────────────────────────────────────────
    // Shared helpers
    // ──────────────────────────────────────────────────────────────────────────

    /// Computes the *module directory* for `file`.
    ///
    /// This is the directory in which `file`'s child modules live:
    ///
    /// | File                        | Module directory        |
    /// |-----------------------------|------------------------|
    /// | `src/lib.rs` / `main.rs`    | `src/`                 |
    /// | any other target root       | its parent directory   |
    /// | `src/foo/mod.rs`            | `src/foo/`             |
    /// | `src/foo.rs` (non-root)     | `src/foo/`             |
    fn module_dir_of(&self, file: &Path) -> PathBuf {
        let file_name = file.file_name().unwrap_or_default();

        // Crate root or any other Cargo target root — module dir is the parent.
        if file == self.crate_root || self.target_roots.iter().any(|root| root == file) {
            return file.parent().unwrap_or(Path::new(".")).to_path_buf();
        }

        // mod.rs — module dir is its own parent directory.
        if file_name == "mod.rs" || self.path_loaded_files.contains(file) {
            return file.parent().unwrap_or(Path::new(".")).to_path_buf();
        }

        // Regular .rs file — module dir is a sibling directory with the same stem.
        let stem = file.file_stem().unwrap_or_default();
        file.parent().unwrap_or(Path::new(".")).join(stem)
    }

    /// Walks `segments` as path components starting from `base_dir`.
    ///
    fn probe_segments(
        &self,
        base_dir: &Path,
        segments: &[&str],
        specifier: &str,
        from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        if segments.is_empty() {
            return Err(unresolved(
                specifier,
                from_file,
                "empty specifier".to_string(),
            ));
        }

        for len in (1..=segments.len()).rev() {
            let mut dir = base_dir.to_path_buf();
            for seg in &segments[..len - 1] {
                dir = dir.join(without_raw_prefix(seg));
            }
            let last = without_raw_prefix(segments[len - 1]);
            let file_candidate = dir.join(format!("{}.rs", last));
            if vfs.is_file(&file_candidate) {
                return Ok(make_source(file_candidate, interner));
            }
            let mod_candidate = dir.join(last).join("mod.rs");
            if vfs.is_file(&mod_candidate) {
                return Ok(make_source(mod_candidate, interner));
            }
        }

        let mut dir = base_dir.to_path_buf();
        for seg in &segments[..segments.len() - 1] {
            dir = dir.join(without_raw_prefix(seg));
        }
        let last = without_raw_prefix(segments[segments.len() - 1]);
        Err(unresolved(
            specifier,
            from_file,
            format!(
                "neither '{}.rs' nor '{}/mod.rs' found in '{}'",
                last,
                last,
                dir.display()
            ),
        ))
    }
}

impl Resolve for RustResolver {
    /// Attempts resolution without a kind annotation.
    ///
    /// Since this method receives no [`RustImportKind`], it cannot determine
    /// the intra-crate resolution algorithm.  It checks `workspace_crates`
    /// first (treating the first segment as a crate name) and falls back to
    /// returning [`ResolvedModule::External`] for the first segment.
    ///
    /// The reducer always calls [`resolve_with_kind`](RustResolver::resolve_with_kind)
    /// directly; this implementation satisfies the trait contract and handles
    /// ad-hoc callers that lack kind information.
    fn resolve(
        &self,
        specifier: &str,
        _from_file: &Path,
        interner: &mut Interner,
        vfs: &dyn Vfs,
    ) -> Result<ResolvedModule, Diagnostic> {
        // Check workspace_crates for a matching extern crate.
        let pkg = without_raw_prefix(first_segment(specifier));
        if let Some(crate_root_dir) = self.workspace_crates.get(pkg) {
            // Probe lib.rs and main.rs inside the crate root directory.
            for entry in &["src/lib.rs", "src/main.rs"] {
                let candidate = crate_root_dir.join(entry);
                if vfs.is_file(&candidate) {
                    return Ok(make_source(candidate, interner));
                }
            }
            if let Some(candidate) = self.lib_entries.entry_of(crate_root_dir, vfs) {
                return Ok(make_source(candidate, interner));
            }
        }

        // No kind information available — return External so the graph engine
        // can record the dependency without breaking the pipeline.
        Ok(ResolvedModule::External {
            package_name: pkg.to_string(),
        })
    }
}

// ──────────────────────────────────────────────────────────────────────────────
// Private helpers
// ──────────────────────────────────────────────────────────────────────────────

fn custom_lib_entry(crate_dir: &Path, vfs: &dyn Vfs) -> Option<PathBuf> {
    cargo_targets(crate_dir, vfs)
        .into_iter()
        .find(|target| target.kind == TargetKind::Lib)
        .map(|target| target.root)
        .filter(|root| vfs.is_file(root))
}

fn included_module_candidate(
    name: &str,
    from_file: &Path,
    module_dir: &Path,
    vfs: &dyn Vfs,
) -> Option<PathBuf> {
    let file_dir = from_file.parent()?;
    if file_dir == module_dir {
        return None;
    }
    [
        file_dir.join(format!("{name}.rs")),
        file_dir.join(name).join("mod.rs"),
    ]
    .into_iter()
    .find(|candidate| vfs.is_file(candidate))
}

fn super_dir_and_segments<'s>(specifier: &'s str, from_file: &Path) -> (PathBuf, Vec<&'s str>) {
    let containing_dir = from_file.parent().unwrap_or(Path::new("."));
    let mut super_dir = if from_file.file_name().is_some_and(|name| name == "mod.rs") {
        containing_dir.parent().unwrap_or(containing_dir)
    } else {
        containing_dir
    }
    .to_path_buf();
    let mut segments: Vec<&str> = specifier.split("::").collect();
    while segments.len() > 1 && segments[0] == "super" {
        super_dir = super_dir.parent().unwrap_or(&super_dir).to_path_buf();
        segments.remove(0);
    }
    (super_dir, segments)
}

/// Interns `path` and wraps it in [`ResolvedModule::Source`].
///
/// Uses [`FileId::new`] with the absolute path string because this resolver
/// operates on absolute paths and does not have access to the workspace root
/// needed to strip it.  The reducer (which owns the workspace root) converts
/// the absolute path to a root-relative [`FileId`] before inserting it into
/// the graph.
fn make_source(path: PathBuf, interner: &mut Interner) -> ResolvedModule {
    let id = FileId::new(interner.intern(path.to_string_lossy().as_ref()));
    ResolvedModule::Source { file_id: id, path }
}

/// Builds an [`ErrorCode::UnresolvedImport`] diagnostic.
///
/// Attaches `from_file` as the originating file so the CLI can display the
/// location where the unresolvable import appeared.
fn unresolved(name: &str, from_file: &Path, detail: String) -> Diagnostic {
    Diagnostic::new(
        ErrorCode::UnresolvedImport,
        format!("unresolved module '{}': {}", name, detail),
    )
    .with_file(from_file.display().to_string())
}

/// Returns the first `::` segment of `specifier`, or the whole string.
///
/// Used to extract the crate name from paths like `serde::de::Deserialize`.
fn without_raw_prefix(segment: &str) -> &str {
    segment.strip_prefix("r#").unwrap_or(segment)
}

fn file_module_of_dir(dir: &Path) -> Option<PathBuf> {
    let name = dir.file_name()?.to_str()?;
    Some(dir.parent()?.join(format!("{name}.rs")))
}

fn first_segment(specifier: &str) -> &str {
    specifier.split("::").next().unwrap_or(specifier)
}

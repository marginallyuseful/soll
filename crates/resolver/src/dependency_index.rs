//! Dependency index for resolving bare package specifiers against lockfile data.
//!
//! [`DependencyIndex`] is the trait that specifier reducers use to check whether
//! a bare import (`"lodash"`, `"@scope/pkg"`) refers to an installed external
//! package. [`LockfileDependencyIndex`] is the concrete implementation backed
//! by a `HashMap` populated from parsed lockfile data.
//!
//! The [`EXTERNAL_DEP`] typed annotation key is used when the
//! `PackageManagerReducer` attaches an [`ExternalDependency`] to a graph edge.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use soll_core::{AnnotationKey, TypeTag};

/// Typed annotation key for external dependency metadata on graph edges.
///
/// Used with [`Annotations::set_typed`] by the `PackageManagerReducer` to
/// attach [`ExternalDependency`] metadata to graph edges that resolve to
/// external packages. The [`TypeTag::ExternalDependency`] discriminant
/// prevents accidental cross-type deserialization.
///
/// Consumers query `edge.annotations.get(&EXTERNAL_DEP)` to retrieve
/// the package name and version for an external import.
pub const EXTERNAL_DEP: AnnotationKey<ExternalDependency> =
    AnnotationKey::new("external-dep", TypeTag::ExternalDependency);

/// Metadata for an external (third-party) package found in a lockfile.
///
/// Stored as an edge annotation (under [`EXTERNAL_DEP`]) when the
/// `PackageManagerReducer` resolves a bare specifier to an installed package.
/// Serializable via postcard so it can round-trip through the annotations bag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalDependency {
    /// The canonical package name (e.g. `"lodash"`, `"@trpc/server"`).
    pub package_name: String,
    /// The resolved version string from the lockfile (e.g. `"4.17.21"`).
    pub version: String,
}

impl soll_core::annotations::OrderedPayload for ExternalDependency {}

/// Trait for looking up whether a bare package specifier is an installed dependency.
///
/// Multiple `SpecifierReducer`s can hold a reference to a `dyn DependencyIndex`
/// to distinguish installed packages (→ `External`) from unknown specifiers
/// (→ `Unresolved` or diagnostic). The trait is object-safe so that different
/// lockfile backends can be swapped in without changing reducer code.
pub trait DependencyIndex: std::fmt::Debug + Send + Sync {
    /// Looks up `package_name` in the index and returns the dependency metadata.
    ///
    /// Returns `None` if the package is not in the lockfile.
    fn lookup(&self, package_name: &str) -> Option<&ExternalDependency>;

    /// Returns the number of packages in the index.
    fn len(&self) -> usize;

    /// Returns `true` if the index contains no packages.
    fn is_empty(&self) -> bool;
}

/// Concrete [`DependencyIndex`] backed by a `HashMap` populated from lockfile data.
///
/// Built by parsing a lockfile (npm, pnpm, yarn, bun) and inserting each
/// package entry. Used by the `PackageManagerReducer` to resolve bare specifiers.
///
/// Implements `Clone` so it can be stored in and retrieved from the
/// `ReducerCache` across incremental rebuilds in watch mode.
#[derive(Debug, Clone)]
pub struct LockfileDependencyIndex {
    /// Package name → dependency metadata.
    deps: HashMap<String, ExternalDependency>,
}

impl LockfileDependencyIndex {
    /// Creates an empty index.
    pub fn new() -> Self {
        Self {
            deps: HashMap::new(),
        }
    }

    /// Inserts a dependency into the index.
    ///
    /// If a dependency with the same `package_name` already exists, it is
    /// overwritten with the new value. This handles lockfiles that list
    /// multiple versions of the same package — the last insert wins.
    pub fn insert(&mut self, dep: ExternalDependency) {
        self.deps.insert(dep.package_name.clone(), dep);
    }
}

impl Default for LockfileDependencyIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl DependencyIndex for LockfileDependencyIndex {
    fn lookup(&self, package_name: &str) -> Option<&ExternalDependency> {
        self.deps.get(package_name)
    }

    fn len(&self) -> usize {
        self.deps.len()
    }

    fn is_empty(&self) -> bool {
        self.deps.is_empty()
    }
}

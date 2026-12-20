//! BLAKE3 composite dependency hashing.
//!
//! Computes a per-package hash that covers not just the package's own identity
//! but its entire resolved dependency subtree. See [`compute_composite_hashes`].

use soll_core::json::sorted_entries;
use std::collections::HashMap;

use crate::types::{PackageCompositeHash, ParsedLockfile};

/// Computes composite BLAKE3 hashes for every package in a parsed lockfile.
///
/// Each package's hash covers: `name + version + integrity + sorted(dep_name +
/// composite(dep) for dep in resolved_deps)`. This means a package's hash changes
/// if _anything_ in its transitive dependency tree changes.
///
/// The algorithm:
/// 1. Build an adjacency map from `resolved_deps`.
/// 2. Run Tarjan's SCC to find all strongly-connected components (handles cycles).
/// 3. Walk SCCs in reverse topological order (leaves first).
/// 4. Hash each package using its own fields plus the composite hashes of its deps.
///
/// Missing deps (packages listed in `resolved_deps` but absent from the lockfile)
/// are silently skipped — the hash only covers known packages.
pub fn compute_composite_hashes(
    lockfile: &ParsedLockfile,
) -> HashMap<String, PackageCompositeHash> {
    let names: Vec<&str> = lockfile.packages.keys().map(|s| s.as_str()).collect();

    // Build index: name → numeric id for Tarjan.
    let name_to_id: HashMap<&str, usize> = names.iter().enumerate().map(|(i, &n)| (n, i)).collect();

    let n = names.len();

    // Adjacency list: edges from package i to its dep indices.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, &name) in names.iter().enumerate() {
        let pkg = &lockfile.packages[name];
        for dep_name in pkg.resolved_deps.keys() {
            if let Some(&dep_id) = name_to_id.get(dep_name.as_str()) {
                adj[i].push(dep_id);
            }
        }
    }

    // Tarjan's SCC algorithm.
    let sccs = tarjan_scc(n, &adj);

    // `sccs` is in reverse topological order (leaves first / deepest SCCs first).
    let mut hashes: HashMap<String, PackageCompositeHash> = HashMap::new();

    for scc in &sccs {
        // For a cycle (SCC with >1 member), hash all members together sorted by name
        // for determinism, then assign the same hash to all.
        let mut sorted_scc: Vec<&str> = scc.iter().map(|&i| names[i]).collect();
        sorted_scc.sort_unstable();

        // Build the composite input for this SCC.
        // For each package in the SCC (sorted), feed: name, version, integrity,
        // then sorted dep_name + dep_composite_hash pairs for deps outside the SCC.
        let mut hasher_input = Vec::new();

        for &pkg_name in &sorted_scc {
            let pkg = &lockfile.packages[pkg_name];
            hasher_input.extend_from_slice(pkg_name.as_bytes());
            hasher_input.push(b'\0');
            hasher_input.extend_from_slice(pkg.version.as_bytes());
            hasher_input.push(b'\0');
            if let Some(int) = &pkg.integrity {
                hasher_input.extend_from_slice(int.as_bytes());
            }
            hasher_input.push(b'\0');

            // Deps outside this SCC (already hashed, in sorted order).
            let mut dep_entries: Vec<(&str, &PackageCompositeHash)> = pkg
                .resolved_deps
                .keys()
                .filter_map(|dep| {
                    // Only include deps that are outside this SCC.
                    if sorted_scc.contains(&dep.as_str()) {
                        return None;
                    }
                    hashes.get(dep.as_str()).map(|h| (dep.as_str(), h))
                })
                .collect();
            dep_entries.sort_by_key(|(k, _)| *k);

            for (dep_name, dep_hash) in dep_entries {
                hasher_input.extend_from_slice(dep_name.as_bytes());
                hasher_input.push(b'\0');
                hasher_input.extend_from_slice(&dep_hash.0);
            }
        }

        let scc_hash = PackageCompositeHash::from_bytes(&hasher_input);

        // All packages in the SCC share the same composite hash.
        for &pkg_name in &sorted_scc {
            hashes.insert(pkg_name.to_string(), scc_hash.clone());
        }
    }

    hashes
}

/// Enriches a lockfile's `resolved_deps` maps with peer dependency information
/// read from `node_modules/<pkg>/package.json`.
///
/// Yarn v1 does not record peer dependencies in the lockfile itself. This
/// function reads the installed package manifests and cross-references
/// `peerDependencies` declarations with the lockfile to inject resolved
/// peer dep versions into each snapshot's `resolved_deps`.
///
/// Silently skips packages whose `node_modules` entry doesn't exist (e.g. when
/// `node_modules/` is absent in a bare clone).
pub fn enrich_peer_deps(
    lockfile: &mut ParsedLockfile,
    node_modules_root: &std::path::Path,
    vfs: &dyn soll_core::Vfs,
) {
    let pkg_names: Vec<String> = lockfile.packages.keys().cloned().collect();

    for pkg_name in pkg_names {
        let manifest_path = node_modules_root.join(&pkg_name).join("package.json");

        let content = match vfs.read_to_string(&manifest_path) {
            Ok(c) => c,
            Err(_) => continue, // Node modules not installed — skip gracefully.
        };

        let manifest: serde_json::Value = match serde_json::from_str(&content) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let peer_deps = match manifest.get("peerDependencies").and_then(|v| v.as_object()) {
            Some(m) => m,
            None => continue,
        };

        for (peer_name, _) in sorted_entries(peer_deps) {
            // Look up the resolved version from the lockfile.
            if let Some(resolved_version) = lockfile
                .packages
                .get(peer_name.as_str())
                .map(|p| p.version.clone())
            {
                if let Some(pkg) = lockfile.packages.get_mut(&pkg_name) {
                    pkg.resolved_deps
                        .entry(peer_name.clone())
                        .or_insert(resolved_version);
                }
            }
        }
    }
}

/// Mutable state threaded through Tarjan's recursive DFS.
///
/// Bundles the per-run bookkeeping so that `strongconnect` takes two
/// arguments (vertex + state) instead of six mutable slices.
struct TarjanState {
    index_counter: usize,
    stack: Vec<usize>,
    lowlink: Vec<usize>,
    index: Vec<usize>,
    on_stack: Vec<bool>,
    sccs: Vec<Vec<usize>>,
}

/// Tarjan's strongly connected components algorithm.
///
/// Returns SCCs in reverse topological order (leaves / sinks first).
/// This ordering means that when we process SCCs in sequence, all dependencies
/// of an SCC have already been processed and hashed.
fn tarjan_scc(n: usize, adj: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut state = TarjanState {
        index_counter: 0,
        stack: Vec::new(),
        lowlink: vec![usize::MAX; n],
        index: vec![usize::MAX; n],
        on_stack: vec![false; n],
        sccs: Vec::new(),
    };

    for v in 0..n {
        if state.index[v] == usize::MAX {
            strongconnect(v, adj, &mut state);
        }
    }

    state.sccs
}

/// Recursive DFS for Tarjan's algorithm.
///
/// Processes vertex `v`, updating indices and lowlinks, and emits an SCC
/// when the root of one is identified.
fn strongconnect(v: usize, adj: &[Vec<usize>], state: &mut TarjanState) {
    state.index[v] = state.index_counter;
    state.lowlink[v] = state.index_counter;
    state.index_counter += 1;
    state.stack.push(v);
    state.on_stack[v] = true;

    for &w in &adj[v] {
        if state.index[w] == usize::MAX {
            strongconnect(w, adj, state);
            state.lowlink[v] = state.lowlink[v].min(state.lowlink[w]);
        } else if state.on_stack[w] {
            state.lowlink[v] = state.lowlink[v].min(state.index[w]);
        }
    }

    // If v is the root of an SCC, pop the SCC from the stack.
    if state.lowlink[v] == state.index[v] {
        let mut scc = Vec::new();
        loop {
            let w = state.stack.pop().unwrap();
            state.on_stack[w] = false;
            scc.push(w);
            if w == v {
                break;
            }
        }
        state.sccs.push(scc);
    }
}

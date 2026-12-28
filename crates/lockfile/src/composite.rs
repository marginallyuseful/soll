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
///    A cycle member also hashes its edges to the other members of the cycle.
///
/// A name with several packages (pnpm) hashes each package on its own and
/// reports one hash for the name, so a changed package changes the name.
///
/// Missing deps (packages listed in `resolved_deps` but absent from the lockfile)
/// are silently skipped — the hash only covers known packages.
pub fn compute_composite_hashes(
    lockfile: &ParsedLockfile,
) -> HashMap<String, PackageCompositeHash> {
    hash_packages(lockfile, true)
}

/// The hashes of a lockfile keyed by name, without the "peer" and "scc"
/// blocks. The comparison by name decides the workspace deopt, so it keeps
/// the bytes of the first version of this crate.
pub fn compute_composite_hashes_by_name(
    lockfile: &ParsedLockfile,
) -> HashMap<String, PackageCompositeHash> {
    hash_packages(lockfile, false)
}

fn hash_packages(
    lockfile: &ParsedLockfile,
    instance_blocks: bool,
) -> HashMap<String, PackageCompositeHash> {
    let names: Vec<&str> = lockfile.packages.keys().map(|s| s.as_str()).collect();
    let key_to_id: HashMap<&str, usize> = names.iter().enumerate().map(|(i, &n)| (n, i)).collect();

    let mut by_name: HashMap<&str, Vec<&str>> = HashMap::new();
    for &key in &names {
        by_name
            .entry(lockfile.packages[key].name.as_str())
            .or_default()
            .push(key);
    }
    for list in by_name.values_mut() {
        list.sort_unstable();
    }

    let n = names.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, &key) in names.iter().enumerate() {
        let pkg = &lockfile.packages[key];
        for (dep_name, dep_version) in &pkg.resolved_deps {
            for dep_key in dep_instances(lockfile, &by_name, dep_name, dep_version) {
                adj[i].push(key_to_id[dep_key]);
            }
        }
    }

    let sccs = tarjan_scc(n, &adj);

    let mut instance_hashes: HashMap<&str, PackageCompositeHash> = HashMap::new();

    for scc in &sccs {
        let mut sorted_scc: Vec<&str> = scc.iter().map(|&i| names[i]).collect();
        sorted_scc.sort_unstable();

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

            let mut dep_entries: Vec<(&str, &PackageCompositeHash)> = Vec::new();
            for (dep_name, dep_version) in &pkg.resolved_deps {
                for dep_key in dep_instances(lockfile, &by_name, dep_name, dep_version) {
                    if sorted_scc.contains(&dep_key) {
                        continue;
                    }
                    if let Some(h) = instance_hashes.get(dep_key) {
                        dep_entries.push((dep_key, h));
                    }
                }
            }
            dep_entries.sort_by_key(|(k, _)| *k);

            for (dep_name, dep_hash) in dep_entries {
                hasher_input.extend_from_slice(dep_name.as_bytes());
                hasher_input.push(b'\0');
                hasher_input.extend_from_slice(&dep_hash.0);
            }

            // Edges between members change no member hash, so hash them.
            let mut inner_edges: Vec<(&str, &str)> = Vec::new();
            for (dep_name, dep_version) in &pkg.resolved_deps {
                for dep_key in dep_instances(lockfile, &by_name, dep_name, dep_version) {
                    if sorted_scc.contains(&dep_key) {
                        inner_edges.push((dep_name.as_str(), dep_key));
                    }
                }
            }
            inner_edges.sort_unstable();

            // The version match above takes every instance of that version.
            // The key with the peer suffix names the one instance that the
            // edge targets, so it enters the hash on its own.
            let mut peer_edges: Vec<(&str, &str)> = Vec::new();
            for (dep_name, dep_version) in pkg.resolved_deps.iter().chain(&pkg.pinned_deps) {
                if let Some(key) = peer_instance(lockfile, dep_name, dep_version) {
                    peer_edges.push((dep_name.as_str(), key));
                }
            }
            if instance_blocks && !peer_edges.is_empty() {
                peer_edges.sort_unstable();
                peer_edges.dedup();
                hasher_input.extend_from_slice(b"peer\0");
                for (dep_name, key) in peer_edges {
                    hasher_input.extend_from_slice(dep_name.as_bytes());
                    hasher_input.push(b'\0');
                    hasher_input.extend_from_slice(key.as_bytes());
                    hasher_input.push(b'\0');
                }
            }

            // A component of one member has no edge to another member, so
            // its hash keeps the bytes of a package outside a cycle.
            if instance_blocks && sorted_scc.len() > 1 {
                hasher_input.extend_from_slice(b"scc\0");
                hasher_input.extend_from_slice(pkg_name.as_bytes());
                hasher_input.push(b'\0');
                for (dep_name, dep_key) in inner_edges {
                    hasher_input.extend_from_slice(dep_name.as_bytes());
                    hasher_input.push(b'\0');
                    hasher_input.extend_from_slice(dep_key.as_bytes());
                    hasher_input.push(b'\0');
                }
            }
        }

        let scc_hash = PackageCompositeHash::from_bytes(&hasher_input);

        for &pkg_name in &sorted_scc {
            instance_hashes.insert(pkg_name, scc_hash.clone());
        }
    }

    let mut hashes: HashMap<String, PackageCompositeHash> = HashMap::new();
    let mut groups: Vec<(&str, Vec<&str>)> = by_name.into_iter().collect();
    groups.sort_unstable();
    for (name, keys) in groups {
        if keys.len() == 1 {
            hashes.insert(keys[0].to_string(), instance_hashes[keys[0]].clone());
            continue;
        }
        let mut input = Vec::new();
        for key in &keys {
            input.extend_from_slice(key.as_bytes());
            input.push(b'\0');
            input.extend_from_slice(&instance_hashes[key].0);
        }
        hashes.insert(name.to_string(), PackageCompositeHash::from_bytes(&input));
    }

    hashes
}

/// Keys of the packages that a dependency `dep_name` at `dep_version` can
/// resolve to. A name with one package gives that package. A name with
/// several packages gives those with the same version, else all of them.
fn dep_instances<'a>(
    lockfile: &'a ParsedLockfile,
    by_name: &HashMap<&str, Vec<&'a str>>,
    dep_name: &str,
    dep_version: &str,
) -> Vec<&'a str> {
    let mut candidates: Vec<&'a str> = by_name.get(dep_name).cloned().unwrap_or_default();
    if let Some((key, _)) = lockfile.packages.get_key_value(dep_name) {
        if !candidates.contains(&key.as_str()) {
            candidates.push(key.as_str());
        }
    }
    if candidates.len() > 1 {
        let exact: Vec<&'a str> = candidates
            .iter()
            .copied()
            .filter(|k| lockfile.packages[*k].version == without_peer(dep_version))
            .collect();
        if !exact.is_empty() {
            return exact;
        }
    }
    candidates
}

/// The version of a dependency without its peer suffix.
fn without_peer(version: &str) -> &str {
    version.find('(').map_or(version, |pos| &version[..pos])
}

/// Key of the peer instance that `dep_name` at `dep_version` names. A version
/// with an unknown suffix names none, so the match by version applies.
fn peer_instance<'a>(
    lockfile: &'a ParsedLockfile,
    dep_name: &str,
    dep_version: &str,
) -> Option<&'a str> {
    if !dep_version.contains('(') {
        return None;
    }
    let (key, _) = lockfile
        .packages
        .get_key_value(&format!("{dep_name}@{dep_version}"))?;
    Some(key.as_str())
}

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

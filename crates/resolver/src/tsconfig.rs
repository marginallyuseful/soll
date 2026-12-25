//! tsconfig.json path alias resolution.
//!
//! Discovers, parses, and caches `tsconfig.json` files to expand
//! `compilerOptions.paths` aliases during module resolution. Path aliases
//! are syntactic rewrites applied before standard module resolution —
//! they allow specifiers like `@/lib/audit` to map to `./src/lib/audit.ts`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use soll_core::error::{Diagnostic, ErrorCode};
use soll_core::json::entries_in_specified_file_order;
use soll_core::path::normalize_path;
use soll_core::vfs::Vfs;

/// Parsed path alias configuration from a `tsconfig.json` file.
///
/// Contains the `baseUrl` and `paths` entries extracted from
/// `compilerOptions`. The `baseUrl` is resolved to an absolute
/// directory path relative to the tsconfig.json location. Candidate
/// paths from `paths` are resolved against `base_url` at match time.
///
/// The `tsconfig_path` field records the absolute path of the
/// `tsconfig.json` file that was parsed. Downstream consumers (e.g.
/// `TsconfigDepReducer`) use this to identify which tsconfig governs
/// a given source file without re-discovering it.
#[derive(Debug, Clone)]
pub struct TsconfigPaths {
    /// Absolute path to the `tsconfig.json` file that was parsed.
    ///
    /// Set from the `tsconfig_path` argument to `parse_tsconfig_paths()`
    /// before any `extends` resolution. Always refers to the *child* (i.e. the
    /// tsconfig closest to the source file), not to any parent it extends.
    pub tsconfig_path: PathBuf,
    /// Absolute directory path that relative path candidates are
    /// resolved against. Derived from `compilerOptions.baseUrl`
    /// relative to the tsconfig that sets it. Defaults to the directory
    /// of the tsconfig that defines `paths` when no config in the
    /// `extends` chain sets `baseUrl`.
    pub base_url: PathBuf,
    /// Path alias patterns from `compilerOptions.paths`.
    /// Keys are patterns (e.g. `"@app/*"`), values are ordered
    /// candidate arrays (e.g. `["./src/*"]`). Sorted by descending
    /// pattern length so longest match wins during resolution.
    pub paths: Vec<(String, Vec<String>)>,
}

impl TsconfigPaths {
    /// Attempts to resolve a bare specifier through the `paths` aliases.
    ///
    /// Matches `specifier` against each pattern key (already sorted by
    /// descending length). For wildcard patterns (containing `*`), captures
    /// the matched suffix and substitutes it into each candidate template.
    /// For exact patterns (no `*`), returns candidates as-is when the
    /// specifier matches exactly.
    ///
    /// Returns candidate paths resolved relative to `base_url`, in priority
    /// order. The caller should probe each candidate with extension probing
    /// and return the first that resolves to an existing file.
    pub fn resolve_candidates(&self, specifier: &str) -> Vec<PathBuf> {
        // Exact matches take priority over wildcard matches.
        // Within wildcards, longest pattern wins (already sorted by length from parsing).
        let matched = self
            .paths
            .iter()
            // Exact patterns first (no `*`), then wildcards by length (longest first).
            .filter_map(|(pattern, templates)| {
                match_paths_pattern(pattern, specifier)
                    .map(|captured| (pattern, templates, captured))
            })
            .min_by_key(|(pattern, _, _)| {
                // Exact matches (no wildcard) sort first (0), wildcards sort second (1).
                if pattern.contains('*') {
                    1
                } else {
                    0
                }
            });

        if let Some((_, templates, captured)) = matched {
            templates
                .iter()
                .map(|template| {
                    let substituted = substitute_paths_wildcard(template, captured);
                    let clean = substituted.strip_prefix("./").unwrap_or(&substituted);
                    self.base_url.join(clean)
                })
                .collect()
        } else {
            Vec::new()
        }
    }
}

/// Matches a tsconfig `paths` pattern against a specifier.
///
/// TypeScript paths patterns use at most one `*` wildcard. For wildcard
/// patterns, returns the captured portion on match. For exact patterns
/// (no `*`), returns an empty string on exact match.
fn match_paths_pattern<'a>(pattern: &str, specifier: &'a str) -> Option<&'a str> {
    if let Some(star_pos) = pattern.find('*') {
        let prefix = &pattern[..star_pos];
        let suffix = &pattern[star_pos + 1..];

        if specifier.starts_with(prefix) && specifier[prefix.len()..].ends_with(suffix) {
            let captured_end = specifier.len() - suffix.len();
            Some(&specifier[prefix.len()..captured_end])
        } else {
            None
        }
    } else {
        // Exact match — no wildcard.
        if specifier == pattern {
            Some("")
        } else {
            None
        }
    }
}

/// Substitutes the `*` wildcard in a candidate template with the captured
/// portion from pattern matching.
fn substitute_paths_wildcard(template: &str, captured: &str) -> String {
    if let Some(star_pos) = template.find('*') {
        format!(
            "{}{}{}",
            &template[..star_pos],
            captured,
            &template[star_pos + 1..]
        )
    } else {
        template.to_string()
    }
}

/// Maximum depth for following `extends` chains to prevent infinite loops.
const MAX_EXTENDS_DEPTH: usize = 10;

pub fn reads_beyond_extends_targets(tsconfig_path: &Path, vfs: &dyn Vfs) -> bool {
    let mut current = tsconfig_path.to_path_buf();
    for _ in 0..MAX_EXTENDS_DEPTH {
        let Ok(content) = vfs.read_to_string(&current) else {
            return false;
        };
        let Ok(raw) =
            serde_json::from_str::<serde_json::Value>(&soll_core::jsonc::strip_jsonc(&content))
        else {
            return true;
        };
        let references = raw.get("references").and_then(serde_json::Value::as_array);
        if references
            .into_iter()
            .flatten()
            .any(|reference| !references_a_config_name(reference))
        {
            return true;
        }
        match raw.get("extends") {
            None => return false,
            Some(serde_json::Value::String(target))
                if (target.starts_with("./") || target.starts_with("../"))
                    && target.ends_with(".json") =>
            {
                current = normalize_path(&current.with_file_name(target));
            }
            Some(_) => return true,
        }
    }
    true
}

fn references_a_config_name(reference: &serde_json::Value) -> bool {
    reference
        .get("path")
        .and_then(serde_json::Value::as_str)
        .map(Path::new)
        .is_some_and(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            !name.ends_with(".json") || name.contains("tsconfig") || name.contains("jsconfig")
        })
}

/// Parses a tsconfig.json file and returns its path alias configuration.
///
/// Follows the `extends` chain (up to a depth limit of 10) to inherit
/// `paths` and `baseUrl`. TypeScript semantics: child `paths` fully
/// overrides parent `paths` (no merging). Child `baseUrl` overrides
/// parent `baseUrl`. When no config in the chain sets `baseUrl`, `paths`
/// resolve against the directory of the config that defines them.
///
/// All filesystem access goes through the provided [`Vfs`].
pub fn parse_tsconfig_paths(
    tsconfig_path: &Path,
    vfs: &dyn Vfs,
) -> Result<TsconfigPaths, Diagnostic> {
    let chain = parse_tsconfig_chain(tsconfig_path, vfs, 0)?;
    let tsconfig_dir = tsconfig_path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let (paths_dir, paths) = match chain.paths {
        Some(defined) => (defined.dir, defined.entries),
        None => (tsconfig_dir, Vec::new()),
    };

    Ok(TsconfigPaths {
        tsconfig_path: tsconfig_path.to_path_buf(),
        base_url: chain.base_url.unwrap_or(paths_dir),
        paths,
    })
}

struct DefinedPaths {
    dir: PathBuf,
    entries: Vec<(String, Vec<String>)>,
}

struct TsconfigChain {
    base_url: Option<PathBuf>,
    paths: Option<DefinedPaths>,
    import_elision: ImportElision,
}

/// Inner recursive implementation with depth tracking to prevent
/// infinite loops from circular `extends` references.
pub fn extends_targets(tsconfig_path: &Path, vfs: &dyn Vfs) -> Vec<PathBuf> {
    let mut targets = Vec::new();
    let mut current = tsconfig_path.to_path_buf();
    for _ in 0..MAX_EXTENDS_DEPTH {
        let Some(extends) = vfs
            .read_to_string(&current)
            .ok()
            .and_then(|content| {
                serde_json::from_str::<serde_json::Value>(&soll_core::jsonc::strip_jsonc(&content))
                    .ok()
            })
            .and_then(|raw| raw.get("extends")?.as_str().map(str::to_owned))
        else {
            break;
        };
        current = normalize_path(&current.with_file_name(extends));
        targets.push(current.clone());
    }
    targets
}

fn parse_tsconfig_chain(
    tsconfig_path: &Path,
    vfs: &dyn Vfs,
    depth: usize,
) -> Result<TsconfigChain, Diagnostic> {
    let content = vfs.read_to_string(tsconfig_path).map_err(|e| {
        Diagnostic::new(
            ErrorCode::IoError,
            format!("failed to read {}: {}", tsconfig_path.display(), e),
        )
        .with_file(tsconfig_path.display().to_string())
    })?;

    let raw: serde_json::Value = serde_json::from_str(&soll_core::jsonc::strip_jsonc(&content))
        .map_err(|e| {
            Diagnostic::new(
                ErrorCode::MalformedTsconfig,
                format!("invalid JSON in {}: {}", tsconfig_path.display(), e),
            )
            .with_file(tsconfig_path.display().to_string())
        })?;

    let tsconfig_dir = tsconfig_path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();

    let compiler_options = raw.get("compilerOptions");

    // Extract baseUrl (relative to this tsconfig's directory).
    let local_base_url = compiler_options
        .and_then(|co| co.get("baseUrl"))
        .and_then(|v| v.as_str())
        .map(|base| normalize_path(&tsconfig_dir.join(base)));

    // Extract paths.
    let local_paths = compiler_options
        .and_then(|co| co.get("paths"))
        .and_then(|v| v.as_object())
        .map(|obj| {
            let mut entries: Vec<(String, Vec<String>)> = entries_in_specified_file_order(obj)
                .map(|(key, val)| {
                    let candidates = match val {
                        serde_json::Value::Array(arr) => arr
                            .iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect(),
                        serde_json::Value::String(s) => vec![s.clone()],
                        _ => vec![],
                    };
                    (key.clone(), candidates)
                })
                .collect();
            // Sort by descending pattern length so longest match wins.
            entries.sort_by_key(|e| std::cmp::Reverse(e.0.len()));
            entries
        });

    // Follow extends chain if present and within depth limit.
    let extends = raw.get("extends");
    let mut parent = if let Some(extends_path) = extends.and_then(|v| v.as_str()) {
        if depth < MAX_EXTENDS_DEPTH {
            let resolved_extends = normalize_path(&tsconfig_dir.join(extends_path));
            parse_tsconfig_chain(&resolved_extends, vfs, depth + 1).ok()
        } else {
            None
        }
    } else {
        None
    };

    let paths = local_paths
        .map(|entries| DefinedPaths {
            dir: tsconfig_dir,
            entries,
        })
        .or_else(|| parent.as_mut().and_then(|p| p.paths.take()));

    let inherited_elision = match (extends, &parent) {
        (None, _) => ImportElision::default(),
        (Some(_), Some(chain)) => chain.import_elision.clone(),
        (Some(_), None) => ImportElision::unreadable(),
    };

    Ok(TsconfigChain {
        base_url: local_base_url.or_else(|| parent.and_then(|p| p.base_url)),
        paths,
        import_elision: ImportElision::of_config(&raw).over(inherited_elision),
    })
}

/// Cached store of parsed tsconfig path configurations.
///
/// For each source file, discovers the nearest `tsconfig.json` by
/// walking up the directory tree from the file's parent. Caches
/// parsed configs keyed by the tsconfig.json directory so that
/// sibling files sharing the same tsconfig hit the cache.
///
/// Uses `RefCell` for interior mutability because `Resolve::resolve()`
/// takes `&self` and graph building is single-threaded.
///
/// Implements `Clone` so that `ReducerCache` can store and retrieve
/// owned copies across incremental rebuilds in watch mode.
#[derive(Clone)]
pub struct TsconfigStore {
    /// Cache from directory path to its resolved tsconfig config.
    /// `None` means "we checked this directory and found no tsconfig.json
    /// anywhere in its ancestor chain".
    cache: RefCell<HashMap<PathBuf, Option<Arc<TsconfigPaths>>>>,
}

impl Default for TsconfigStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TsconfigStore {
    /// Creates an empty store with no cached configs.
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(HashMap::new()),
        }
    }

    /// Returns the tsconfig paths configuration for the given source file.
    ///
    /// Walks up from `from_file`'s parent directory looking for
    /// `tsconfig.json`. Returns `None` if no tsconfig.json is found
    /// before reaching the filesystem root. Caches results so
    /// repeated lookups from the same directory are O(1).
    pub fn paths_for_file(&self, from_file: &Path, vfs: &dyn Vfs) -> Option<Arc<TsconfigPaths>> {
        let start_dir = from_file.parent()?;

        // Walk up looking for a cached result or a tsconfig.json.
        let mut dir = start_dir.to_path_buf();
        let mut uncached_dirs: Vec<PathBuf> = Vec::new();

        loop {
            // Check cache first. Clone the result and drop the borrow
            // before calling borrow_mut for backfill.
            let cached = self.cache.borrow().get(&dir).cloned();
            if let Some(result) = cached {
                // Backfill all uncached directories with this result.
                let mut cache = self.cache.borrow_mut();
                for d in &uncached_dirs {
                    cache.insert(d.clone(), result.clone());
                }
                return result;
            }

            // Check for tsconfig.json in this directory.
            let tsconfig_path = dir.join("tsconfig.json");
            if vfs.is_file(&tsconfig_path) {
                let config = parse_tsconfig_paths(&tsconfig_path, vfs).ok().map(Arc::new);
                // Cache for this directory and all uncached directories below.
                let mut cache = self.cache.borrow_mut();
                cache.insert(dir, config.clone());
                for d in &uncached_dirs {
                    cache.insert(d.clone(), config.clone());
                }
                return config;
            }

            uncached_dirs.push(dir.clone());

            // Move to parent directory.
            match dir.parent() {
                Some(parent) if parent != dir => {
                    dir = parent.to_path_buf();
                }
                _ => break,
            }
        }

        // No tsconfig.json found — cache None for all visited directories.
        let mut cache = self.cache.borrow_mut();
        for d in &uncached_dirs {
            cache.insert(d.clone(), None);
        }
        None
    }
}

#[derive(Default, Clone)]
struct ImportElision {
    verbatim_module_syntax: Option<bool>,
    preserve_value_imports: Option<bool>,
    preserve_unused_imports: Option<bool>,
    unreadable: bool,
}

impl ImportElision {
    fn over(self, parent: ImportElision) -> ImportElision {
        ImportElision {
            verbatim_module_syntax: self
                .verbatim_module_syntax
                .or(parent.verbatim_module_syntax),
            preserve_value_imports: self
                .preserve_value_imports
                .or(parent.preserve_value_imports),
            preserve_unused_imports: self
                .preserve_unused_imports
                .or(parent.preserve_unused_imports),
            unreadable: self.unreadable || parent.unreadable,
        }
    }

    fn unreadable() -> ImportElision {
        ImportElision {
            unreadable: true,
            ..ImportElision::default()
        }
    }

    fn of_config(raw: &serde_json::Value) -> ImportElision {
        let options = raw.get("compilerOptions");
        let references_only = options.is_none()
            && raw
                .get("references")
                .and_then(|v| v.as_array())
                .is_some_and(|references| !references.is_empty());
        let flag = |name: &str| options.and_then(|o| o.get(name)).and_then(|v| v.as_bool());
        ImportElision {
            verbatim_module_syntax: flag("verbatimModuleSyntax"),
            preserve_value_imports: flag("preserveValueImports"),
            preserve_unused_imports: options
                .and_then(|o| o.get("importsNotUsedAsValues"))
                .and_then(|v| v.as_str())
                .map(|v| v.eq_ignore_ascii_case("preserve") || v.eq_ignore_ascii_case("error")),
            unreadable: references_only,
        }
    }

    fn keeps_inline_type_imports(&self) -> bool {
        self.unreadable
            || self.verbatim_module_syntax == Some(true)
            || self.preserve_value_imports == Some(true)
            || self.preserve_unused_imports == Some(true)
    }
}

/// Memoizes [`InlineTypeImportCache::keeps_inline_type_imports`] per directory.
///
/// A lookup walks up from the directory of the file to the nearest
/// `tsconfig.json`, parses that config and its `extends` chain once, and
/// stores the answer for every directory on the walk. Later files in those
/// directories read no tsconfig and probe no parent directory.
#[derive(Default)]
pub struct InlineTypeImportCache {
    by_directory: HashMap<PathBuf, bool>,
}

impl InlineTypeImportCache {
    /// Returns whether the compiler keeps `import { type A } from "./x"` as a
    /// side-effect import for `from_file`.
    ///
    /// The check reads the nearest `tsconfig.json` above `from_file` through
    /// `parse_tsconfig_chain`, so it shares the `extends` walk and the depth limit
    /// of the path aliases. It returns `true` for `verbatimModuleSyntax`,
    /// `preserveValueImports` and `importsNotUsedAsValues` set to `preserve` or
    /// `error`. It also returns `true` when the settings cannot be read: a config
    /// that does not parse, an `extends` that names a package, an array or a file
    /// that is missing, and a solution-style config that has `references` and no
    /// `compilerOptions`. Keeping the edge keeps the selection sound. It returns
    /// `false` when no `tsconfig.json` exists.
    pub fn keeps_inline_type_imports(&mut self, from_file: &Path, vfs: &dyn Vfs) -> bool {
        let mut visited: Vec<PathBuf> = Vec::new();
        let mut answer = false;
        let mut dir = from_file.parent().map(Path::to_path_buf);
        while let Some(current) = dir {
            if let Some(&cached) = self.by_directory.get(&current) {
                answer = cached;
                break;
            }
            let candidate = current.join("tsconfig.json");
            let parent = match current.parent() {
                Some(parent) if parent != current => Some(parent.to_path_buf()),
                _ => None,
            };
            visited.push(current);
            if vfs.is_file(&candidate) {
                answer = match parse_tsconfig_chain(&candidate, vfs, 0) {
                    Ok(chain) => chain.import_elision.keeps_inline_type_imports(),
                    Err(_) => true,
                };
                break;
            }
            dir = parent;
        }
        for directory in visited {
            self.by_directory.insert(directory, answer);
        }
        answer
    }
}

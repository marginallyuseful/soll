//! Alias map resolution for Vite-style `resolve.alias` configuration.
//!
//! Provides [`AliasMap`] and [`AliasEntry`] types that rewrite import
//! specifiers before standard module resolution. This is positioned before
//! tsconfig paths in the resolution chain so that bundler-level aliases
//! take precedence over TypeScript path mappings.

use regex::Regex;
use serde::{Deserialize, Serialize};

/// A collection of alias entries that rewrite import specifiers.
///
/// Entries are evaluated in order: the first match wins. This mirrors
/// Vite's `resolve.alias` semantics where array order determines priority.
/// Use [`AliasMap::resolve`] to attempt rewriting a specifier.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AliasMap {
    /// Ordered alias entries. Evaluated sequentially; first match wins.
    pub entries: Vec<AliasEntry>,
}

impl soll_core::annotations::OrderedPayload for AliasMap {}

/// A single alias entry mapping a find pattern to a replacement string.
///
/// The `find` field can be a plain string (for exact/prefix matching) or a
/// regex pattern (for pattern-based rewriting with capture group substitution).
/// The `replacement` field supports `$1`, `$2`, etc. backreferences when
/// `find` is a regex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AliasEntry {
    /// The pattern to match against import specifiers. Can be a plain string
    /// for exact/prefix matching, or a regex pattern for flexible matching.
    pub find: String,
    /// The replacement string. For regex matches, supports `$1`, `$2`, etc.
    /// backreferences to captured groups.
    pub replacement: String,
}

impl AliasMap {
    /// Creates an empty alias map with no entries.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if this map contains no alias entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Attempts to resolve an import specifier through the alias entries.
    ///
    /// Evaluates entries in order. For each entry, tries:
    /// 1. **Exact match:** `find == specifier` returns `replacement` directly.
    /// 2. **Prefix match:** specifier starts with `find + '/'`, returns
    ///    `replacement` + rest of path after the prefix.
    /// 3. **Regex match:** compiles `find` as a regex, if it matches the
    ///    specifier, returns `replacement` with backreference substitution.
    ///
    /// First match wins. Returns `None` if no entry matches.
    pub fn resolve(&self, specifier: &str) -> Option<String> {
        for entry in &self.entries {
            // 1. Exact match: find == specifier.
            if entry.find == specifier {
                return Some(entry.replacement.clone());
            }

            // 2. Prefix match: specifier starts with find + '/'.
            if let Some(rest) = specifier
                .strip_prefix(&entry.find)
                .filter(|s| s.starts_with('/'))
            {
                return Some(format!("{}{}", entry.replacement, rest));
            }

            // 3. Regex match: only attempt if find contains regex metacharacters.
            //    Plain strings like "vue" or "@app" should not be treated as
            //    regex patterns to avoid unintended substring matching.
            if contains_regex_syntax(&entry.find) {
                if let Ok(re) = Regex::new(&entry.find) {
                    if let Some(caps) = re.captures(specifier) {
                        if caps.get(0).is_some() {
                            let mut result = entry.replacement.clone();
                            // Replace $1..$N backreferences with captured groups.
                            for i in 1..caps.len() {
                                if let Some(m) = caps.get(i) {
                                    result = result.replace(&format!("${}", i), m.as_str());
                                }
                            }
                            return Some(result);
                        }
                    }
                }
            }
        }
        None
    }
}

/// Returns `true` if the string contains regex metacharacters, indicating
/// it should be interpreted as a regex pattern rather than a plain string.
///
/// Checks for common regex syntax: anchors (`^`, `$`), character classes
/// (`[`, `]`), quantifiers (`+`, `*`, `?`), groups (`(`, `)`), alternation
/// (`|`), and escape sequences (`\`). Plain alias strings like `"@app"` or
/// `"vue"` do not contain these characters and are handled by exact/prefix
/// matching only.
fn contains_regex_syntax(s: &str) -> bool {
    s.bytes().any(|b| {
        matches!(
            b,
            b'^' | b'$'
                | b'['
                | b']'
                | b'('
                | b')'
                | b'+'
                | b'*'
                | b'?'
                | b'|'
                | b'\\'
                | b'{'
                | b'}'
        )
    })
}

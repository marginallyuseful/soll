//! Query struct for filtering `FileCategory` values by category and language.
//!
//! `FactSelector` is the single point of truth for "which files should this
//! consumer care about?". Downstream components (reducers, CLI formatters)
//! hold a `FactSelector` and call `matches()` on each entry of a `FactsMap`
//! rather than building ad-hoc filter logic themselves.
//!
//! Both filters are optional — a selector with no filters set is an identity
//! filter that accepts every `FileCategory` variant (including `Unknown`).
//!
//! # Examples
//!
//! ```
//! use filescope_core::category::{FileCategory, Language};
//! use filescope_core::selector::FactSelector;
//!
//! // Accept only TypeScript source files.
//! let sel = FactSelector::new().with_languages(vec![Language::TypeScript]);
//! assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
//! assert!(!sel.matches(FileCategory::Source(Language::Rust)));
//! ```

use crate::category::{FileCategory, Language};

/// A composable filter over `FileCategory` values.
///
/// Holds two independent opt-in constraints:
///
/// - `categories` — if set, only the explicitly listed `FileCategory` values
///   pass. If `None`, all categories pass the category check.
/// - `languages` — if set, only `FileCategory::Source(lang)` where `lang` is
///   in the list passes. All non-`Source` variants fail when this filter is
///   active. If `None`, all categories pass the language check.
///
/// Both constraints are ANDed: a category must satisfy **both** to be
/// accepted by `matches()`.
///
/// Construct via `FactSelector::new()` (or `Default`) and chain builder
/// methods to add constraints. The struct is `Clone` so callers can keep a
/// reusable template.
#[derive(Debug, Clone, Default)]
pub struct FactSelector {
    /// Optional allowlist of exact `FileCategory` values.
    ///
    /// `None` means "no category restriction" — every variant passes.
    /// `Some(list)` means only entries whose category is in `list` pass.
    categories: Option<Vec<FileCategory>>,

    /// Optional allowlist of `Language` values for `Source` files.
    ///
    /// `None` means "no language restriction". `Some(list)` means only
    /// `FileCategory::Source(lang)` where `lang ∈ list` passes; every
    /// other category variant fails.
    languages: Option<Vec<Language>>,
}

impl FactSelector {
    /// Creates a new selector with no constraints (matches everything).
    ///
    /// Equivalent to `FactSelector::default()`. Use builder methods to add
    /// constraints incrementally.
    pub fn new() -> Self {
        Self::default()
    }

    /// Restricts this selector to the given `FileCategory` values.
    ///
    /// Replaces any existing category constraint. The selector consumes
    /// `self` and returns a new instance to support method chaining.
    ///
    /// # Example
    ///
    /// ```
    /// use filescope_core::category::{FileCategory, Language};
    /// use filescope_core::selector::FactSelector;
    ///
    /// let sel = FactSelector::new()
    ///     .with_categories(vec![FileCategory::Source(Language::Rust)]);
    /// assert!(sel.matches(FileCategory::Source(Language::Rust)));
    /// assert!(!sel.matches(FileCategory::Config));
    /// ```
    pub fn with_categories(self, categories: Vec<FileCategory>) -> Self {
        Self {
            categories: Some(categories),
            ..self
        }
    }

    /// Restricts this selector to `Source` files in the given languages.
    ///
    /// When this filter is active, only `FileCategory::Source(lang)` where
    /// `lang` is in the provided list passes. All other `FileCategory`
    /// variants (including `Data`, `Config`, `Unknown`) are rejected.
    ///
    /// Replaces any existing language constraint. The selector consumes
    /// `self` and returns a new instance to support method chaining.
    ///
    /// # Example
    ///
    /// ```
    /// use filescope_core::category::{FileCategory, Language};
    /// use filescope_core::selector::FactSelector;
    ///
    /// let sel = FactSelector::new()
    ///     .with_languages(vec![Language::TypeScript, Language::TypeScriptReact]);
    /// assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
    /// assert!(!sel.matches(FileCategory::Source(Language::Rust)));
    /// assert!(!sel.matches(FileCategory::Config));
    /// ```
    pub fn with_languages(self, languages: Vec<Language>) -> Self {
        Self {
            languages: Some(languages),
            ..self
        }
    }

    /// Returns `true` if the given `category` satisfies all filters on this
    /// selector.
    ///
    /// Evaluation order:
    /// 1. **Category filter** — if `categories` is `Some(list)`, the input
    ///    must be contained in `list`. Fails fast if not.
    /// 2. **Language filter** — if `languages` is `Some(list)`, the input
    ///    must be `Source(lang)` where `lang ∈ list`. Non-`Source` variants
    ///    always fail when this filter is active.
    ///
    /// A selector with neither filter set always returns `true`.
    pub fn matches(&self, category: FileCategory) -> bool {
        // Check category allowlist first. A missing entry means instant reject.
        if let Some(ref allowed) = self.categories {
            if !allowed.contains(&category) {
                return false;
            }
        }

        // Check language allowlist. Only `Source` variants can pass when this
        // filter is active; everything else is rejected.
        if let Some(ref allowed_langs) = self.languages {
            match category {
                FileCategory::Source(lang) => {
                    if !allowed_langs.contains(&lang) {
                        return false;
                    }
                }
                // Non-Source categories cannot satisfy a language filter.
                _ => return false,
            }
        }

        true
    }
}

//! Tests for `FactSelector` — the query struct that filters file categories.
//!
//! Each test focuses on one behavioural dimension of `matches()` so that
//! failures pinpoint the broken invariant immediately.

use filescope_core::category::{DataLanguage, FileCategory, Language};
use filescope_core::selector::FactSelector;

// ---------------------------------------------------------------------------
// Default / empty selector
// ---------------------------------------------------------------------------

/// A default selector (no filters set) must accept every `FileCategory`
/// variant, including `Unknown`. This is the "select everything" baseline.
#[test]
fn selector_default_matches_source() {
    let sel = FactSelector::default();
    assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
}

#[test]
fn selector_default_matches_data() {
    let sel = FactSelector::default();
    assert!(sel.matches(FileCategory::Data(DataLanguage::Json)));
}

#[test]
fn selector_default_matches_config() {
    let sel = FactSelector::default();
    assert!(sel.matches(FileCategory::Config));
}

#[test]
fn selector_default_matches_unknown() {
    let sel = FactSelector::default();
    assert!(sel.matches(FileCategory::Unknown));
}

// ---------------------------------------------------------------------------
// Category filter only
// ---------------------------------------------------------------------------

/// When a category filter is set, only categories in the list pass.
#[test]
fn selector_with_categories_accepts_listed_category() {
    let sel = FactSelector::new().with_categories(vec![FileCategory::Source(Language::TypeScript)]);
    assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
}

#[test]
fn selector_with_categories_rejects_unlisted_source_category() {
    let sel = FactSelector::new().with_categories(vec![FileCategory::Source(Language::TypeScript)]);
    assert!(!sel.matches(FileCategory::Source(Language::Rust)));
}

#[test]
fn selector_with_categories_rejects_data_when_not_listed() {
    let sel = FactSelector::new().with_categories(vec![FileCategory::Source(Language::TypeScript)]);
    assert!(!sel.matches(FileCategory::Data(DataLanguage::Json)));
}

#[test]
fn selector_with_categories_rejects_config_when_not_listed() {
    let sel = FactSelector::new().with_categories(vec![FileCategory::Source(Language::TypeScript)]);
    assert!(!sel.matches(FileCategory::Config));
}

#[test]
fn selector_with_categories_accepts_multiple_listed_categories() {
    let sel = FactSelector::new().with_categories(vec![
        FileCategory::Source(Language::TypeScript),
        FileCategory::Config,
    ]);
    assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
    assert!(sel.matches(FileCategory::Config));
    assert!(!sel.matches(FileCategory::Data(DataLanguage::Json)));
}

// ---------------------------------------------------------------------------
// Language filter only
// ---------------------------------------------------------------------------

/// When a language filter is set, only `Source(lang)` where `lang` is in the
/// list passes. All non-Source categories are rejected.
#[test]
fn selector_with_languages_accepts_matching_source() {
    let sel =
        FactSelector::new().with_languages(vec![Language::TypeScript, Language::TypeScriptReact]);
    assert!(sel.matches(FileCategory::Source(Language::TypeScript)));
    assert!(sel.matches(FileCategory::Source(Language::TypeScriptReact)));
}

#[test]
fn selector_with_languages_rejects_non_listed_source() {
    let sel = FactSelector::new().with_languages(vec![Language::TypeScript]);
    assert!(!sel.matches(FileCategory::Source(Language::Rust)));
    assert!(!sel.matches(FileCategory::Source(Language::JavaScript)));
}

#[test]
fn selector_with_languages_rejects_data_category() {
    let sel = FactSelector::new().with_languages(vec![Language::TypeScript]);
    assert!(!sel.matches(FileCategory::Data(DataLanguage::Toml)));
}

#[test]
fn selector_with_languages_rejects_config_category() {
    let sel = FactSelector::new().with_languages(vec![Language::TypeScript]);
    assert!(!sel.matches(FileCategory::Config));
}

#[test]
fn selector_with_languages_rejects_unknown_category() {
    let sel = FactSelector::new().with_languages(vec![Language::TypeScript]);
    assert!(!sel.matches(FileCategory::Unknown));
}

// ---------------------------------------------------------------------------
// Combined categories + languages filter
// ---------------------------------------------------------------------------

/// Both filters must pass simultaneously. A category in the list that is also
/// a `Source` variant whose language is not in the languages list must fail.
#[test]
fn selector_combined_both_filters_must_pass() {
    let sel = FactSelector::new()
        .with_categories(vec![
            FileCategory::Source(Language::TypeScript),
            FileCategory::Source(Language::Rust),
        ])
        .with_languages(vec![Language::TypeScript]);

    // Category is listed AND language is listed → passes.
    assert!(sel.matches(FileCategory::Source(Language::TypeScript)));

    // Category is listed but language is NOT listed → fails.
    assert!(!sel.matches(FileCategory::Source(Language::Rust)));
}

#[test]
fn selector_combined_category_not_listed_fails_even_if_language_matches() {
    let sel = FactSelector::new()
        .with_categories(vec![FileCategory::Config])
        .with_languages(vec![Language::TypeScript]);

    // Language filter would pass for Source(TypeScript), but Source is not
    // in the categories list.
    assert!(!sel.matches(FileCategory::Source(Language::TypeScript)));
    // Config is in categories, but language filter rejects non-Source.
    assert!(!sel.matches(FileCategory::Config));
}

// ---------------------------------------------------------------------------
// Builder pattern
// ---------------------------------------------------------------------------

/// `FactSelector::new()` and `FactSelector::default()` must produce identical
/// selectors that accept everything.
#[test]
fn selector_new_equals_default() {
    let a = FactSelector::new();
    let b = FactSelector::default();
    // Both match the same inputs — we verify behavioural equivalence.
    let categories = [
        FileCategory::Source(Language::TypeScript),
        FileCategory::Data(DataLanguage::Json),
        FileCategory::Config,
        FileCategory::Unknown,
    ];
    for cat in categories {
        assert_eq!(a.matches(cat), b.matches(cat), "mismatch for {cat:?}");
    }
}

/// Builder methods consume `self` and return a new `FactSelector`, enabling
/// chaining without intermediate bindings.
#[test]
fn selector_builder_chain_is_fluent() {
    let sel = FactSelector::new()
        .with_categories(vec![FileCategory::Source(Language::Rust)])
        .with_languages(vec![Language::Rust]);

    assert!(sel.matches(FileCategory::Source(Language::Rust)));
    assert!(!sel.matches(FileCategory::Source(Language::TypeScript)));
}

/// `FactSelector` must implement `Clone` so consumers can keep a template and
/// derive specialised selectors from it.
#[test]
fn selector_clone_is_independent() {
    let base = FactSelector::new().with_languages(vec![Language::TypeScript]);
    let derived = base
        .clone()
        .with_categories(vec![FileCategory::Source(Language::TypeScript)]);

    // Base still matches any Source(TypeScript) regardless of category filter.
    assert!(base.matches(FileCategory::Source(Language::TypeScript)));
    // Derived has the extra category filter — same result here but confirms
    // that clone produced an independent value without panicking.
    assert!(derived.matches(FileCategory::Source(Language::TypeScript)));
}

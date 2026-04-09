//! Tests for PHP trait use extraction at brace depth >= 1 (PHP-004).
//!
//! Verifies that `PhpParser` correctly handles `use` statements inside class
//! and trait bodies. At brace depth >= 1 the lexer must:
//!
//! - Skip trait names that were already imported at depth 0 (no duplicate edge)
//! - Qualify unimported short names with the current namespace
//! - Strip the leading `\` from fully-qualified trait references
//! - Expand comma-separated trait lists into multiple `ImportRecord`s
//! - Skip conflict-resolution blocks `{ ... insteadof ... }` after the trait list
//! - In the global namespace (no `namespace` declaration), qualify as just the short name
//! - Handle multiple classes each with their own trait uses in a single file

use filescope_core::{DiagnosticBag, FileId, Interner, RootRelativePath};
use filescope_parser::{LanguageParser, ParsedFile, PhpParser};

/// Helper that runs `PhpParser::parse` on a PHP source snippet.
///
/// The source must already include the `<?php` tag. Returns the `ParsedFile`
/// together with the `Interner` so callers can resolve interned specifiers.
fn parse_php(source: &str) -> (ParsedFile, Interner) {
    let mut interner = Interner::new();
    let mut diagnostics = DiagnosticBag::new();
    let file_id = FileId::new(interner.intern("src/Example.php"));
    let path = RootRelativePath::from_forward_slash("src/Example.php");
    let parser = PhpParser::new();
    let parsed = parser.parse(source, &path, file_id, &mut interner, &mut diagnostics);
    (parsed, interner)
}

/// Collects all import specifiers as a sorted `Vec<String>` for deterministic assertions.
fn specifiers(parsed: &ParsedFile, interner: &Interner) -> Vec<String> {
    let mut specs: Vec<String> = parsed
        .imports
        .iter()
        .map(|imp| imp.specifier.resolve(interner).to_owned())
        .collect();
    specs.sort();
    specs
}

// ── 1. Trait already imported at depth 0 is skipped ──────────────────────────

#[test]
fn trait_use_already_imported_at_depth0_is_skipped() {
    // `use App\Traits\HasUuid;` at depth 0 adds "HasUuid" to top_level_short_names.
    // Inside the class, `use HasUuid;` must NOT produce a second ImportRecord.
    let src = "<?php\n\
        namespace App\\Models;\n\
        use App\\Traits\\HasUuid;\n\
        class User {\n\
            use HasUuid;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    // Only the depth-0 use produces an ImportRecord.
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Traits\\HasUuid"],
        "trait use that was imported at depth 0 must not produce a duplicate ImportRecord"
    );
}

// ── 2. Trait NOT imported at depth 0 is qualified with current namespace ─────

#[test]
fn trait_use_not_imported_qualifies_with_namespace() {
    // `use SomeTrait;` inside a class, with no top-level import for SomeTrait,
    // should emit `App\Models\SomeTrait`.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use SomeTrait;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\SomeTrait"],
        "unimported trait use must be qualified with current namespace"
    );
}

// ── 3. Fully-qualified trait reference with leading `\` ──────────────────────

#[test]
fn trait_use_fully_qualified_leading_backslash() {
    // `use \Illuminate\Foundation\Bus\Dispatchable;` — strip `\`, emit as-is.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use \\Illuminate\\Foundation\\Bus\\Dispatchable;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["Illuminate\\Foundation\\Bus\\Dispatchable"],
        "fully-qualified trait (leading backslash) must have backslash stripped and be emitted as-is"
    );
}

// ── 4. Comma-separated trait list → multiple ImportRecords ───────────────────

#[test]
fn trait_use_comma_separated_list() {
    // `use TraitA, TraitB;` — two ImportRecords, each qualified with namespace.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use TraitA, TraitB;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\TraitA", "App\\Models\\TraitB"],
        "comma-separated trait use must produce one ImportRecord per trait"
    );
}

// ── 5. Conflict-resolution block is skipped ───────────────────────────────────

#[test]
fn trait_use_conflict_resolution_block_skipped() {
    // `use TraitA, TraitB { TraitA::method insteadof TraitB; }` →
    // only TraitA and TraitB emit edges; the block is consumed and discarded.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use TraitA, TraitB {\n\
                TraitA::method insteadof TraitB;\n\
            }\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\TraitA", "App\\Models\\TraitB"],
        "conflict-resolution block must be skipped; only trait names emit ImportRecords"
    );
}

// ── 6. Global namespace: no `namespace` declaration ───────────────────────────

#[test]
fn trait_use_global_namespace_qualifies_as_short_name() {
    // When there is no namespace declaration, current_namespace is "".
    // A `use Loggable;` inside a class should emit just `"Loggable"`.
    let src = "<?php\n\
        class MyClass {\n\
            use Loggable;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["Loggable"],
        "in global namespace, trait use must emit just the short name"
    );
}

// ── 7. Multiple classes in one file ──────────────────────────────────────────

#[test]
fn multiple_classes_with_different_trait_uses() {
    // Two classes, each using a different trait (neither pre-imported).
    // Both trait uses should produce ImportRecords qualified with the namespace.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use HasUuid;\n\
        }\n\
        class Post {\n\
            use HasTimestamps;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\HasTimestamps", "App\\Models\\HasUuid"],
        "each class's trait uses must produce independent ImportRecords"
    );
}

// ── 8. Mix: some traits pre-imported, some not ───────────────────────────────

#[test]
fn trait_use_mix_imported_and_unimported() {
    // `use App\Traits\HasUuid;` at depth 0 — adds "HasUuid" to short names.
    // Inside class: `use HasUuid, SomeTrait;`
    // → only SomeTrait emits a new edge; HasUuid is skipped.
    let src = "<?php\n\
        namespace App\\Models;\n\
        use App\\Traits\\HasUuid;\n\
        class User {\n\
            use HasUuid, SomeTrait;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\SomeTrait", "App\\Traits\\HasUuid"],
        "HasUuid must be deduplicated; SomeTrait must be qualified and emitted"
    );
}

// ── 9. Fully-qualified mixed with short names in comma list ──────────────────

#[test]
fn trait_use_fully_qualified_mixed_in_comma_list() {
    // `use \Vendor\FqnTrait, LocalTrait;`
    // FqnTrait → strip `\`, emit as-is; LocalTrait → qualify with namespace.
    let src = "<?php\n\
        namespace App\\Models;\n\
        class User {\n\
            use \\Vendor\\FqnTrait, LocalTrait;\n\
        }\n";
    let (parsed, interner) = parse_php(src);
    let specs = specifiers(&parsed, &interner);
    assert_eq!(
        specs,
        vec!["App\\Models\\LocalTrait", "Vendor\\FqnTrait"],
        "FQN trait and short name can coexist in a comma-separated list"
    );
}

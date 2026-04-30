# `soll strip` — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a `soll strip` CLI subcommand that takes a TypeScript/TSX file and its prior version and emits the *after* file with byte ranges containing only formatter, trivia, or (optionally) comment changes reverted to the *before* bytes.

**Architecture:** New `crates/strip/` Rust crate, depending only on `core` and `tree-sitter-typescript` (the existing `crates/parser` uses a custom lexer for TS — strip needs a real AST, so it parses tree-sitter directly). Five-stage pipeline: parse → canonical view → pair-walk → byte mapping → emit. CLI subcommand wires `git show <base>:<path>` for the before-source and writes either raw bytes or a JSON envelope.

**Tech Stack:** Rust 2021, tree-sitter 0.25, tree-sitter-typescript 0.23, clap (derive), serde, soll-core (interner / errors), soll-cli (envelope).

**Spec:** `docs/superpowers/specs/2026-04-30-soll-strip-design.md`

---

## File Structure

| File | Action | Responsibility |
|------|--------|----------------|
| `crates/strip/Cargo.toml` | Create | Crate manifest with workspace inheritance + tree-sitter deps |
| `crates/strip/README.md` | Create | Crate docs (purpose, architecture, usage) |
| `crates/strip/src/lib.rs` | Create | Public API: `strip(before, after, options) -> StripOutput`, re-exports |
| `crates/strip/src/error.rs` | Create | `StripError` enum + conversion to `soll_core::Diagnostic` |
| `crates/strip/src/options.rs` | Create | `StripOptions`, `StripOutput`, `Language` types |
| `crates/strip/src/parse.rs` | Create | tree-sitter parse wrapper, ERROR-node detection, language selection |
| `crates/strip/src/canonical.rs` | Create | CST → canonical token stream (formatter normalization) |
| `crates/strip/src/lcs.rs` | Create | Patience-style longest common subsequence on canonical-typed nodes |
| `crates/strip/src/pair_walk.rs` | Create | Lock-step tree alignment + essential-range collection |
| `crates/strip/src/emit.rs` | Create | Byte-range merge + output reconstruction |
| `crates/strip/tests/snapshot.rs` | Create | Snapshot harness — walks `tests/snapshot/<scenario>/` dirs |
| `crates/strip/tests/snapshot/*/` | Create | Per-scenario `before.ts`, `after.ts`, `expected.ts`, optional `flags.json` |
| `crates/cli/src/output.rs` | Modify | Add `StripCliResponse` parallel envelope with `StripTiming` |
| `crates/cli/src/main.rs` | Modify | Add `Strip(StripArgs)` subcommand + dispatch to `strip_cmd::run` |
| `crates/cli/src/lib.rs` | Modify | Export `pub mod strip_cmd;` |
| `crates/integration-tests/tests/strip_smoke.rs` | Create | End-to-end: temp git repo, run `soll strip`, assert stdout |
| `docs/context/crates.md` | Modify | New `### strip (`soll-strip`)` section with role + types |
| `docs/test-strategy.md` | Modify | Add strip's snapshot scenarios to component-scenarios table |
| `CLAUDE.md` | Modify | Add `strip/` to the crate-listing block + soll-navigation table |

`Cargo.toml` (workspace) requires no edit — `members = ["crates/*"]` already covers `crates/strip/` via glob.

---

### Task 1: Scaffold `crates/strip/` with skeleton + smoke test

**Files:**
- Create: `crates/strip/Cargo.toml`
- Create: `crates/strip/README.md`
- Create: `crates/strip/src/lib.rs`
- Create: `crates/strip/tests/smoke.rs`

- [ ] **Step 1: Write the failing smoke test**

Create `crates/strip/tests/smoke.rs`:

```rust
//! Smoke test — verifies the crate compiles and the public placeholder
//! function is reachable.

#[test]
fn crate_compiles_and_strip_is_callable() {
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    // Identical inputs must produce StripOutput::no_change.
    let before = b"const x = 1;\n";
    let after = b"const x = 1;\n";
    let result = soll_strip::strip(before, after, &opts).expect("strip must succeed on identical inputs");
    assert_eq!(result.bytes, before);
    assert_eq!(result.essential_byte_count, 0);
    assert_eq!(result.total_byte_count, before.len() as u64);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo build -p soll-strip`
Expected: FAIL — `crates/strip/Cargo.toml` does not exist.

- [ ] **Step 3: Create Cargo.toml**

Create `crates/strip/Cargo.toml`:

```toml
[package]
name = "soll-strip"
version = "0.1.0"
edition.workspace = true
license.workspace = true

[lints]
workspace = true

[dependencies]
soll-core = { path = "../core" }
tree-sitter = "0.25"
tree-sitter-typescript = "0.23"
serde = { version = "1", features = ["derive"] }

[dev-dependencies]
serde_json = "1"
```

- [ ] **Step 4: Create lib.rs skeleton**

Create `crates/strip/src/lib.rs`:

```rust
//! `soll-strip` — strip non-essential edits (trivia, formatter noise, optionally
//! comments) between two versions of a TypeScript/TSX file.
//!
//! Given a `before` and `after` source pair, [`strip`] returns a single output
//! file: the `after` content, but with byte ranges that contain only
//! non-essential changes reverted to the `before` bytes. The output is a
//! regular file the caller can write to disk, feed to an LLM, or hash to
//! classify the change.
//!
//! See `docs/superpowers/specs/2026-04-30-soll-strip-design.md` for the full
//! design.

pub mod error;
pub mod options;

pub use error::StripError;
pub use options::{Language, StripOptions, StripOutput};

/// Strips non-essential changes between `before` and `after`, returning the
/// reconstructed file.
///
/// Stage 1 only in this scaffold: returns the `before` bytes verbatim when
/// the inputs are byte-identical, and returns `StripError::NotImplemented`
/// otherwise. Subsequent tasks fill in the real algorithm.
pub fn strip(
    before: &[u8],
    after: &[u8],
    _options: &StripOptions,
) -> Result<StripOutput, StripError> {
    if before == after {
        return Ok(StripOutput {
            bytes: before.to_vec(),
            essential_byte_count: 0,
            total_byte_count: before.len() as u64,
        });
    }
    Err(StripError::NotImplemented)
}
```

- [ ] **Step 5: Create error.rs**

Create `crates/strip/src/error.rs`:

```rust
//! Error types for `soll-strip`.
//!
//! Subsequent tasks expand this enum with real failure modes (parse failure,
//! invalid encoding, git lookup failure). The scaffold ships with a single
//! `NotImplemented` variant so callers can compile against the public API
//! before stages 2-5 land.

use std::fmt;

/// Top-level error type for the strip pipeline.
#[derive(Debug)]
pub enum StripError {
    /// Returned by the scaffold pipeline for any non-trivial input. Removed
    /// once the full algorithm lands.
    NotImplemented,
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::NotImplemented => write!(f, "strip pipeline is not yet implemented"),
        }
    }
}

impl std::error::Error for StripError {}
```

- [ ] **Step 6: Create options.rs**

Create `crates/strip/src/options.rs`:

```rust
//! Public option and result types for the strip pipeline.

/// Source language. v1 supports only TypeScript and TSX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Plain TypeScript (`.ts` / `.d.ts`).
    Typescript,
    /// TSX (`.tsx`) — TypeScript with JSX.
    Tsx,
}

/// Per-invocation options.
#[derive(Debug, Clone)]
pub struct StripOptions {
    /// Source language. Selects the tree-sitter grammar used for parsing.
    pub language: Language,
    /// When `true`, comment-only changes are also stripped. Defaults to `false`
    /// in the CLI (callers must opt in via `--strip-comments`).
    pub strip_comments: bool,
}

/// Output of a successful strip.
#[derive(Debug, Clone)]
pub struct StripOutput {
    /// The reconstructed file bytes.
    pub bytes: Vec<u8>,
    /// Sum of byte-range lengths emitted from the `after` file.
    ///
    /// `0` means the change was purely non-essential (formatter, trivia, or
    /// comments depending on options); the output equals `before` byte-for-byte.
    pub essential_byte_count: u64,
    /// Length of `bytes`, for convenience.
    pub total_byte_count: u64,
}
```

- [ ] **Step 7: Create README.md**

Create `crates/strip/README.md`:

```markdown
# soll-strip

Strip non-essential edits (trivia, formatter noise, optionally comments) between two versions of a TypeScript/TSX file.

## Why this crate exists

`git diff` shows everything: a renamed identifier and a quote-style flip both look like changes. For LLM consumption and refactor classification we want the *meaningful* edits only — the after file rewritten as if the formatter never ran.

## Architecture position

```
before.ts ─┐
           ├─→ parse (tree-sitter) → canonical view → pair-walk → byte map → emit → stripped.ts
after.ts  ─┘
```

The crate has no graph or store dependencies — stripping is a pure local operation between two byte buffers.

## How to use

```rust
use soll_strip::{strip, Language, StripOptions};

let opts = StripOptions {
    language: Language::Typescript,
    strip_comments: false,
};
let output = strip(before_bytes, after_bytes, &opts)?;
std::fs::write("stripped.ts", &output.bytes)?;
```

## How to develop

- Run unit + snapshot tests: `cargo xtask verify --filter strip`
- Add a snapshot scenario: drop `before.ts`, `after.ts`, `expected.ts` (and optional `flags.json`) into `tests/snapshot/<category>/<scenario>/`.
```

- [ ] **Step 8: Run smoke test to verify it passes**

Run: `cargo nextest-soll run -p soll-strip --test smoke`
Expected: PASS — `crate_compiles_and_strip_is_callable`.

- [ ] **Step 9: Run workspace verify to confirm nothing else broke**

Run: `cargo xtask verify --filter strip`
Expected: PASS — strip crate builds, lints clean, tests pass.

- [ ] **Step 10: Commit**

```bash
cargo fmt
git add crates/strip/Cargo.toml crates/strip/README.md crates/strip/src/ crates/strip/tests/
git commit -m "feat(strip): scaffold crates/strip with public API skeleton"
```

---

### Task 2: Tree-sitter parse wrapper with ERROR-node detection

**Files:**
- Create: `crates/strip/src/parse.rs`
- Modify: `crates/strip/src/lib.rs` (add `mod parse;`)
- Modify: `crates/strip/src/error.rs` (add `ParseFailed` variant)

- [ ] **Step 1: Write the failing test**

Add to `crates/strip/tests/smoke.rs`:

```rust
#[test]
fn parses_valid_typescript() {
    let tree = soll_strip::parse::parse(b"const x = 1;\n", soll_strip::Language::Typescript)
        .expect("valid TS must parse");
    assert!(!tree.root_node().has_error());
}

#[test]
fn parses_valid_tsx() {
    let tree = soll_strip::parse::parse(b"const x = <div />;\n", soll_strip::Language::Tsx)
        .expect("valid TSX must parse");
    assert!(!tree.root_node().has_error());
}

#[test]
fn rejects_invalid_typescript() {
    let result = soll_strip::parse::parse(b"const = ;\n", soll_strip::Language::Typescript);
    assert!(matches!(result, Err(soll_strip::StripError::ParseFailed { .. })));
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest-soll run -p soll-strip --test smoke parses_valid_typescript`
Expected: FAIL — `parse` module does not exist.

- [ ] **Step 3: Add `ParseFailed` variant to `StripError`**

In `crates/strip/src/error.rs`, replace the enum and `Display` impl:

```rust
/// Top-level error type for the strip pipeline.
#[derive(Debug)]
pub enum StripError {
    /// tree-sitter produced one or more `ERROR` nodes for either input. The
    /// `side` field identifies which buffer failed and the `byte_offset` points
    /// at the first error node's start in that buffer.
    ParseFailed { side: ParseSide, byte_offset: usize },
    /// Unused legacy variant kept until the full pipeline lands. Removed in
    /// Task 9 ("Top-level strip wiring").
    NotImplemented,
}

/// Identifies which buffer a `ParseFailed` came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseSide {
    Before,
    After,
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::ParseFailed { side, byte_offset } => write!(
                f,
                "tree-sitter parse failure on {side:?} side at byte {byte_offset}"
            ),
            StripError::NotImplemented => write!(f, "strip pipeline is not yet implemented"),
        }
    }
}
```

- [ ] **Step 4: Create parse.rs**

Create `crates/strip/src/parse.rs`:

```rust
//! Tree-sitter parse wrapper.
//!
//! Selects the TypeScript or TSX grammar based on [`Language`], parses the
//! source, and rejects any tree containing tree-sitter `ERROR` nodes. Returning
//! a parse error early prevents downstream stages from operating on a tree
//! whose structure we cannot trust.

use tree_sitter::{Parser, Tree};

use crate::error::{ParseSide, StripError};
use crate::options::Language;

/// Parses `source` with the grammar selected by `language`. Returns the parsed
/// tree on success.
///
/// The `side` parameter is unused at this layer — callers wrap the error in
/// [`map_parse_side`] to attach the buffer identity.
pub fn parse(source: &[u8], language: Language) -> Result<Tree, StripError> {
    parse_with_side(source, language, ParseSide::After)
}

/// Same as [`parse`], but tags the error with `side` for diagnostics.
pub fn parse_with_side(
    source: &[u8],
    language: Language,
    side: ParseSide,
) -> Result<Tree, StripError> {
    let mut parser = Parser::new();
    let lang = match language {
        Language::Typescript => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        Language::Tsx => tree_sitter_typescript::LANGUAGE_TSX.into(),
    };
    parser
        .set_language(&lang)
        .expect("tree-sitter language must load");

    let tree = parser
        .parse(source, None)
        .ok_or(StripError::ParseFailed { side, byte_offset: 0 })?;

    if let Some(err_node) = first_error_node(&tree) {
        return Err(StripError::ParseFailed {
            side,
            byte_offset: err_node.start_byte(),
        });
    }
    Ok(tree)
}

/// Walks `tree` and returns the first `ERROR` or missing node, if any.
fn first_error_node(tree: &Tree) -> Option<tree_sitter::Node<'_>> {
    let root = tree.root_node();
    if !root.has_error() {
        return None;
    }
    let mut cursor = root.walk();
    walk(&mut cursor)
}

fn walk<'a>(cursor: &mut tree_sitter::TreeCursor<'a>) -> Option<tree_sitter::Node<'a>> {
    let node = cursor.node();
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    if cursor.goto_first_child() {
        loop {
            if let Some(found) = walk(cursor) {
                cursor.goto_parent();
                return Some(found);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    None
}
```

- [ ] **Step 5: Wire `parse` module into lib.rs**

In `crates/strip/src/lib.rs`, add after the existing module declarations:

```rust
pub mod parse;
```

And re-export `ParseSide`:

```rust
pub use error::{ParseSide, StripError};
```

- [ ] **Step 6: Run tests to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test smoke`
Expected: PASS — all three parse tests pass.

- [ ] **Step 7: Run verify**

Run: `cargo xtask verify --filter strip`
Expected: PASS.

- [ ] **Step 8: Commit**

```bash
cargo fmt
git add crates/strip/src/ crates/strip/tests/smoke.rs
git commit -m "feat(strip): add tree-sitter parse wrapper with error-node detection"
```

---

### Task 3: Canonical view — token kinds + trivia stripping

**Files:**
- Create: `crates/strip/src/canonical.rs`
- Modify: `crates/strip/src/lib.rs` (add `mod canonical;`)
- Create: `crates/strip/tests/canonical_tests.rs`

- [ ] **Step 1: Write the failing test**

Create `crates/strip/tests/canonical_tests.rs`:

```rust
//! Tests for the canonical-view projection.

use soll_strip::canonical::{canonicalize, CanonicalKind};
use soll_strip::parse::parse;
use soll_strip::Language;

fn kinds(source: &[u8]) -> Vec<CanonicalKind> {
    let tree = parse(source, Language::Typescript).expect("parse");
    canonicalize(&tree, source, false)
        .tokens
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

#[test]
fn whitespace_only_change_yields_identical_kinds() {
    let a = kinds(b"const x = 1;\n");
    let b = kinds(b"const  x   =\n  1 ;\n");
    assert_eq!(a, b);
}

#[test]
fn blank_lines_are_stripped() {
    let a = kinds(b"const x = 1;\nconst y = 2;\n");
    let b = kinds(b"const x = 1;\n\n\nconst y = 2;\n");
    assert_eq!(a, b);
}

#[test]
fn bom_does_not_affect_canonical_stream() {
    let a = kinds(b"const x = 1;\n");
    let b = kinds("\u{feff}const x = 1;\n".as_bytes());
    assert_eq!(a, b);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests`
Expected: FAIL — `canonical` module does not exist.

- [ ] **Step 3: Create canonical.rs with trivia stripping**

Create `crates/strip/src/canonical.rs`:

```rust
//! Canonical view — projects a tree-sitter CST into a flat token stream that
//! drops trivia (whitespace, blank lines, BOM) and optionally drops comments.
//!
//! Subsequent tasks add formatter-equivalence normalization (Task 4) and
//! comment handling (Task 5). This task ships only the trivia layer.

use tree_sitter::{Node, Tree, TreeCursor};

/// One token in the canonical stream. Each token records the byte range of the
/// originating CST node so [`crate::pair_walk`] can map back from a "same"
/// classification to a byte range in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalToken {
    /// What kind of token this is. Equality on `CanonicalKind` is the basic
    /// "same / different" test in the pair walk.
    pub kind: CanonicalKind,
    /// Byte range of the originating CST node in the source buffer this token
    /// came from. Half-open: `[start, end)`.
    pub source_range: (usize, usize),
}

/// Canonical token kind. Leaf kinds carry their canonical literal value
/// (string contents, number value as bytes, identifier name) so equality
/// compares both shape and content. Branch kinds carry the tree-sitter node
/// kind id as their identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanonicalKind {
    /// Identifier, property name, type name, etc. Carries the identifier text.
    Identifier(Vec<u8>),
    /// String / template-without-expressions / numeric literal. Carries the
    /// canonical literal bytes (e.g. quote style stripped for strings).
    Literal(Vec<u8>),
    /// Branch node — carries the tree-sitter node-kind name (e.g.
    /// `"variable_declaration"`).
    Branch(&'static str),
    /// Punctuation or keyword that contributes to AST identity (e.g. `if`,
    /// `=>`, `=`). Carries the token text.
    Punct(&'static str),
}

/// Result of canonicalising a tree.
#[derive(Debug, Clone)]
pub struct CanonicalStream {
    pub tokens: Vec<CanonicalToken>,
}

/// Projects `tree` into the canonical stream.
///
/// `strip_comments` controls level-3 stripping: when `true`, comment nodes are
/// dropped; when `false`, they remain in the stream as `Branch("comment")`
/// tokens with their text in a child `Literal`.
pub fn canonicalize(tree: &Tree, source: &[u8], strip_comments: bool) -> CanonicalStream {
    let mut tokens = Vec::new();
    let mut cursor = tree.walk();
    visit(&mut cursor, source, strip_comments, &mut tokens);
    CanonicalStream { tokens }
}

fn visit(
    cursor: &mut TreeCursor<'_>,
    source: &[u8],
    strip_comments: bool,
    tokens: &mut Vec<CanonicalToken>,
) {
    let node = cursor.node();

    // Skip pure whitespace-equivalent nodes the grammar exposes.
    if is_trivia(node) {
        return;
    }

    // Comments are emitted only when `strip_comments == false`. When stripped,
    // the comment node and its children are skipped entirely so the surrounding
    // canonical stream behaves as if the comment never existed.
    if is_comment_node(node) {
        if strip_comments {
            return;
        }
        emit_leaf(node, source, tokens);
        return;
    }

    if is_leaf(node) {
        emit_leaf(node, source, tokens);
        return;
    }

    // Branch — emit our own marker, then visit children.
    tokens.push(CanonicalToken {
        kind: CanonicalKind::Branch(static_kind(node)),
        source_range: (node.start_byte(), node.end_byte()),
    });
    if cursor.goto_first_child() {
        loop {
            visit(cursor, source, strip_comments, tokens);
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
}

fn is_trivia(node: Node<'_>) -> bool {
    // tree-sitter's TS grammar does not normally expose whitespace as nodes;
    // any zero-width or named-empty node is treated as trivia defensively.
    node.start_byte() == node.end_byte()
}

fn is_comment_node(node: Node<'_>) -> bool {
    matches!(node.kind(), "comment" | "html_comment")
}

fn is_leaf(node: Node<'_>) -> bool {
    node.child_count() == 0 && node.start_byte() != node.end_byte()
}

fn emit_leaf(node: Node<'_>, source: &[u8], tokens: &mut Vec<CanonicalToken>) {
    let bytes = &source[node.start_byte()..node.end_byte()];
    let kind = match node.kind() {
        "identifier" | "type_identifier" | "property_identifier" | "shorthand_property_identifier" => {
            CanonicalKind::Identifier(bytes.to_vec())
        }
        "string" | "template_string" | "number" | "regex" => {
            // Real literal canonicalisation lands in Task 4. For now we keep
            // the raw bytes — whitespace/BOM tests pass because trivia is
            // already stripped above.
            CanonicalKind::Literal(bytes.to_vec())
        }
        kind => CanonicalKind::Punct(static_kind_str(kind)),
    };
    tokens.push(CanonicalToken {
        kind,
        source_range: (node.start_byte(), node.end_byte()),
    });
}

/// Returns a `'static` interned kind name for branch nodes. tree-sitter's
/// node-kind strings are `&'static str` already, so this is the identity
/// function — wrapped to make the contract explicit at the type level.
fn static_kind(node: Node<'_>) -> &'static str {
    static_kind_str(node.kind())
}

fn static_kind_str(s: &'static str) -> &'static str {
    s
}
```

- [ ] **Step 4: Wire canonical module**

In `crates/strip/src/lib.rs`, add:

```rust
pub mod canonical;
```

- [ ] **Step 5: Run tests to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests`
Expected: PASS — three trivia tests.

- [ ] **Step 6: Commit**

```bash
cargo fmt
git add crates/strip/src/ crates/strip/tests/canonical_tests.rs
git commit -m "feat(strip): canonical view with trivia stripping"
```

---

### Task 4: Canonical view — formatter-equivalence rules

Adds the rules that make this tool actually useful: quote style, trailing commas, optional parens, semicolon-vs-ASI, line-wrap-only differences.

**Files:**
- Modify: `crates/strip/src/canonical.rs`
- Modify: `crates/strip/tests/canonical_tests.rs`

- [ ] **Step 1: Write the failing test for quote normalization**

Append to `crates/strip/tests/canonical_tests.rs`:

```rust
#[test]
fn quote_style_is_normalized() {
    let single = kinds(b"const x = 'foo';\n");
    let double = kinds(b"const x = \"foo\";\n");
    let backtick = kinds(b"const x = `foo`;\n");
    assert_eq!(single, double);
    assert_eq!(single, backtick);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests quote_style_is_normalized`
Expected: FAIL — current implementation includes the quote characters in the literal bytes.

- [ ] **Step 3: Implement quote-style normalization**

In `crates/strip/src/canonical.rs`, replace the `"string" | "template_string"` arm in `emit_leaf`:

```rust
"string" | "string_fragment" => {
    let stripped = strip_string_quotes(node, source);
    CanonicalKind::Literal(stripped)
}
"template_string" => {
    if has_template_substitution(node) {
        // With substitutions, treat as a regular branch — handled by visit().
        // We should not be in `emit_leaf` for a substituted template; but
        // defensively keep the raw bytes if we get here.
        CanonicalKind::Literal(bytes.to_vec())
    } else {
        let stripped = strip_template_backticks(node, source);
        CanonicalKind::Literal(stripped)
    }
}
"number" => CanonicalKind::Literal(canonicalise_number(bytes)),
"regex" => CanonicalKind::Literal(bytes.to_vec()),
```

Add the helpers at the bottom of the file:

```rust
fn strip_string_quotes(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    if bytes.len() >= 2 && (bytes[0] == b'\'' || bytes[0] == b'"') && bytes[0] == bytes[bytes.len() - 1] {
        bytes[1..bytes.len() - 1].to_vec()
    } else {
        bytes.to_vec()
    }
}

fn strip_template_backticks(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    if bytes.len() >= 2 && bytes[0] == b'`' && bytes[bytes.len() - 1] == b'`' {
        bytes[1..bytes.len() - 1].to_vec()
    } else {
        bytes.to_vec()
    }
}

fn has_template_substitution(node: Node<'_>) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "template_substitution" {
            return true;
        }
    }
    false
}

fn canonicalise_number(bytes: &[u8]) -> Vec<u8> {
    // Drop numeric separators (`1_000_000` -> `1000000`). Hex/octal/binary
    // prefixes and decimal points are preserved as-is.
    bytes.iter().copied().filter(|b| *b != b'_').collect()
}
```

- [ ] **Step 4: Run quote-normalization test to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests quote_style_is_normalized`
Expected: PASS.

- [ ] **Step 5: Write failing test for trailing-comma equivalence**

Append to `canonical_tests.rs`:

```rust
#[test]
fn trailing_commas_are_dropped() {
    let with = kinds(b"const x = [1, 2, 3,];\n");
    let without = kinds(b"const x = [1, 2, 3];\n");
    assert_eq!(with, without);
}

#[test]
fn trailing_commas_in_object_are_dropped() {
    let with = kinds(b"const x = { a: 1, b: 2, };\n");
    let without = kinds(b"const x = { a: 1, b: 2 };\n");
    assert_eq!(with, without);
}

#[test]
fn trailing_commas_in_params_are_dropped() {
    let with = kinds(b"function f(a, b,) {}\n");
    let without = kinds(b"function f(a, b) {}\n");
    assert_eq!(with, without);
}
```

- [ ] **Step 6: Run tests to verify they fail**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests trailing_commas`
Expected: FAIL on all three — current implementation emits the comma punct token.

- [ ] **Step 7: Implement trailing-comma stripping in `visit`**

In `canonical.rs`, modify `visit` so that after collecting all children of a branch node, any trailing `,` punct token immediately before a closing punct (`]`, `)`, `}`, `>`) is removed. Add a post-processing step at the end of the children loop:

```rust
// After visiting all children of this branch node, drop trailing punctuation
// commas that appear immediately before closing brackets.
strip_trailing_commas(tokens, branch_start_index);
```

Where `branch_start_index` is `tokens.len()` captured before the children loop. Add the helper:

```rust
fn strip_trailing_commas(tokens: &mut Vec<CanonicalToken>, branch_start: usize) {
    let mut i = branch_start;
    while i + 1 < tokens.len() {
        let is_comma = matches!(&tokens[i].kind, CanonicalKind::Punct(",") );
        let next_is_close = matches!(
            &tokens[i + 1].kind,
            CanonicalKind::Punct(")") | CanonicalKind::Punct("]") | CanonicalKind::Punct("}") | CanonicalKind::Punct(">")
        );
        if is_comma && next_is_close {
            tokens.remove(i);
        } else {
            i += 1;
        }
    }
}
```

Wire `branch_start` capture in `visit`:

```rust
tokens.push(CanonicalToken {
    kind: CanonicalKind::Branch(static_kind(node)),
    source_range: (node.start_byte(), node.end_byte()),
});
let branch_start = tokens.len();
if cursor.goto_first_child() {
    loop {
        visit(cursor, source, strip_comments, tokens);
        if !cursor.goto_next_sibling() {
            break;
        }
    }
    cursor.goto_parent();
}
strip_trailing_commas(tokens, branch_start);
```

- [ ] **Step 8: Run trailing-comma tests to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests trailing_commas`
Expected: PASS — all three.

- [ ] **Step 9: Write failing test for optional parens**

Append:

```rust
#[test]
fn arrow_fn_single_param_parens_are_equivalent() {
    let with = kinds(b"const f = (x) => x;\n");
    let without = kinds(b"const f = x => x;\n");
    assert_eq!(with, without);
}

#[test]
fn redundant_grouping_parens_are_dropped() {
    let with = kinds(b"const x = ((1 + 2));\n");
    let without = kinds(b"const x = (1 + 2);\n");
    assert_eq!(with, without);
}
```

- [ ] **Step 10: Run tests to verify they fail**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests parens`
Expected: FAIL — paren punct tokens differ.

- [ ] **Step 11: Implement optional-paren stripping**

In `crates/strip/src/canonical.rs`, add transparent-branch handling at the top of `visit`, immediately AFTER the trivia/comment guards but BEFORE the existing leaf/branch dispatch. Two transparent cases: `parenthesized_expression` (any nesting) and `formal_parameters` with a single required parameter. Both skip pushing their own `Branch` token AND skip the surrounding `(`, `)`, and `,` punct tokens — recursing only into the inner expression(s).

Insert before the "Branch" handler block:

```rust
if node.kind() == "parenthesized_expression" {
    if cursor.goto_first_child() {
        loop {
            let child = cursor.node();
            if !matches!(child.kind(), "(" | ")") {
                visit(cursor, source, strip_comments, tokens);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    return;
}

if node.kind() == "formal_parameters" && single_required_param(node) {
    if cursor.goto_first_child() {
        loop {
            let child = cursor.node();
            // Skip the parens and any trailing comma — the single-param shape
            // canonicalises to just the identifier, matching the unparenthesised
            // arrow-fn form `x => ...`.
            if !matches!(child.kind(), "(" | ")" | ",") {
                visit(cursor, source, strip_comments, tokens);
            }
            if !cursor.goto_next_sibling() {
                break;
            }
        }
        cursor.goto_parent();
    }
    return;
}
```

Add helper:

```rust
fn single_required_param(node: Node<'_>) -> bool {
    let named: Vec<_> = (0..node.named_child_count())
        .filter_map(|i| node.named_child(i))
        .collect();
    named.len() == 1 && named[0].kind() == "required_parameter"
}
```

- [ ] **Step 12: Run paren tests to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests parens`
Expected: PASS — both.

- [ ] **Step 13: Write failing test for semicolon-vs-ASI equivalence**

Append:

```rust
#[test]
fn trailing_semicolons_are_dropped() {
    let with = kinds(b"const x = 1;\nconst y = 2;\n");
    let without = kinds(b"const x = 1\nconst y = 2\n");
    assert_eq!(with, without);
}
```

- [ ] **Step 14: Run test to verify failure**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests trailing_semicolons`
Expected: FAIL — `;` punct token present in one.

- [ ] **Step 15: Implement semicolon stripping**

Modify `emit_leaf` to drop `;` punct when the parent is a statement:

```rust
fn emit_leaf(node: Node<'_>, source: &[u8], tokens: &mut Vec<CanonicalToken>) {
    if node.kind() == ";" {
        return;
    }
    // ... existing body
}
```

- [ ] **Step 16: Run semicolon test to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests trailing_semicolons`
Expected: PASS.

- [ ] **Step 17: Write failing test for line-wrap equivalence**

Append:

```rust
#[test]
fn line_wrap_only_difference_is_equivalent() {
    let one_line = kinds(b"call(a, b, c);\n");
    let multi = kinds(b"call(\n  a,\n  b,\n  c,\n);\n");
    assert_eq!(one_line, multi);
}
```

- [ ] **Step 18: Run test**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests line_wrap`
Expected: PASS already, because trailing-comma + trivia stripping covers this case. If FAIL, the failure is informative — implement the missing rule.

- [ ] **Step 19: Run full canonical test suite**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests`
Expected: PASS — everything.

- [ ] **Step 20: Commit**

```bash
cargo fmt
git add crates/strip/src/canonical.rs crates/strip/tests/canonical_tests.rs
git commit -m "feat(strip): formatter equivalence — quotes, commas, parens, semis, wrap"
```

---

### Task 5: Canonical view — comment handling (level 3, opt-in)

**Files:**
- Modify: `crates/strip/tests/canonical_tests.rs`

(Implementation already lives in `is_comment_node` from Task 3. This task adds the test coverage that the flag works correctly and asserts the inverse — keeping comments preserves them in the stream.)

- [ ] **Step 1: Write failing test for comment-keeping default**

Append to `canonical_tests.rs`:

```rust
fn kinds_with(source: &[u8], strip_comments: bool) -> Vec<CanonicalKind> {
    let tree = parse(source, Language::Typescript).expect("parse");
    canonicalize(&tree, source, strip_comments)
        .tokens
        .into_iter()
        .map(|t| t.kind)
        .collect()
}

#[test]
fn comments_are_preserved_when_flag_is_off() {
    let with_comment = kinds_with(b"// hello\nconst x = 1;\n", false);
    let without = kinds_with(b"const x = 1;\n", false);
    assert_ne!(with_comment, without);
}

#[test]
fn comments_are_dropped_when_flag_is_on() {
    let with_comment = kinds_with(b"// hello\nconst x = 1;\n", true);
    let without = kinds_with(b"const x = 1;\n", true);
    assert_eq!(with_comment, without);
}

#[test]
fn block_comments_are_dropped_when_flag_is_on() {
    let with = kinds_with(b"/* hi */\nconst x = 1;\n", true);
    let without = kinds_with(b"const x = 1;\n", true);
    assert_eq!(with, without);
}
```

- [ ] **Step 2: Run tests**

Run: `cargo nextest-soll run -p soll-strip --test canonical_tests comments`
Expected: PASS — Task 3's `is_comment_node` already covers both branches.

If any test fails, the implementation in Task 3 missed a comment node kind. Inspect with `tree-sitter parse <file>` to identify the kind name and add it to `is_comment_node`.

- [ ] **Step 3: Commit**

```bash
git add crates/strip/tests/canonical_tests.rs
git commit -m "test(strip): cover comment-preserving and comment-stripping flag"
```

---

### Task 6: Patience-style LCS for variadic lists

**Files:**
- Create: `crates/strip/src/lcs.rs`
- Modify: `crates/strip/src/lib.rs` (add `mod lcs;`)
- Create: `crates/strip/tests/lcs_tests.rs`

- [ ] **Step 1: Write failing test**

Create `crates/strip/tests/lcs_tests.rs`:

```rust
//! Tests for Patience-style longest common subsequence on canonical nodes.

use soll_strip::lcs::{patience_align, Pair};

#[test]
fn identical_sequences_align_one_to_one() {
    let pairs = patience_align(&[1, 2, 3], &[1, 2, 3]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match { a_index: 0, b_index: 0 },
            Pair::Match { a_index: 1, b_index: 1 },
            Pair::Match { a_index: 2, b_index: 2 },
        ]
    );
}

#[test]
fn insertion_in_middle_keeps_outer_alignment() {
    let pairs = patience_align(&[1, 2, 4], &[1, 2, 3, 4]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match { a_index: 0, b_index: 0 },
            Pair::Match { a_index: 1, b_index: 1 },
            Pair::InsertB { b_index: 2 },
            Pair::Match { a_index: 2, b_index: 3 },
        ]
    );
}

#[test]
fn deletion_keeps_outer_alignment() {
    let pairs = patience_align(&[1, 2, 3, 4], &[1, 2, 4]);
    assert_eq!(
        pairs,
        vec![
            Pair::Match { a_index: 0, b_index: 0 },
            Pair::Match { a_index: 1, b_index: 1 },
            Pair::DeleteA { a_index: 2 },
            Pair::Match { a_index: 2, b_index: 2 },
        ]
    );
}

#[test]
fn fully_disjoint_sequences_have_no_matches() {
    let pairs = patience_align(&[1, 2, 3], &[4, 5, 6]);
    assert!(pairs.iter().all(|p| !matches!(p, Pair::Match { .. })));
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo nextest-soll run -p soll-strip --test lcs_tests`
Expected: FAIL — module does not exist.

- [ ] **Step 3: Implement LCS**

Create `crates/strip/src/lcs.rs`:

```rust
//! Patience-style longest common subsequence over slice indices.
//!
//! Used by the pair-walk to align variadic CST node lists (statement bodies,
//! named-import lists, struct-field lists). Patience LCS is preferred over
//! plain LCS because it favours unique-token anchors and produces alignments
//! that better preserve "outer structure" when an insertion / deletion happens
//! mid-list — the typical case for source-code edits.

/// Result of aligning two index sequences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pair {
    /// Index `a_index` in `a` matches index `b_index` in `b`.
    Match { a_index: usize, b_index: usize },
    /// Item at `b_index` in `b` was inserted (no counterpart in `a`).
    InsertB { b_index: usize },
    /// Item at `a_index` in `a` was deleted (no counterpart in `b`).
    DeleteA { a_index: usize },
}

/// Aligns two slices using Patience-style LCS over `Eq` items.
///
/// Returns a sequence of [`Pair`]s in input order: matches, insertions
/// (only-in-`b`), and deletions (only-in-`a`).
pub fn patience_align<T: Eq>(a: &[T], b: &[T]) -> Vec<Pair> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let unique_matches = unique_anchors(a, b);
    let lcs = patience_lcs(&unique_matches);

    interleave(a, b, &lcs)
}

/// Pairs of `(i, j)` where `a[i] == b[j]` and the value is unique within both
/// `a` and `b`. These act as anchors for patience LCS.
fn unique_anchors<T: Eq>(a: &[T], b: &[T]) -> Vec<(usize, usize)> {
    let mut anchors = Vec::new();
    for (i, ai) in a.iter().enumerate() {
        let a_unique = a.iter().filter(|x| *x == ai).count() == 1;
        if !a_unique {
            continue;
        }
        let matches: Vec<_> = b
            .iter()
            .enumerate()
            .filter(|(_, bj)| *bj == ai)
            .collect();
        if matches.len() == 1 {
            anchors.push((i, matches[0].0));
        }
    }
    anchors
}

/// Runs the patience LCS subroutine on a list of `(a_idx, b_idx)` anchors and
/// returns the longest increasing subsequence by `b_idx`.
fn patience_lcs(anchors: &[(usize, usize)]) -> Vec<(usize, usize)> {
    if anchors.is_empty() {
        return Vec::new();
    }
    // Sort anchors by a_idx (already in order from `unique_anchors`).
    // Find LIS on the b_idx column.
    let bs: Vec<usize> = anchors.iter().map(|(_, b)| *b).collect();
    let lis_indices = longest_increasing_subsequence(&bs);
    lis_indices.into_iter().map(|i| anchors[i]).collect()
}

fn longest_increasing_subsequence(values: &[usize]) -> Vec<usize> {
    let n = values.len();
    if n == 0 {
        return Vec::new();
    }
    let mut tails_index: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; n];

    for i in 0..n {
        let v = values[i];
        let pos = tails_index.partition_point(|&j| values[j] < v);
        if pos == tails_index.len() {
            tails_index.push(i);
        } else {
            tails_index[pos] = i;
        }
        prev[i] = if pos > 0 { Some(tails_index[pos - 1]) } else { None };
    }

    let mut result = Vec::new();
    let mut current = tails_index.last().copied();
    while let Some(i) = current {
        result.push(i);
        current = prev[i];
    }
    result.reverse();
    result
}

fn interleave<T: Eq>(a: &[T], b: &[T], matches: &[(usize, usize)]) -> Vec<Pair> {
    let mut pairs = Vec::new();
    let mut ai = 0usize;
    let mut bi = 0usize;
    let mut mi = 0usize;

    loop {
        if mi < matches.len() {
            let (a_anchor, b_anchor) = matches[mi];
            // Drain non-matched items in a up to this anchor.
            while ai < a_anchor {
                pairs.push(Pair::DeleteA { a_index: ai });
                ai += 1;
            }
            while bi < b_anchor {
                pairs.push(Pair::InsertB { b_index: bi });
                bi += 1;
            }
            pairs.push(Pair::Match {
                a_index: a_anchor,
                b_index: b_anchor,
            });
            ai = a_anchor + 1;
            bi = b_anchor + 1;
            mi += 1;
        } else {
            while ai < a.len() {
                pairs.push(Pair::DeleteA { a_index: ai });
                ai += 1;
            }
            while bi < b.len() {
                pairs.push(Pair::InsertB { b_index: bi });
                bi += 1;
            }
            break;
        }
    }
    pairs
}
```

- [ ] **Step 4: Wire module**

In `crates/strip/src/lib.rs`, add:

```rust
pub mod lcs;
```

- [ ] **Step 5: Run tests to verify pass**

Run: `cargo nextest-soll run -p soll-strip --test lcs_tests`
Expected: PASS — all four tests.

- [ ] **Step 6: Commit**

```bash
cargo fmt
git add crates/strip/src/lcs.rs crates/strip/src/lib.rs crates/strip/tests/lcs_tests.rs
git commit -m "feat(strip): patience-style LCS for variadic list alignment"
```

---

### Task 7: Pair-walk — leaf classification + LCS application

**Files:**
- Create: `crates/strip/src/pair_walk.rs`
- Modify: `crates/strip/src/lib.rs`
- Create: `crates/strip/tests/pair_walk_tests.rs`

- [ ] **Step 1: Write failing test for identical trees**

Create `crates/strip/tests/pair_walk_tests.rs`:

```rust
//! Tests for the pair-walk alignment between two parsed trees.

use soll_strip::canonical::canonicalize;
use soll_strip::pair_walk::{pair_walk, PairWalkOutput};
use soll_strip::parse::parse;
use soll_strip::Language;

fn align(before: &[u8], after: &[u8], strip_comments: bool) -> PairWalkOutput {
    let bt = parse(before, Language::Typescript).expect("before parse");
    let at = parse(after, Language::Typescript).expect("after parse");
    pair_walk(&bt, before, &at, after, strip_comments)
}

#[test]
fn identical_sources_have_no_essential_ranges() {
    let out = align(b"const x = 1;\n", b"const x = 1;\n", false);
    assert!(out.essential_ranges.is_empty());
}

#[test]
fn quote_only_change_has_no_essential_ranges() {
    let out = align(b"const x = 'hi';\n", b"const x = \"hi\";\n", false);
    assert!(out.essential_ranges.is_empty());
}

#[test]
fn identifier_rename_creates_essential_range() {
    let out = align(b"const foo = 1;\n", b"const bar = 1;\n", false);
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    assert_eq!(&b"const bar = 1;\n"[start..end], b"bar");
}

#[test]
fn literal_value_change_creates_essential_range() {
    let out = align(b"const x = 1;\n", b"const x = 2;\n", false);
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    assert_eq!(&b"const x = 2;\n"[start..end], b"2");
}

#[test]
fn inserted_statement_creates_essential_range_for_only_inserted_line() {
    let out = align(
        b"const a = 1;\nconst c = 3;\n",
        b"const a = 1;\nconst b = 2;\nconst c = 3;\n",
        false,
    );
    // Exactly one essential range covering "const b = 2;" (plus optional trailing newline)
    assert_eq!(out.essential_ranges.len(), 1);
    let (start, end) = out.essential_ranges[0];
    let span = &b"const a = 1;\nconst b = 2;\nconst c = 3;\n"[start..end];
    assert!(span.starts_with(b"const b = 2"), "span was {:?}", span);
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo nextest-soll run -p soll-strip --test pair_walk_tests`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement pair_walk.rs**

The pair-walk operates directly on two parsed `tree_sitter::Tree`s plus the original byte buffers — not on the flat canonical stream. The reason: tree-shaped recursion is needed to scope essential ranges to the smallest mismatched subtree. The canonical view from Tasks 3-5 is reused per-node to compute the "shape" used for sibling alignment.

Create `crates/strip/src/pair_walk.rs`:

```rust
//! Tree-recursive pair-walk between two parsed trees.
//!
//! At each node pair:
//! 1. Compute a canonical shape (kind + leaf canonical value) for each side.
//! 2. If shapes differ, mark the *after* node's byte range as essential and
//!    stop recursing.
//! 3. If shapes match and the subtree is "fully matched" (no descendant
//!    differs), record one pairing for the whole pair and stop recursing.
//! 4. Otherwise, align children with [`crate::lcs::patience_align`] over
//!    their canonical shape sequence, recurse pairwise into matched
//!    children, and mark inserted-into-after children as essential.

use tree_sitter::{Node, Tree};

use crate::lcs::{patience_align, Pair};

/// Output of a pair-walk over two parsed trees.
#[derive(Debug, Clone)]
pub struct PairWalkOutput {
    /// Sorted non-overlapping byte ranges in the after file that contain
    /// essential edits.
    pub essential_ranges: Vec<(usize, usize)>,
    /// Pairings between unchanged after-byte ranges and their before-byte
    /// counterparts, sorted by after-side start byte. A pairing covers a
    /// fully-matched subtree — every byte inside its `after_range` is safe
    /// to source from the corresponding `before_range`.
    pub pairing: Vec<Pairing>,
}

/// One pairing between an after byte range and its before counterpart.
#[derive(Debug, Clone)]
pub struct Pairing {
    pub after_range: (usize, usize),
    pub before_range: (usize, usize),
}

/// Driver: takes both trees + sources + comment-stripping flag, produces the
/// merged output.
pub fn pair_walk(
    before_tree: &Tree,
    before_src: &[u8],
    after_tree: &Tree,
    after_src: &[u8],
    strip_comments: bool,
) -> PairWalkOutput {
    let mut essential = Vec::new();
    let mut pairing = Vec::new();
    walk_node(
        before_tree.root_node(),
        before_src,
        after_tree.root_node(),
        after_src,
        strip_comments,
        &mut essential,
        &mut pairing,
    );

    essential.sort_by_key(|r: &(usize, usize)| r.0);
    PairWalkOutput {
        essential_ranges: merge_ranges(essential),
        pairing,
    }
}

/// Recursive node-pair walker. Records exactly one outcome per node pair:
/// either a single `Pairing` (fully-matched subtree) or an essential range
/// (shape mismatch), or a recursion into children (partial match).
fn walk_node(
    a: Node<'_>,
    a_src: &[u8],
    b: Node<'_>,
    b_src: &[u8],
    strip_comments: bool,
    essential: &mut Vec<(usize, usize)>,
    pairing: &mut Vec<Pairing>,
) {
    // Shape mismatch at this level — entire after-subtree is essential.
    if !shapes_match(a, a_src, b, b_src) {
        essential.push((b.start_byte(), b.end_byte()));
        return;
    }

    // Same shape. Collect meaningful (non-trivia, non-comment-when-stripped)
    // children for both sides.
    let a_children = meaningful_children(a, strip_comments);
    let b_children = meaningful_children(b, strip_comments);

    // Leaf or transparent: no children to align. The shape match above is
    // sufficient — record the pairing and return.
    if a_children.is_empty() && b_children.is_empty() {
        pairing.push(Pairing {
            after_range: (b.start_byte(), b.end_byte()),
            before_range: (a.start_byte(), a.end_byte()),
        });
        return;
    }

    // Align child shape sequences with patience LCS.
    let a_shapes: Vec<ChildShape> = a_children.iter().map(|n| ChildShape::of(*n, a_src)).collect();
    let b_shapes: Vec<ChildShape> = b_children.iter().map(|n| ChildShape::of(*n, b_src)).collect();
    let pairs = patience_align(&a_shapes, &b_shapes);

    let mut all_matched = a_children.len() == b_children.len();
    let mut nested_essential = Vec::new();
    let mut nested_pairing = Vec::new();

    for pair in &pairs {
        match pair {
            Pair::Match { a_index, b_index } => {
                walk_node(
                    a_children[*a_index],
                    a_src,
                    b_children[*b_index],
                    b_src,
                    strip_comments,
                    &mut nested_essential,
                    &mut nested_pairing,
                );
            }
            Pair::InsertB { b_index } => {
                let n = b_children[*b_index];
                nested_essential.push((n.start_byte(), n.end_byte()));
                all_matched = false;
            }
            Pair::DeleteA { .. } => {
                all_matched = false;
            }
        }
    }

    // If every child paired off perfectly with no nested essential ranges and
    // no shape divergence within, record one pairing for the whole subtree.
    // Otherwise, propagate the nested results upwards.
    if all_matched && nested_essential.is_empty() {
        pairing.push(Pairing {
            after_range: (b.start_byte(), b.end_byte()),
            before_range: (a.start_byte(), a.end_byte()),
        });
        // Nested pairings from "all matched" subtrees are subsumed by this
        // outer pairing — drop them to keep the pairing list small.
        return;
    }

    essential.extend(nested_essential);
    pairing.extend(nested_pairing);
}

/// Returns true if both nodes have the same canonical shape — same kind, and
/// for leaves, the same canonical leaf value (computed via the same rules as
/// [`crate::canonical`]).
fn shapes_match(a: Node<'_>, a_src: &[u8], b: Node<'_>, b_src: &[u8]) -> bool {
    if a.kind() != b.kind() {
        return false;
    }
    if a.child_count() == 0 && b.child_count() == 0 {
        return canonical_leaf(a, a_src) == canonical_leaf(b, b_src);
    }
    true
}

/// Canonical leaf value used by `shapes_match` for leaf comparison. Mirrors
/// the rules in [`crate::canonical::emit_leaf`] — quote-stripping for strings,
/// numeric-separator removal for numbers, raw bytes otherwise.
fn canonical_leaf(node: Node<'_>, source: &[u8]) -> Vec<u8> {
    let bytes = &source[node.start_byte()..node.end_byte()];
    match node.kind() {
        "string" => crate::canonical::strip_string_quotes(node, source),
        "template_string" if !crate::canonical::has_template_substitution(node) => {
            crate::canonical::strip_template_backticks(node, source)
        }
        "number" => crate::canonical::canonicalise_number(bytes),
        ";" => Vec::new(), // semicolons are trivia — equal to "no semicolon"
        _ => bytes.to_vec(),
    }
}

/// Filters out trivia, separators, and (when requested) comment nodes from
/// a node's children. Drops:
///
/// - zero-width nodes (defensive; tree-sitter rarely exposes these)
/// - `;` (statement terminators — equivalent to ASI)
/// - `,` (list separators — trailing-comma equivalence)
/// - comments, when `strip_comments` is set
///
/// Transparent wrappers (parenthesized_expression, single-param
/// formal_parameters) are not skipped here — shape-match-with-recursion
/// handles them naturally, and a `(x)` expression already has identical kind
/// on both sides as long as both have parens. Mismatched paren usage between
/// before and after will produce an essential range covering the whole
/// expression. v2 should add explicit transparent-wrapper handling to keep
/// the essential range tight.
fn meaningful_children(node: Node<'_>, strip_comments: bool) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.children(&mut cursor)
        .filter(|c| {
            if c.start_byte() == c.end_byte() {
                return false;
            }
            if matches!(c.kind(), ";" | ",") {
                return false;
            }
            if strip_comments && matches!(c.kind(), "comment" | "html_comment") {
                return false;
            }
            true
        })
        .collect()
}

/// Per-child "shape" for sibling alignment. Encoded as a 64-bit hash of the
/// subtree's canonical form (recursive kind + canonical-leaf signature). Two
/// children compare equal if their hashes match — collisions on u64 are
/// vanishingly rare for source code, and patience LCS only relies on this
/// equality for anchor selection.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ChildShape(u64);

impl ChildShape {
    fn of(node: Node<'_>, source: &[u8]) -> Self {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::Hasher;
        let mut h = DefaultHasher::new();
        hash_node(node, source, &mut h);
        ChildShape(h.finish())
    }
}

fn hash_node<H: std::hash::Hasher>(node: Node<'_>, source: &[u8], h: &mut H) {
    h.write(node.kind().as_bytes());
    h.write_u8(0);
    if node.child_count() == 0 {
        let leaf = canonical_leaf(node, source);
        h.write(&leaf);
        h.write_u8(0);
    } else {
        let mut cursor = node.walk();
        for child in node.children(&mut cursor) {
            if child.start_byte() == child.end_byte() {
                continue;
            }
            hash_node(child, source, h);
        }
    }
}

fn merge_ranges(mut input: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if input.is_empty() {
        return input;
    }
    input.sort_by_key(|r| r.0);
    let mut out = Vec::with_capacity(input.len());
    let mut current = input[0];
    for r in input.into_iter().skip(1) {
        if r.0 <= current.1 {
            current.1 = current.1.max(r.1);
        } else {
            out.push(current);
            current = r;
        }
    }
    out.push(current);
    out
}
```

The pair-walk reuses the leaf-canonicalisation rules from `canonical.rs`. In `crates/strip/src/canonical.rs`, change the visibility of the four helpers added in Task 4 from `fn` to `pub(crate) fn`:

- `pub(crate) fn strip_string_quotes(node: Node<'_>, source: &[u8]) -> Vec<u8>`
- `pub(crate) fn strip_template_backticks(node: Node<'_>, source: &[u8]) -> Vec<u8>`
- `pub(crate) fn has_template_substitution(node: Node<'_>) -> bool`
- `pub(crate) fn canonicalise_number(bytes: &[u8]) -> Vec<u8>`

- [ ] **Step 4: Wire module**

In `crates/strip/src/lib.rs`, add:

```rust
pub mod pair_walk;
```

- [ ] **Step 5: Run pair_walk tests**

Run: `cargo nextest-soll run -p soll-strip --test pair_walk_tests`
Expected: PASS — five tests.

- [ ] **Step 6: Commit**

```bash
cargo fmt
git add crates/strip/src/pair_walk.rs crates/strip/src/lib.rs crates/strip/tests/pair_walk_tests.rs
git commit -m "feat(strip): pair-walk essential-range collection with LCS alignment"
```

---

### Task 8: Byte-range emit

**Files:**
- Create: `crates/strip/src/emit.rs`
- Modify: `crates/strip/src/lib.rs`
- Create: `crates/strip/tests/emit_tests.rs`

- [ ] **Step 1: Write failing test**

Create `crates/strip/tests/emit_tests.rs`:

```rust
//! Tests for byte-range emit.

use soll_strip::emit::reconstruct;
use soll_strip::pair_walk::Pairing;

#[test]
fn no_essential_ranges_returns_before_bytes() {
    let before = b"hello";
    let after = b"HELLO";
    let pairing = vec![Pairing {
        after_range: (0, 5),
        before_range: (0, 5),
    }];
    let out = reconstruct(before, after, &[], &pairing);
    assert_eq!(out, b"hello");
}

#[test]
fn fully_essential_returns_after_bytes() {
    let before = b"";
    let after = b"hello";
    let out = reconstruct(before, after, &[(0, 5)], &[]);
    assert_eq!(out, b"hello");
}

#[test]
fn mixed_emits_before_for_unchanged_after_for_essential() {
    // "hello world" -> "HELLO world"
    let before = b"hello world";
    let after = b"HELLO world";
    let pairing = vec![Pairing {
        after_range: (5, 11), // " world"
        before_range: (5, 11),
    }];
    let out = reconstruct(before, after, &[(0, 5)], &pairing);
    // Essential range (0,5) emits after bytes "HELLO". Then (5,11) is paired,
    // so we emit before bytes for that range, which is " world".
    assert_eq!(out, b"HELLO world");
}

#[test]
fn unpaired_unchanged_region_falls_back_to_after_bytes() {
    let before = b"";
    let after = b"new code";
    let out = reconstruct(before, after, &[], &[]);
    assert_eq!(out, b"new code");
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo nextest-soll run -p soll-strip --test emit_tests`
Expected: FAIL — module missing.

- [ ] **Step 3: Implement emit.rs**

Pairings produced by Task 7 are non-overlapping (each represents a fully-matched subtree, and a parent's "all matched" decision subsumes its children's pairings). They are also disjoint from essential ranges (a pairing only exists when the entire subtree matched). This makes emit straightforward: walk after bytes; entering a pairing splices in the before bytes wholesale; entering an essential range emits after bytes; everything else emits after bytes.

Create `crates/strip/src/emit.rs`:

```rust
//! Reconstructs the stripped output by walking the after-file byte-by-byte
//! and splicing in before bytes wherever a `Pairing` covers the position.
//!
//! `Pairing.after_range` and essential ranges are guaranteed disjoint by the
//! pair-walk in `crate::pair_walk`. Pairings are also non-overlapping with
//! one another (a parent's "all matched" decision absorbs its children's
//! pairings into a single record).

use crate::pair_walk::Pairing;

/// Reconstructs the stripped output.
pub fn reconstruct(
    before: &[u8],
    after: &[u8],
    essential_ranges: &[(usize, usize)],
    pairing: &[Pairing],
) -> Vec<u8> {
    let mut sorted_pairings: Vec<&Pairing> = pairing.iter().collect();
    sorted_pairings.sort_by_key(|p| p.after_range.0);

    let mut sorted_essential: Vec<(usize, usize)> = essential_ranges.to_vec();
    sorted_essential.sort_by_key(|r| r.0);

    let mut out = Vec::with_capacity(after.len());
    let mut pos = 0usize;
    let mut next_pairing = 0usize;
    let mut next_essential = 0usize;

    while pos < after.len() {
        // Pairing starts at this exact position?
        if next_pairing < sorted_pairings.len()
            && sorted_pairings[next_pairing].after_range.0 == pos
        {
            let p = sorted_pairings[next_pairing];
            out.extend_from_slice(&before[p.before_range.0..p.before_range.1]);
            pos = p.after_range.1;
            next_pairing += 1;
            // Skip over essential entries fully covered by this pairing — none
            // should exist by construction, but defensive code handles the case.
            while next_essential < sorted_essential.len()
                && sorted_essential[next_essential].1 <= pos
            {
                next_essential += 1;
            }
            continue;
        }
        // Essential range starts at this position?
        if next_essential < sorted_essential.len()
            && sorted_essential[next_essential].0 == pos
        {
            let r = sorted_essential[next_essential];
            out.extend_from_slice(&after[r.0..r.1]);
            pos = r.1;
            next_essential += 1;
            continue;
        }
        // No pairing or essential here: emit after byte verbatim. This covers
        // gaps between matched siblings (whitespace, separators) — see plan
        // notes for v1 limitations on gap handling.
        out.push(after[pos]);
        pos += 1;
    }
    out
}
```

- [ ] **Step 4: Wire module**

In `lib.rs`:

```rust
pub mod emit;
```

- [ ] **Step 5: Run tests**

Run: `cargo nextest-soll run -p soll-strip --test emit_tests`
Expected: PASS — four tests.

- [ ] **Step 6: Commit**

```bash
cargo fmt
git add crates/strip/src/emit.rs crates/strip/src/lib.rs crates/strip/tests/emit_tests.rs
git commit -m "feat(strip): byte-range emit with paired-before splicing"
```

---

### Task 9: Top-level `strip()` wiring + UTF-8 validation

**Files:**
- Modify: `crates/strip/src/lib.rs`
- Modify: `crates/strip/src/error.rs`
- Modify: `crates/strip/tests/smoke.rs`

- [ ] **Step 1: Write failing test for end-to-end**

Append to `crates/strip/tests/smoke.rs`:

```rust
#[test]
fn formatter_only_change_returns_before_bytes() {
    let before = b"const x = 'foo';\n";
    let after = b"const x = \"foo\";\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert_eq!(out.bytes, before);
    assert_eq!(out.essential_byte_count, 0);
}

#[test]
fn essential_change_emits_after_bytes_in_changed_region() {
    let before = b"const x = 1;\n";
    let after = b"const x = 2;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert_eq!(out.bytes, after);
    assert!(out.essential_byte_count > 0);
}

#[test]
fn mixed_change_preserves_before_style_around_essential_edit() {
    // Before uses single quotes everywhere. After uses double quotes (formatter
    // change) AND renames `foo` to `bar`. Output must keep single quotes but
    // reflect the rename.
    let before = b"const foo = 'hi';\nconst other = 'there';\n";
    let after = b"const bar = \"hi\";\nconst other = \"there\";\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(before, after, &opts).expect("strip");
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("'hi'"),
        "output must keep single quotes"
    );
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("'there'"),
        "output must keep single quotes for unchanged region"
    );
    assert!(
        std::str::from_utf8(&out.bytes).unwrap().contains("bar"),
        "output must reflect identifier rename"
    );
    assert!(
        !std::str::from_utf8(&out.bytes).unwrap().contains("foo"),
        "output must drop the renamed identifier"
    );
}

#[test]
fn rejects_non_utf8_input() {
    let before: &[u8] = &[0xff, 0xfe, 0xfd];
    let after: &[u8] = b"const x = 1;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let err = soll_strip::strip(before, after, &opts).unwrap_err();
    assert!(matches!(err, soll_strip::StripError::InvalidEncoding { .. }));
}

#[test]
fn empty_before_emits_after_verbatim() {
    let after = b"const x = 1;\n";
    let opts = soll_strip::StripOptions {
        language: soll_strip::Language::Typescript,
        strip_comments: false,
    };
    let out = soll_strip::strip(b"", after, &opts).expect("strip");
    assert_eq!(out.bytes, after);
    assert_eq!(out.essential_byte_count, after.len() as u64);
    assert_eq!(out.total_byte_count, after.len() as u64);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo nextest-soll run -p soll-strip --test smoke formatter_only`
Expected: FAIL — `strip()` returns `NotImplemented` for non-identical inputs.

- [ ] **Step 3: Add `InvalidEncoding` variant to error**

In `crates/strip/src/error.rs`, replace the enum with:

```rust
#[derive(Debug)]
pub enum StripError {
    ParseFailed { side: ParseSide, byte_offset: usize },
    InvalidEncoding { side: ParseSide },
}

impl fmt::Display for StripError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StripError::ParseFailed { side, byte_offset } => write!(
                f,
                "tree-sitter parse failure on {side:?} side at byte {byte_offset}"
            ),
            StripError::InvalidEncoding { side } => {
                write!(f, "{side:?} input is not valid UTF-8")
            }
        }
    }
}
```

(The `NotImplemented` variant is removed — Task 9 lands the full pipeline.)

- [ ] **Step 4: Implement the full pipeline in `strip()`**

In `crates/strip/src/lib.rs`, replace `strip` and remove the `NotImplemented` import:

```rust
use crate::emit::reconstruct;
use crate::error::ParseSide;
use crate::pair_walk::pair_walk;
use crate::parse::parse_with_side;

pub fn strip(
    before: &[u8],
    after: &[u8],
    options: &StripOptions,
) -> Result<StripOutput, StripError> {
    if std::str::from_utf8(before).is_err() {
        return Err(StripError::InvalidEncoding { side: ParseSide::Before });
    }
    if std::str::from_utf8(after).is_err() {
        return Err(StripError::InvalidEncoding { side: ParseSide::After });
    }

    // Empty before means "no prior version" — emit after verbatim. Avoids
    // edge cases in tree-sitter parsing of empty input and matches the
    // spec's "new file" rule.
    if before.is_empty() {
        return Ok(StripOutput {
            bytes: after.to_vec(),
            essential_byte_count: after.len() as u64,
            total_byte_count: after.len() as u64,
        });
    }

    let before_tree = parse_with_side(before, options.language, ParseSide::Before)?;
    let after_tree = parse_with_side(after, options.language, ParseSide::After)?;

    let walk = pair_walk(&before_tree, before, &after_tree, after, options.strip_comments);

    let bytes = reconstruct(before, after, &walk.essential_ranges, &walk.pairing);
    let essential_byte_count = walk
        .essential_ranges
        .iter()
        .map(|(s, e)| (*e as u64) - (*s as u64))
        .sum();
    let total_byte_count = bytes.len() as u64;

    Ok(StripOutput {
        bytes,
        essential_byte_count,
        total_byte_count,
    })
}
```

Update the re-exports:

```rust
pub use error::{ParseSide, StripError};
```

- [ ] **Step 5: Run smoke + canonical + pair_walk + emit + lcs**

Run: `cargo nextest-soll run -p soll-strip`
Expected: PASS — all tests across all suites.

- [ ] **Step 6: Run full verify**

Run: `cargo xtask verify --filter strip`
Expected: PASS — fmt, clippy, nextest.

- [ ] **Step 7: Commit**

```bash
cargo fmt
git add crates/strip/src/lib.rs crates/strip/src/error.rs crates/strip/tests/smoke.rs
git commit -m "feat(strip): wire end-to-end strip pipeline with utf-8 guard"
```

---

### Task 10: Snapshot test harness + scenarios

**Files:**
- Create: `crates/strip/tests/snapshot.rs`
- Create: `crates/strip/tests/snapshot/formatter_only/quotes/before.ts`
- Create: `crates/strip/tests/snapshot/formatter_only/quotes/after.ts`
- Create: `crates/strip/tests/snapshot/formatter_only/quotes/expected.ts`
- Create: `crates/strip/tests/snapshot/formatter_only/trailing_commas/{before,after,expected}.ts`
- Create: `crates/strip/tests/snapshot/comments_only/added/{before,after,expected}.ts`
- Create: `crates/strip/tests/snapshot/comments_only/added/flags.json`
- Create: `crates/strip/tests/snapshot/essential/identifier_rename/{before,after,expected}.ts`
- Create: `crates/strip/tests/snapshot/mixed/quote_flip_with_rename/{before,after,expected}.ts`
- Create: `crates/strip/tests/snapshot/error/parse_error/{before,after}.ts`
- Create: `crates/strip/tests/snapshot/error/parse_error/error.txt`

- [ ] **Step 1: Write the harness**

Create `crates/strip/tests/snapshot.rs`:

```rust
//! Walks `tests/snapshot/<category>/<scenario>/` directories and asserts that
//! `strip(before, after, flags)` produces `expected.ts` (or fails with the
//! error code in `error.txt` for the `error/` category).

use std::fs;
use std::path::{Path, PathBuf};

use soll_strip::{strip, Language, StripError, StripOptions};

#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
struct Flags {
    strip_comments: bool,
    language: Option<String>,
}

#[test]
fn snapshot_scenarios() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/snapshot");
    let mut failures = Vec::new();
    let mut count = 0;

    for category in read_dirs(&root) {
        for scenario in read_dirs(&category) {
            count += 1;
            if let Err(msg) = run_scenario(&scenario) {
                failures.push(format!("{}: {}", scenario.display(), msg));
            }
        }
    }

    assert!(count > 0, "expected at least one snapshot scenario at {root:?}");
    if !failures.is_empty() {
        panic!("{} snapshot failures:\n  {}", failures.len(), failures.join("\n  "));
    }
}

fn run_scenario(dir: &Path) -> Result<(), String> {
    let before = fs::read(dir.join("before.ts")).map_err(|e| format!("read before: {e}"))?;
    let after = fs::read(dir.join("after.ts")).map_err(|e| format!("read after: {e}"))?;

    let flags: Flags = match fs::read(dir.join("flags.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("flags.json: {e}"))?,
        Err(_) => Flags::default(),
    };
    let opts = StripOptions {
        language: language_from(&flags),
        strip_comments: flags.strip_comments,
    };

    let result = strip(&before, &after, &opts);

    if dir.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some("error") {
        let want = fs::read_to_string(dir.join("error.txt"))
            .map_err(|e| format!("read error.txt: {e}"))?
            .trim()
            .to_string();
        let got = match result {
            Err(StripError::ParseFailed { .. }) => "PARSE_FAILED",
            Err(StripError::InvalidEncoding { .. }) => "INVALID_ENCODING",
            Ok(_) => return Err("expected error, got Ok".into()),
        };
        if got != want {
            return Err(format!("expected error {want}, got {got}"));
        }
        return Ok(());
    }

    let output = result.map_err(|e| format!("strip failed: {e}"))?;
    let expected = fs::read(dir.join("expected.ts")).map_err(|e| format!("read expected: {e}"))?;
    if output.bytes != expected {
        return Err(format!(
            "output mismatch\n--- expected ---\n{}\n--- got ---\n{}",
            String::from_utf8_lossy(&expected),
            String::from_utf8_lossy(&output.bytes),
        ));
    }
    Ok(())
}

fn language_from(flags: &Flags) -> Language {
    match flags.language.as_deref() {
        Some("tsx") => Language::Tsx,
        _ => Language::Typescript,
    }
}

fn read_dirs(p: &Path) -> Vec<PathBuf> {
    fs::read_dir(p)
        .into_iter()
        .flatten()
        .filter_map(|r| r.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}
```

- [ ] **Step 2: Add `serde_json` to dev-deps if not already present**

`serde_json = "1"` is already in dev-deps from Task 1. Verify with:

Run: `grep serde_json crates/strip/Cargo.toml`
Expected: matches `serde_json = "1"`. If missing, append to `[dev-dependencies]`.

- [ ] **Step 3: Add scenario — formatter_only/quotes**

Create `crates/strip/tests/snapshot/formatter_only/quotes/before.ts`:

```typescript
const greeting = 'hello';
const farewell = 'goodbye';
```

Create `crates/strip/tests/snapshot/formatter_only/quotes/after.ts`:

```typescript
const greeting = "hello";
const farewell = "goodbye";
```

Create `crates/strip/tests/snapshot/formatter_only/quotes/expected.ts` — same content as `before.ts`:

```typescript
const greeting = 'hello';
const farewell = 'goodbye';
```

- [ ] **Step 4: Add scenario — formatter_only/trailing_commas**

`before.ts`:
```typescript
const xs = [1, 2, 3];
function f(a, b) {}
```

`after.ts`:
```typescript
const xs = [1, 2, 3,];
function f(a, b,) {}
```

`expected.ts` — same as `before.ts`.

- [ ] **Step 5: Add scenario — comments_only/added (flags: strip_comments=true)**

`before.ts`:
```typescript
const x = 1;
```

`after.ts`:
```typescript
// new comment
const x = 1; // trailing
```

`expected.ts` — same as `before.ts`.

`flags.json`:
```json
{ "strip_comments": true }
```

- [ ] **Step 6: Add scenario — essential/identifier_rename**

`before.ts`:
```typescript
const oldName = 1;
console.log(oldName);
```

`after.ts`:
```typescript
const newName = 1;
console.log(newName);
```

`expected.ts` — same as `after.ts` (rename is essential everywhere it appears).

- [ ] **Step 7: Add scenario — mixed/quote_flip_with_rename**

`before.ts`:
```typescript
const greeting = 'hello';
const farewell = 'goodbye';
```

`after.ts`:
```typescript
const greeting = "hello";
const parting = "goodbye";
```

`expected.ts` — keeps single quotes, reflects rename to `parting`:
```typescript
const greeting = 'hello';
const parting = 'goodbye';
```

- [ ] **Step 8: Add scenario — error/parse_error**

`before.ts`:
```typescript
const x = 1;
```

`after.ts`:
```typescript
const = ;
```

`error.txt`:
```
PARSE_FAILED
```

- [ ] **Step 9: Run snapshot tests**

Run: `cargo nextest-soll run -p soll-strip --test snapshot`
Expected: PASS — six scenarios run cleanly.

If a scenario fails, the harness prints the expected vs actual byte content. Iterate on the canonicalisation rules in `crates/strip/src/canonical.rs` until all pass.

- [ ] **Step 10: Commit**

```bash
cargo fmt
git add crates/strip/tests/snapshot.rs crates/strip/tests/snapshot/
git commit -m "test(strip): snapshot harness + formatter/comment/essential/mixed/error scenarios"
```

---

### Task 11: Generic-ize `CliResponse` to support strip-specific timing

The existing `CliResponse<T>` hard-codes the import-graph `Timing` struct. The strip subcommand needs a smaller `StripTiming` (`{ totalMs, parseMs, diffMs, emitMs }`). The simplest non-invasive change is to add a parallel envelope that mirrors `CliResponse<T>::print` for strip.

**Files:**
- Modify: `crates/cli/src/output.rs`

- [ ] **Step 1: Write failing test**

Create `crates/cli/tests/strip_envelope_tests.rs`:

```rust
//! Tests for the strip-specific JSON envelope.

use soll_cli::output::{StripCliResponse, StripData, StripTiming};

#[test]
fn strip_envelope_serialises_to_expected_shape() {
    let resp = StripCliResponse::ok(
        StripData {
            path: "src/foo.ts".into(),
            stripped: "const x = 1;\n".into(),
            essential_bytes: 0,
            total_bytes: 13,
        },
        StripTiming { total_ms: 12, parse_ms: 8, diff_ms: 3, emit_ms: 1 },
    );
    let s = serde_json::to_value(&resp).unwrap();
    assert_eq!(s["ok"], true);
    assert_eq!(s["data"]["path"], "src/foo.ts");
    assert_eq!(s["data"]["essentialBytes"], 0);
    assert_eq!(s["data"]["totalBytes"], 13);
    assert_eq!(s["timing"]["totalMs"], 12);
    assert_eq!(s["timing"]["parseMs"], 8);
}
```

- [ ] **Step 2: Run test to verify failure**

Run: `cargo nextest-soll run -p soll-cli --test strip_envelope_tests`
Expected: FAIL — types do not exist.

- [ ] **Step 3: Add `StripCliResponse`, `StripData`, `StripTiming` to `output.rs`**

Append to `crates/cli/src/output.rs`:

```rust
/// Per-invocation timing for the `soll strip` subcommand.
///
/// Smaller than the import-graph [`Timing`] struct because strip operates on
/// a single file pair and has no graph or store stages.
#[derive(Debug, Serialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
pub struct StripTiming {
    /// Wall-clock time for the entire `strip` invocation in milliseconds.
    pub total_ms: u64,
    /// Time spent parsing both before and after sources in milliseconds.
    pub parse_ms: u64,
    /// Time spent in canonicalise + pair-walk + LCS in milliseconds.
    pub diff_ms: u64,
    /// Time spent in byte-range emit in milliseconds.
    pub emit_ms: u64,
}

/// Output payload for the `soll strip` subcommand.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripData {
    /// The path that was stripped (root-relative).
    pub path: String,
    /// The stripped output, as a UTF-8 string.
    ///
    /// Non-UTF-8 inputs are rejected at parse time, so the output is always
    /// valid UTF-8 by construction.
    pub stripped: String,
    /// Sum of byte-range lengths emitted from the after file.
    pub essential_bytes: u64,
    /// Total length of the stripped output in bytes.
    pub total_bytes: u64,
}

/// JSON envelope returned by `soll strip`.
///
/// Parallel to [`CliResponse<T>`] but uses [`StripTiming`] in place of the
/// import-graph [`Timing`] struct.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StripCliResponse {
    pub ok: bool,
    pub data: Option<StripData>,
    pub errors: Vec<CliError>,
    pub timing: StripTiming,
}

impl StripCliResponse {
    /// Constructs a successful response.
    pub fn ok(data: StripData, timing: StripTiming) -> Self {
        Self { ok: true, data: Some(data), errors: Vec::new(), timing }
    }

    /// Constructs a hard-failure response.
    pub fn err(errors: Vec<CliError>) -> Self {
        Self {
            ok: false,
            data: None,
            errors,
            timing: StripTiming::default(),
        }
    }

    /// Serialises the envelope to JSON and prints it to stdout.
    pub fn print(&self) {
        let json =
            serde_json::to_string(self).expect("StripCliResponse serialisation must not fail");
        println!("{json}");
    }
}
```

- [ ] **Step 4: Run test**

Run: `cargo nextest-soll run -p soll-cli --test strip_envelope_tests`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
cargo fmt
git add crates/cli/src/output.rs crates/cli/tests/strip_envelope_tests.rs
git commit -m "feat(cli): add StripCliResponse envelope with StripTiming"
```

---

### Task 12: CLI `strip` subcommand

**Files:**
- Modify: `crates/cli/src/main.rs`
- Modify: `crates/cli/Cargo.toml` (add `soll-strip` dep)

- [ ] **Step 1: Add `soll-strip` dep to cli**

In `crates/cli/Cargo.toml`, add to `[dependencies]`:

```toml
soll-strip = { path = "../strip" }
```

- [ ] **Step 2: Write failing CLI test**

Create `crates/cli/tests/strip_cmd_tests.rs`:

```rust
//! Tests for the `soll strip` subcommand wiring (parsing only — the
//! end-to-end test that actually invokes the binary lives in
//! `crates/integration-tests/`).

use clap::Parser;

#[derive(clap::Parser, Debug)]
#[command(name = "soll", version)]
struct Cli {
    #[command(subcommand)]
    command: soll_cli::strip_cmd::TestableCommand,
}

#[test]
fn strip_subcommand_parses_path_and_flags() {
    // Re-export the strip args type so tests can exercise the parser without
    // depending on the binary's full Command enum.
    let cli = Cli::try_parse_from([
        "soll",
        "strip",
        "src/foo.ts",
        "--strip-comments",
        "--format",
        "json",
        "--base",
        "main",
    ])
    .expect("parse must succeed");
    let soll_cli::strip_cmd::TestableCommand::Strip(args) = cli.command;
    assert_eq!(args.path.to_str().unwrap(), "src/foo.ts");
    assert!(args.strip_comments);
    assert_eq!(args.format, "json");
    assert_eq!(args.base.as_deref(), Some("main"));
}
```

- [ ] **Step 3: Run test to verify failure**

Run: `cargo nextest-soll run -p soll-cli --test strip_cmd_tests`
Expected: FAIL — `soll_cli::strip_cmd` does not exist.

- [ ] **Step 4: Create `crates/cli/src/strip_cmd.rs`**

Create `crates/cli/src/strip_cmd.rs`:

```rust
//! The `soll strip` subcommand.
//!
//! Resolves the before-source from `--before` or `git show <base>:<path>`,
//! reads the after-source from disk, calls `soll-strip`, and prints either
//! raw bytes (`--format=raw`, default) or a JSON envelope (`--format=json`).

use std::path::PathBuf;
use std::process::{self, Command};
use std::time::Instant;

use clap::{Args, Subcommand};

use crate::output::{CliError, StripCliResponse, StripData, StripTiming};
use soll_strip::{strip, Language, ParseSide, StripError, StripOptions};

/// Args for the `strip` subcommand.
#[derive(Args, Debug)]
pub struct StripArgs {
    /// Path to the after-source file (working-tree mode). Also used to look up
    /// the before-source via `git show <base>:<path>` unless `--before` is set.
    pub path: PathBuf,

    /// Git ref whose version of `path` is used as the before-source. Default: HEAD.
    #[arg(long)]
    pub base: Option<String>,

    /// Explicit before-source file path. Overrides `--base`.
    #[arg(long)]
    pub before: Option<PathBuf>,

    /// Strip comment-only changes (level-3 stripping). Default: off.
    #[arg(long)]
    pub strip_comments: bool,

    /// Output destination. Default: stdout.
    #[arg(long)]
    pub output: Option<PathBuf>,

    /// Output format: `raw` (default — file bytes) or `json` (envelope).
    #[arg(long, default_value = "raw")]
    pub format: String,
}

/// Test-only re-export so the parsing tests in `tests/strip_cmd_tests.rs` can
/// exercise `StripArgs` through clap.
#[derive(Subcommand, Debug)]
pub enum TestableCommand {
    Strip(StripArgs),
}

/// Runs the `strip` subcommand. Returns the process exit code.
pub fn run(args: StripArgs) -> i32 {
    let started = Instant::now();

    // Resolve before bytes. When git show fails (e.g. the file is new and
    // has no version at `<base>`), fall back to empty bytes per the spec's
    // "new file ⇒ emit after verbatim" rule. Hard errors only surface when
    // the user explicitly passed `--before` for an unreadable path.
    let before = match resolve_before(&args) {
        Ok(b) => b,
        Err(BeforeResolveError::ExplicitMissing(msg)) => {
            return print_error(&args, msg, "STRIP_BEFORE_RESOLVE_FAILED");
        }
        Err(BeforeResolveError::GitMiss) => Vec::new(),
    };

    // Read after bytes.
    let after = match std::fs::read(&args.path) {
        Ok(b) => b,
        Err(e) => {
            return print_error(
                &args,
                format!("failed to read {}: {}", args.path.display(), e),
                "STRIP_READ_FAILED",
            );
        }
    };

    let language = match detect_language(&args.path) {
        Some(l) => l,
        None => {
            return print_error(
                &args,
                format!(
                    "unsupported file extension for {}: only .ts/.tsx/.d.ts are supported in v1",
                    args.path.display()
                ),
                "STRIP_UNSUPPORTED_LANGUAGE",
            );
        }
    };

    let opts = StripOptions { language, strip_comments: args.strip_comments };

    let strip_start = Instant::now();
    let stage_result = strip(&before, &after, &opts);
    let strip_elapsed_ms = strip_start.elapsed().as_millis() as u64;

    // Approximate breakdown — soll-strip does not yet expose stage timings.
    // Each stage gets a third of total wall-clock time as a placeholder;
    // replace with real per-stage measurements when soll-strip exposes them.
    let parse_ms = strip_elapsed_ms / 3;
    let diff_ms = strip_elapsed_ms / 3;
    let emit_ms = strip_elapsed_ms.saturating_sub(parse_ms + diff_ms);

    let output = match stage_result {
        Ok(o) => o,
        Err(e) => return print_strip_error(&args, e),
    };

    let total_ms = started.elapsed().as_millis() as u64;

    write_output(
        &args,
        &output.bytes,
        output.essential_byte_count,
        output.total_byte_count,
        total_ms,
        parse_ms,
        diff_ms,
        emit_ms,
    )
}

/// Distinguishes "user gave a bad explicit path" (hard error) from "git has
/// no version of the file at `<base>`" (treated as new file → empty before).
enum BeforeResolveError {
    /// User passed `--before <path>` but the file could not be read.
    ExplicitMissing(String),
    /// `git show <base>:<path>` returned non-zero. The file is treated as new.
    GitMiss,
}

fn resolve_before(args: &StripArgs) -> Result<Vec<u8>, BeforeResolveError> {
    if let Some(p) = &args.before {
        return std::fs::read(p).map_err(|e| {
            BeforeResolveError::ExplicitMissing(format!("failed to read {}: {}", p.display(), e))
        });
    }
    let base = args.base.as_deref().unwrap_or("HEAD");
    git_show(base, &args.path).map_err(|_| BeforeResolveError::GitMiss)
}

fn git_show(base: &str, path: &std::path::Path) -> Result<Vec<u8>, String> {
    let path_str = path
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 path: {}", path.display()))?;
    let output = Command::new("git")
        .args(["show", &format!("{base}:{path_str}")])
        .output()
        .map_err(|e| format!("failed to run git: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("git show {base}:{path_str} failed: {stderr}"));
    }
    Ok(output.stdout)
}

fn detect_language(path: &std::path::Path) -> Option<Language> {
    match path.extension().and_then(|e| e.to_str()) {
        Some("ts") | Some("d.ts") | Some("mts") | Some("cts") => Some(Language::Typescript),
        Some("tsx") => Some(Language::Tsx),
        _ => None,
    }
}

fn write_output(
    args: &StripArgs,
    bytes: &[u8],
    essential_bytes: u64,
    total_bytes: u64,
    total_ms: u64,
    parse_ms: u64,
    diff_ms: u64,
    emit_ms: u64,
) -> i32 {
    if args.format == "json" {
        let resp = StripCliResponse::ok(
            StripData {
                path: args.path.to_string_lossy().into_owned(),
                stripped: String::from_utf8_lossy(bytes).into_owned(),
                essential_bytes,
                total_bytes,
            },
            StripTiming { total_ms, parse_ms, diff_ms, emit_ms },
        );
        resp.print();
        return 0;
    }
    if let Some(out_path) = &args.output {
        if let Err(e) = std::fs::write(out_path, bytes) {
            eprintln!("failed to write {}: {}", out_path.display(), e);
            return 1;
        }
        return 0;
    }
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    if handle.write_all(bytes).is_err() {
        return 1;
    }
    0
}

fn print_strip_error(args: &StripArgs, err: StripError) -> i32 {
    let (code, msg) = match err {
        StripError::ParseFailed { side, byte_offset } => (
            "STRIP_PARSE_FAILED",
            format!("tree-sitter parse failed on {side:?} side at byte {byte_offset}"),
        ),
        StripError::InvalidEncoding { side } => (
            "STRIP_INVALID_ENCODING",
            format!("{side:?} input is not valid UTF-8"),
        ),
    };
    print_error(args, msg, code)
}

fn print_error(args: &StripArgs, msg: String, code: &str) -> i32 {
    if args.format == "json" {
        let resp = StripCliResponse::err(vec![CliError {
            code: code.into(),
            message: msg,
            file: Some(args.path.to_string_lossy().into_owned()),
            line: None,
            column: None,
            help: None,
        }]);
        resp.print();
    } else {
        eprintln!("{code}: {msg}");
    }
    1
}
```

- [ ] **Step 5: Wire the module into `crates/cli/src/main.rs`**

In `crates/cli/src/main.rs`, around line 88-96 (the `Command` enum), add a `Strip` variant:

```rust
#[derive(Subcommand, Debug)]
enum Command {
    Affected(AffectedArgs),
    Inspect(InspectArgs),
    Check(CheckArgs),
    Config(ConfigArgs),
    Diagnose(DiagnoseArgs),
    /// Strip non-essential edits between a TS/TSX file and its prior version.
    Strip(soll_cli::strip_cmd::StripArgs),
}
```

In `main()` (around line 380), add the dispatch:

```rust
Command::Strip(args) => {
    let code = soll_cli::strip_cmd::run(args);
    process::exit(code);
}
```

In `crates/cli/src/lib.rs` (which already exists and re-exports `output`, `affected`, `diagnose`, etc.), add the new module after the existing `pub mod output;` line:

```rust
pub mod strip_cmd;
```

- [ ] **Step 6: Run parser test**

Run: `cargo nextest-soll run -p soll-cli --test strip_cmd_tests`
Expected: PASS — `strip_subcommand_parses_path_and_flags`.

- [ ] **Step 7: Hand-test the binary against a real file**

Run:
```bash
cd /Users/mario.nebl/Development/personal/soll/.claude/worktrees/lucky-humming-puffin
echo "const x = 'hi';" > /tmp/strip-demo.ts
git -C /tmp init -q strip-demo-repo
cd /tmp/strip-demo-repo && cp /tmp/strip-demo.ts file.ts && git add file.ts && git commit -q -m init
echo 'const x = "hi";' > file.ts
cargo run -q --manifest-path /Users/mario.nebl/Development/personal/soll/.claude/worktrees/lucky-humming-puffin/Cargo.toml --bin soll -- strip file.ts
```
Expected: stdout prints `const x = 'hi';` (the before-style with quotes preserved).

If this fails, inspect the error output and iterate on the CLI wiring. Common issues: `--manifest-path` quoting, git submodule init not run.

- [ ] **Step 8: Commit**

```bash
cargo fmt
git add crates/cli/Cargo.toml crates/cli/src/strip_cmd.rs crates/cli/src/main.rs crates/cli/src/lib.rs crates/cli/tests/strip_cmd_tests.rs
git commit -m "feat(cli): add soll strip subcommand"
```

---

### Task 13: End-to-end integration test

**Files:**
- Create: `crates/integration-tests/tests/strip_smoke.rs`

- [ ] **Step 1: Write the integration test**

Create `crates/integration-tests/tests/strip_smoke.rs`:

```rust
//! End-to-end integration test for `soll strip`. Sets up a temp git repo,
//! commits a TS file, modifies it, then runs the binary and asserts on stdout.

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn cargo_bin_soll() -> PathBuf {
    // CARGO_BIN_EXE_<name> is set by Cargo when running tests for crates that
    // have a binary target reachable from this test crate. Falls back to
    // `cargo run` if the env var is missing.
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_soll") {
        return PathBuf::from(p);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("target/debug/soll")
}

#[test]
fn strip_subcommand_returns_before_bytes_for_quote_only_change() {
    let tmp = tempdir();
    run(&tmp, &["git", "init", "-q"]);
    run(&tmp, &["git", "config", "user.email", "test@example.com"]);
    run(&tmp, &["git", "config", "user.name", "Test"]);

    fs::write(tmp.join("file.ts"), b"const x = 'hi';\n").unwrap();
    run(&tmp, &["git", "add", "file.ts"]);
    run(&tmp, &["git", "commit", "-q", "-m", "init"]);

    fs::write(tmp.join("file.ts"), b"const x = \"hi\";\n").unwrap();

    let bin = cargo_bin_soll();
    assert!(bin.exists(), "soll binary not found at {bin:?} — run `cargo build --bin soll` first");

    let output = Command::new(&bin)
        .args(["strip", "file.ts"])
        .current_dir(&tmp)
        .output()
        .expect("run soll strip");
    assert!(
        output.status.success(),
        "soll strip exited non-zero. stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.stdout,
        b"const x = 'hi';\n",
        "expected before-style quotes preserved; stdout was {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

fn run(dir: &std::path::Path, args: &[&str]) {
    let status = Command::new(args[0])
        .args(&args[1..])
        .current_dir(dir)
        .status()
        .unwrap_or_else(|e| panic!("failed to run {args:?}: {e}"));
    assert!(status.success(), "{args:?} failed in {dir:?}");
}

fn tempdir() -> PathBuf {
    let base = std::env::temp_dir().join(format!(
        "soll-strip-it-{}-{}",
        std::process::id(),
        nano_random()
    ));
    fs::create_dir_all(&base).unwrap();
    base
}

fn nano_random() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64
}
```

- [ ] **Step 2: Build the soll binary first**

Run: `cargo build --bin soll`
Expected: success.

- [ ] **Step 3: Run the integration test**

Run: `cargo nextest-soll run -p soll-integration-tests --test strip_smoke`
Expected: PASS.

- [ ] **Step 4: Commit**

```bash
cargo fmt
git add crates/integration-tests/tests/strip_smoke.rs
git commit -m "test(strip): end-to-end CLI integration via temp git repo"
```

---

### Task 14: Documentation updates

**Files:**
- Modify: `docs/codebase-context.md`
- Modify: `docs/test-strategy.md`
- Modify: `CLAUDE.md`

- [ ] **Step 1: Update `docs/context/crates.md`**

The detailed per-crate enumeration lives in `docs/context/crates.md`, not `docs/codebase-context.md`. Add a new section after the existing `### lockfile (`soll-lockfile`)` block (around line 125):

```markdown
### strip (`soll-strip`)

Strip non-essential edits (trivia, formatter noise, optionally comments) between two versions of a TS/TSX file. Deps: core, tree-sitter, tree-sitter-typescript. Backs the `soll strip` CLI subcommand.

| Type | Role |
|------|------|
| `strip()` | Top-level entry point — takes before/after bytes + options, returns the reconstructed file |
| `StripOptions` | Per-invocation options (language + strip-comments toggle) |
| `StripOutput` | Reconstructed bytes + essential/total byte counts |
| `Language` | Enum: `Typescript`, `Tsx`. Seam for future Rust / Kotlin / PHP support |
```

- [ ] **Step 2: Update `docs/test-strategy.md`**

The doc uses per-component sections (`### Parser`, `### Resolver`, etc.), each containing a scenario table. Add a new `### Strip` section after `### CLI` (around line 219), before `### napi Bindings`:

```markdown
### Strip

| # | Scenario | Expected |
|---|----------|----------|
| 1 | Quote-style flip only | Output equals before bytes |
| 2 | Trailing-comma additions only | Output equals before bytes |
| 3 | Comment-only added with `--strip-comments` | Output equals before bytes |
| 4 | Identifier rename | Essential range covers the renamed identifier; surrounding bytes match before |
| 5 | Mixed quote-flip + rename | Original quote style preserved; rename reflected |
| 6 | Parse error in either side | `STRIP_PARSE_FAILED` diagnostic, no output |
| 7 | Non-UTF-8 input | `STRIP_INVALID_ENCODING` diagnostic, no output |
| 8 | New file (no before-side) | Output equals after bytes verbatim |
| 9 | CLI raw format | Stripped bytes written to stdout, exit 0 |
| 10 | CLI JSON format | `{ ok, data: { stripped, essentialBytes, totalBytes }, errors, timing }` envelope |
| 11 | `--strip-comments` flag respected | Comment-only changes ignored when flag set |
```

Also update the CLI section's table to add the strip subcommand:

```markdown
| 12 | `soll strip` | Stripped file bytes (raw) or `{ ok, data, errors, timing }` (json) |
```

- [ ] **Step 3: Update `CLAUDE.md`**

In the architecture section that lists crates, add the strip line after `store/`:

```
  store/             # git-aware content-addressed cache
  strip/             # strip non-essential edits between TS/TSX file versions
```

Also update the "Code navigation with soll" table to add a row for strip:

```markdown
| Strip formatter noise | `cargo run --bin soll -- strip <file>` → bytes |
```

- [ ] **Step 4: Run verify to ensure docs are still valid**

Run: `cargo xtask verify`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add docs/codebase-context.md docs/test-strategy.md CLAUDE.md
git commit -m "docs(strip): mention strip crate and CLI subcommand in overview docs"
```

---

## Self-Review

After implementing all tasks, run the full verification pipeline:

```bash
cargo xtask verify
```

Expected: PASS — fmt clean, clippy clean, all tests pass.

Then sanity-check against the spec:

| Spec section | Implemented in |
|--------------|----------------|
| Goal | Tasks 1, 9 |
| Use cases (LLM, refactor classification, formatter cleanup) | Tasks 9, 12, 13 |
| Stripping levels 1+2 always-on | Task 4 |
| Stripping level 3 (--strip-comments) opt-in | Tasks 3, 5 |
| CLI shape | Task 12 |
| `raw` format | Task 12 (`write_output`) |
| `json` format with envelope | Tasks 11, 12 |
| Algorithm stages 1-5 | Tasks 2 (parse), 3-5 (canonical), 6 (LCS), 7 (pair-walk), 8 (emit), 9 (wiring) |
| Correctness — pure formatter ⇒ output equals before | Task 9 (`formatter_only_change_returns_before_bytes` test), Task 10 (`formatter_only/quotes` snapshot) |
| Correctness — pure essential ⇒ output equals after | Task 9 (`essential_change_emits_after_bytes_in_changed_region`), Task 10 (`essential/identifier_rename`) |
| Correctness — no partial output on parse error | Tasks 2, 9 |
| Failure modes — new file, pure formatter, parse error, rename, non-utf-8, CRLF, BOM | Tasks 2, 9, 10 (`error/parse_error`), spec deferrals for rename |
| Crate & module layout | Tasks 1-9 |
| Public API | Tasks 1, 9 |
| Language trait (extension seam) | Task 1 (`Language` enum); a full trait is deferred to v2 — v1 ships only the TS/TSX impl as separate match arms in `parse.rs` and `canonical.rs`. Update README to note this if a reader expects a trait. |
| CLI integration | Task 12 |
| Test strategy — unit, snapshot, integration | Tasks 3-9 (unit), 10 (snapshot), 13 (integration) |
| Property test (nice-to-have) | Out of plan — added as a follow-up if the snapshot scenarios prove insufficient |

**Open caveats from the plan that should be revisited post-implementation:**

1. **`Language` trait, not just enum.** The spec called for a `Language` trait so future Rust/Kotlin/PHP support can plug in. The plan ships an enum + match-arm dispatch in `parse.rs` and `canonical.rs` as the simplest first cut. Refactor to a trait when a second language is added — at that point the trait shape will be informed by the second language's needs.

2. **`StripCliResponse` vs generic `CliResponse<T, Tm>`.** The plan adds a parallel envelope rather than refactoring the existing generic. If a third subcommand needs a custom timing, refactor `CliResponse` to be generic in timing then.

3. **Stage timing is approximated in the CLI.** `soll-strip` does not yet expose per-stage timing. The CLI splits the total wall-clock evenly across `parseMs`, `diffMs`, `emitMs`. If granular timing matters, instrument `strip()` to return timing internally and thread it through.

These are noted as follow-ups, not gaps.

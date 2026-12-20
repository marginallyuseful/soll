import { afterEach, describe, expect, test } from "bun:test";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { ALLOWLIST, checkBrief, formatReport } from "../check-python-brief";

const SCRIPT = path.resolve(import.meta.dir, "..", "check-python-brief.ts");
const BRIEF_PATH = "docs/briefs/python-support.md";

const RIGHT_TEXT = [
  "The reason `UNRESOLVED_IMPORT` comes from `UnresolvedImport` in `crates/core/src/lib.rs:12`.",
  "The runner passes `--maxfail` to pytest.",
].join("\n");

const WRONG_TEXT = RIGHT_TEXT.replace("`UnresolvedImport`", "`UnresolvedImportt`");

const tempDirs: string[] = [];

function makeTree(files: Record<string, string>): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "check-python-brief-"));
  tempDirs.push(dir);
  for (const [rel, content] of Object.entries(files)) {
    const dest = path.join(dir, rel);
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.writeFileSync(dest, content);
  }
  return dir;
}

const CODE_FILES = {
  "crates/core/src/lib.rs": [
    "pub struct UnresolvedImport;",
    'pub const REASON: &str = "UNRESOLVED_IMPORT";',
    'pub const FLAG: &str = "--maxfail";',
  ].join("\n"),
};

afterEach(() => {
  for (const dir of tempDirs.splice(0)) fs.rmSync(dir, { recursive: true, force: true });
});

describe("checkBrief", () => {
  test("passes a text whose path, name and option exist", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief(RIGHT_TEXT, root);
    expect(report.misses).toEqual([]);
  });

  test("reports the one seeded wrong name with its line", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief(WRONG_TEXT, root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "UnresolvedImportt" }]);
  });

  test("reports a missing path and a missing option", () => {
    const root = makeTree(CODE_FILES);
    const text = "See `crates/core/src/gone.rs::Thing` and `--nosuchflag=1`.";
    const report = checkBrief(text, root);
    expect(report.misses).toEqual([
      { line: 1, kind: "path", name: "crates/core/src/gone.rs" },
      { line: 1, kind: "option", name: "--nosuchflag" },
    ]);
  });

  test("accepts a directory path with a trailing slash", () => {
    const root = makeTree(CODE_FILES);
    expect(checkBrief("The crate `crates/core/src/` has it.", root).misses).toEqual([]);
  });

  test("skips a path with a wildcard or a space", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief("Use `crates/*/src/lib.rs` and `crates/gone/a b`.", root);
    expect(report.counts.path.checked).toBe(0);
    expect(report.misses).toEqual([]);
  });

  test("skips an option with a wildcard", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief("The options `--mypy-*` and `--mypy*` match a family.", root);
    expect(report.counts.option.checked).toBe(0);
  });

  test("takes the first word of an option", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief("Run `--maxfail 3`.", root);
    expect(report.counts.option).toEqual({ checked: 1, found: 1, allowlisted: 0, missing: 0 });
  });

  test("matches a name as a whole word only", () => {
    const root = makeTree({ "crates/core/src/lib.rs": "pub struct UnresolvedImportant;" });
    const report = checkBrief("The type `UnresolvedImport` is gone.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "UnresolvedImport" }]);
  });

  test("finds a name in a toml file", () => {
    const root = makeTree({ "crates/core/Cargo.toml": "[features]\nPYTHON_SUPPORT = []\n" });
    expect(checkBrief("The feature `PYTHON_SUPPORT` exists.", root).misses).toEqual([]);
  });

  test("ignores a name that only a markdown file under crates names", () => {
    const root = makeTree({ "crates/core/README.md": "UnresolvedImport" });
    const report = checkBrief("The type `UnresolvedImport` exists.", root);
    expect(report.misses).toHaveLength(1);
  });

  test("passes an allowlisted name that the code does not name", () => {
    const root = makeTree(CODE_FILES);
    const text = "Pytest reads `PYTEST_ADDOPTS` first.";
    expect(checkBrief(text, root, {}).misses).toHaveLength(1);
    const report = checkBrief(text, root, { PYTEST_ADDOPTS: "pytest" });
    expect(report.misses).toEqual([]);
    expect(report.counts["code-name"].allowlisted).toBe(1);
  });

  test("finds an UPPER_SNAKE name when its CamelCase form is a whole word in crates", () => {
    const root = makeTree({ "crates/core/src/error.rs": "pub enum ErrorCode { IoError }" });
    const report = checkBrief("The report gives `IO_ERROR`.", root);
    expect(report.misses).toEqual([]);
    expect(report.counts["code-name"]).toEqual({
      checked: 1,
      found: 1,
      allowlisted: 0,
      missing: 0,
    });
  });

  test("reports an UPPER_SNAKE name when its CamelCase form is only part of a word", () => {
    const root = makeTree({ "crates/core/src/error.rs": "pub enum ErrorCode { IoErrorKind }" });
    const report = checkBrief("The report gives `IO_ERROR`.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "IO_ERROR" }]);
  });

  test("does not read the CamelCase form of an UPPER_SNAKE name from a markdown file", () => {
    const root = makeTree({ "crates/core/README.md": "IoError" });
    expect(checkBrief("The report gives `IO_ERROR`.", root).misses).toHaveLength(1);
  });

  test("finds a code name that is a whole word in a ts file under scripts", () => {
    const root = makeTree({ "scripts/ground-truth.ts": "const GAP_MARKERS = ['a'];" });
    const report = checkBrief("The check uses `GAP_MARKERS` and `GroundTruth`.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "GroundTruth" }]);
    expect(report.counts["code-name"].found).toBe(1);
  });

  test("finds a CamelCase name that is a whole word in a ts file under scripts", () => {
    const root = makeTree({ "scripts/ground-truth.ts": "export interface GroundTruth {}" });
    expect(checkBrief("The type `GroundTruth` exists.", root).misses).toEqual([]);
  });

  test("ignores a name that a non-ts file under scripts names", () => {
    const root = makeTree({ "scripts/notes.md": "GAP_MARKERS", "scripts/run.sh": "GAP_MARKERS" });
    expect(checkBrief("The check uses `GAP_MARKERS`.", root).misses).toHaveLength(1);
  });

  test("ignores a name that only a test file under scripts names", () => {
    const root = makeTree({ "scripts/__tests__/a.test.ts": "const GAP_MARKERS = [];" });
    const report = checkBrief("The check uses `GAP_MARKERS`.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "GAP_MARKERS" }]);
  });

  test("ignores a name that only the checker script itself names", () => {
    const root = makeTree({ "scripts/check-python-brief.ts": "const PYTEST_ADDOPTS = 1;" });
    const text = "Pytest reads `PYTEST_ADDOPTS`.";
    expect(checkBrief(text, root, {}).misses).toHaveLength(1);
    expect(checkBrief(text, root).counts["code-name"].allowlisted).toBe(1);
  });

  test("passes the placeholder options of the brief through the default allowlist", () => {
    const root = makeTree(CODE_FILES);
    const text = "Use `--option=value` and `--out={p}`.";
    const report = checkBrief(text, root);
    expect(report.misses).toEqual([]);
    expect(report.counts.option).toEqual({ checked: 2, found: 0, allowlisted: 2, missing: 0 });
    expect(ALLOWLIST["--option"]).toBe("example");
    expect(ALLOWLIST["--out"]).toBe("example");
  });

  test("skips a span in a fenced block", () => {
    const root = makeTree(CODE_FILES);
    const text = [
      "```",
      "`UnresolvedImportt` and `crates/gone.rs`",
      "```",
      "After the fence.",
    ].join("\n");
    const report = checkBrief(text, root);
    expect(report.misses).toEqual([]);
    expect(report.counts["code-name"].checked).toBe(0);
  });

  test("checks a span after a fenced block ends", () => {
    const root = makeTree(CODE_FILES);
    const text = ["```", "x", "```", "Then `UnresolvedImportt` appears."].join("\n");
    expect(checkBrief(text, root).misses).toEqual([
      { line: 4, kind: "code-name", name: "UnresolvedImportt" },
    ]);
  });

  test("ignores spans that fit no class", () => {
    const root = makeTree(CODE_FILES);
    const text = "Words: `Popen`, `foo_bar`, `Url`, `HTTP_` and `x --flag`.";
    const report = checkBrief(text, root);
    expect(report.misses).toEqual([]);
    expect(report.counts["code-name"].checked).toBe(0);
    expect(report.counts.option.checked).toBe(0);
  });

  test("finds an annotation key that a rust file quotes", () => {
    const root = makeTree({
      "crates/core/src/annotations.rs": 'pub const KEY: &str = "python.directory_dependencies";',
    });
    const report = checkBrief("The annotation `python.directory_dependencies` has it.", root);
    expect(report.misses).toEqual([]);
    expect(report.counts["code-name"]).toEqual({
      checked: 1,
      found: 1,
      allowlisted: 0,
      missing: 0,
    });
  });

  test("reports an annotation key that the code spells differently", () => {
    const root = makeTree({
      "crates/core/src/annotations.rs": 'pub const KEY: &str = "python.directory_dependencies";',
    });
    const report = checkBrief("The annotation `python.directory_dependency` has it.", root);
    expect(report.misses).toEqual([
      { line: 1, kind: "code-name", name: "python.directory_dependency" },
    ]);
  });

  test("skips the name of a python source file", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief("The module `python.rs` and `python.py` hold it.", root);
    expect(report.counts["code-name"].checked).toBe(0);
  });

  test("ignores a name that only a rust comment names", () => {
    const root = makeTree({
      "crates/core/src/lib.rs": [
        "/// The type UnresolvedImport was renamed.",
        "    // UnresolvedImport",
        "/* UnresolvedImport",
        "   UnresolvedImport */",
        "pub struct Renamed;",
      ].join("\n"),
    });
    const report = checkBrief("The type `UnresolvedImport` exists.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "UnresolvedImport" }]);
  });

  test("keeps an option that only a rust comment names", () => {
    const root = makeTree({ "crates/cli/src/main.rs": "/// Pass --strict to fail on a report." });
    expect(checkBrief("The flag `--strict` fails.", root).misses).toEqual([]);
  });

  test("checks the head of a Type::member span", () => {
    const root = makeTree({ "crates/core/src/lib.rs": "pub struct Other;" });
    const text = "The call `NonLiteralSpecifier::located` reads it.";
    expect(checkBrief(text, root).misses).toEqual([
      { line: 1, kind: "code-name", name: "NonLiteralSpecifier" },
    ]);
    const present = makeTree({ "crates/core/src/lib.rs": "pub struct NonLiteralSpecifier;" });
    expect(checkBrief(text, present).misses).toEqual([]);
  });

  test("skips a Type::member span whose head is a single word", () => {
    const root = makeTree(CODE_FILES);
    const report = checkBrief("The call `Extractor::call` reads it.", root);
    expect(report.counts["code-name"].checked).toBe(0);
  });

  test("keeps a name after a glob in a doc comment", () => {
    const root = makeTree({
      "crates/plugin/src/manifest.rs": [
        "/// Decision D3 also names `requirements/*.txt`.",
        'pub const PYTHON_MANIFESTS: [&str; 1] = ["setup.py"];',
        "/// The tests cover paths such as `pkg/**/setup.py`.",
      ].join("\n"),
    });
    expect(checkBrief("The list `PYTHON_MANIFESTS` has them.", root).misses).toEqual([]);
  });

  test("ignores a name that only a trailing comment names", () => {
    const root = makeTree({ "crates/core/src/lib.rs": "pub fn renamed() {} // UnresolvedImport" });
    const report = checkBrief("The type `UnresolvedImport` exists.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "UnresolvedImport" }]);
  });

  test("keeps the code after a literal that looks like a comment", () => {
    const root = makeTree({
      "crates/core/src/lib.rs": [
        'pub const URL: &str = "https://example.invalid/a"; pub struct AfterUrl;',
        "pub const QUOTE: char = '\"'; pub struct AfterChar;",
        'pub const RAW: &str = r#"a " b // c"#; pub struct AfterRaw;',
        "pub fn pick<'a>(s: &'a str) -> &'a str { s } pub const T: &str = \"it's https://x\"; pub struct AfterLifetime; // Gone",
        "/* a /* b */ GoneNested */ pub struct AfterNested;",
        'pub const ESC: &str = "a \\" // b"; pub struct AfterEsc;',
        "pub const EMOJI: (char, char) = ('😀', '\"'); pub const T2: &str = \"a // x\"; pub struct AfterEmoji;",
      ].join("\n"),
    });
    const text =
      "Types `AfterUrl`, `AfterChar`, `AfterRaw`, `AfterLifetime`, `AfterNested`, `AfterEsc`, `AfterEmoji`, `GoneNested` and `GoneName`.";
    expect(checkBrief(text, root).misses).toEqual([
      { line: 1, kind: "code-name", name: "GoneNested" },
      { line: 1, kind: "code-name", name: "GoneName" },
    ]);
  });

  test("ignores an annotation key that only a rust comment names", () => {
    const root = makeTree({ "crates/core/src/lib.rs": '// "python.oversized"\npub struct Other;' });
    const report = checkBrief("The annotation `python.oversized` has it.", root);
    expect(report.misses).toEqual([{ line: 1, kind: "code-name", name: "python.oversized" }]);
  });

  test("counts checked, found, allowlisted and missing per class", () => {
    const root = makeTree(CODE_FILES);
    const text = [
      "`crates/core/src/lib.rs` `crates/core/src/gone.rs`",
      "`UnresolvedImport` `UnresolvedImportt` `PYTEST_ADDOPTS`",
      "`--maxfail` `--nosuchflag` `--rootdir`",
    ].join("\n");
    const report = checkBrief(text, root, { PYTEST_ADDOPTS: "pytest", "--rootdir": "pytest" });
    expect(report.counts).toEqual({
      path: { checked: 2, found: 1, allowlisted: 0, missing: 1 },
      "code-name": { checked: 3, found: 1, allowlisted: 1, missing: 1 },
      option: { checked: 3, found: 1, allowlisted: 1, missing: 1 },
    });
  });
});

describe("formatReport", () => {
  test("prints one line per miss and a last line with the counts", () => {
    const root = makeTree(CODE_FILES);
    const lines = formatReport(checkBrief(WRONG_TEXT, root));
    expect(lines[0]).toBe(`${BRIEF_PATH}:1: code-name UnresolvedImportt`);
    expect(lines).toHaveLength(2);
    expect(lines[1]).toBe(
      "path: checked=1 found=1 allowlisted=0 missing=0; " +
        "code-name: checked=2 found=1 allowlisted=0 missing=1; " +
        "option: checked=1 found=1 allowlisted=0 missing=0",
    );
  });
});

describe("command line", () => {
  function run(root: string) {
    return Bun.spawnSync(["bun", SCRIPT], { cwd: root, stdout: "pipe", stderr: "pipe" });
  }

  test("exits 0 when every name exists", () => {
    const root = makeTree({ ...CODE_FILES, [BRIEF_PATH]: RIGHT_TEXT });
    const result = run(root);
    expect(result.exitCode).toBe(0);
  });

  test("exits 1 and names the brief line after one rename in the crates tree", () => {
    const root = makeTree({ ...CODE_FILES, [BRIEF_PATH]: RIGHT_TEXT });
    const source = path.join(root, "crates/core/src/lib.rs");
    const renamed = fs
      .readFileSync(source, "utf8")
      .replaceAll("UNRESOLVED_IMPORT", "UNRESOLVED_IMPORTS")
      .replaceAll("UnresolvedImport", "UnresolvedImports");
    fs.writeFileSync(source, renamed);
    const result = run(root);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain(`${BRIEF_PATH}:1: code-name UNRESOLVED_IMPORT`);
  });

  test("exits 1 and names the brief line after the rename of the variant behind a wire name", () => {
    const root = makeTree({
      "crates/core/src/error.rs": "pub enum ErrorCode { IoError }",
      [BRIEF_PATH]: "Line one.\nThe report gives `IO_ERROR`.",
    });
    expect(run(root).exitCode).toBe(0);
    const source = path.join(root, "crates/core/src/error.rs");
    fs.writeFileSync(source, fs.readFileSync(source, "utf8").replaceAll("IoError", "DiskError"));
    const result = run(root);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain(`${BRIEF_PATH}:2: code-name IO_ERROR`);
  });

  test("exits 1 on the seeded wrong name", () => {
    const root = makeTree({ ...CODE_FILES, [BRIEF_PATH]: WRONG_TEXT });
    const result = run(root);
    expect(result.exitCode).toBe(1);
    expect(result.stdout.toString()).toContain("code-name UnresolvedImportt");
  });
});

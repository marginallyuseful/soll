#!/usr/bin/env bun
/**
 * Checks that the names in docs/briefs/python-support.md exist in the code.
 * Run from the repository root: bun scripts/check-python-brief.ts
 */

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join, relative, sep } from "node:path";

export type SpanKind = "path" | "code-name" | "option";

export type NameOwner = "python" | "pytest" | "os" | "tool" | "example";

export interface Span {
  line: number;
  text: string;
}

export interface Miss {
  line: number;
  kind: SpanKind;
  name: string;
}

export interface KindCounts {
  checked: number;
  found: number;
  allowlisted: number;
  missing: number;
}

export interface Report {
  misses: Miss[];
  counts: Record<SpanKind, KindCounts>;
}

export interface CodeIndex {
  pathExists(relativePath: string): boolean;
  hasWord(name: string): boolean;
  hasScriptWord(name: string): boolean;
  hasOption(name: string): boolean;
}

const BRIEF_PATH = "docs/briefs/python-support.md";
const CRATES_DIR = "crates";
const SCRIPTS_DIR = "scripts";
const TEST_DIR_NAME = "__tests__";
const CHECKER_FILE = "check-python-brief.ts";
const SKIPPED_DIRS = new Set(["target", "node_modules", ".git"]);
const SPAN_KINDS: SpanKind[] = ["path", "code-name", "option"];

/**
 * Names of Python, pytest, tools, the OS and examples that the brief quotes.
 * A name here counts as found when no soll file names it.
 */
export const ALLOWLIST: Record<string, NameOwner> = {
  PYTEST_ADDOPTS: "pytest",
  "--collect-in-virtualenv": "pytest",
  "--confcutdir": "pytest",
  "--deselect": "pytest",
  "--doctest-glob": "pytest",
  "--doctest-modules": "pytest",
  "--flake8": "pytest",
  "--import-mode": "pytest",
  "--option": "example",
  "--maxfail": "pytest",
  "--mypy": "pytest",
  "--mypy-config-file": "pytest",
  "--out": "example",
  "--override-ini": "pytest",
  "--pyargs": "pytest",
  "--rootdir": "pytest",
  "--ruff": "pytest",
};

const CAMEL_CASE_NAME = /^(?:[A-Z][a-z0-9]+){2,}$/;
const UPPER_SNAKE_NAME = /^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+$/;
const ANNOTATION_KEY = /^python\.([a-z][a-z0-9_]*)$/;
const SOURCE_FILE_EXTENSIONS = new Set(["rs", "py", "ts", "toml", "md", "json"]);
const OPTION_SPAN = /^--[A-Za-z]/;
const FENCE_MARKER = /^\s*(```|~~~)/;
const INLINE_SPAN = /`([^`\n]+)`/g;
const IDENTIFIER = /[A-Za-z0-9_]+/g;
const OPTION_TOKEN = /--[A-Za-z][A-Za-z0-9-]*/g;
const ANNOTATION_KEY_TOKEN = /python\.[a-z][a-z0-9_]*/g;
const MEMBER_PATH_HEAD = /^([A-Za-z][A-Za-z0-9_]*)::/;
const RUST_RAW_STRING_START = /b?r(#*)"/y;

/** Returns each inline code span of the text, with its line number, outside fenced blocks. */
export function extractSpans(text: string): Span[] {
  const spans: Span[] = [];
  let inFence = false;
  text.split("\n").forEach((lineText, index) => {
    if (FENCE_MARKER.test(lineText)) {
      inFence = !inFence;
      return;
    }
    if (inFence) return;
    for (const match of lineText.matchAll(INLINE_SPAN)) {
      spans.push({ line: index + 1, text: match[1] });
    }
  });
  return spans;
}

function pathOfSpan(span: string): string | undefined {
  if (!span.startsWith("crates/") || /[\s*]/.test(span)) return undefined;
  return span.replace(/::.*$/, "").replace(/:\d+(?:-\d+)?$/, "");
}

function optionOfSpan(span: string): string | undefined {
  if (!OPTION_SPAN.test(span)) return undefined;
  const option = span.split(/\s/)[0].replace(/=.*$/, "");
  return option.includes("*") ? undefined : option;
}

function annotationKeyOfSpan(span: string): string | undefined {
  const match = ANNOTATION_KEY.exec(span);
  return match !== null && !SOURCE_FILE_EXTENSIONS.has(match[1]) ? span : undefined;
}

function isCodeName(name: string): boolean {
  return CAMEL_CASE_NAME.test(name) || UPPER_SNAKE_NAME.test(name);
}

function codeNameOfSpan(span: string): string | undefined {
  const head = MEMBER_PATH_HEAD.exec(span)?.[1];
  if (head !== undefined) return isCodeName(head) ? head : undefined;
  return isCodeName(span) ? span : annotationKeyOfSpan(span);
}

function endOfQuoted(source: string, start: number): number {
  let index = start + 1;
  while (index < source.length) {
    if (source[index] === "\\") index += 2;
    else if (source[index] === '"') return index + 1;
    else index += 1;
  }
  return source.length;
}

function endOfRawString(source: string, start: number, hashes: string): number {
  const closing = '"' + hashes;
  const found = source.indexOf(closing, start);
  return found === -1 ? source.length : found + closing.length;
}

function endOfCharLiteral(source: string, start: number): number | undefined {
  if (source[start + 1] === "\\") {
    const found = source.indexOf("'", start + 3);
    return found === -1 ? undefined : found + 1;
  }
  const width = (source.codePointAt(start + 1) ?? 0) > 0xffff ? 2 : 1;
  return source[start + 1 + width] === "'" ? start + 2 + width : undefined;
}

function endOfLiteral(source: string, start: number): number | undefined {
  if (source[start] === '"') return endOfQuoted(source, start);
  if (source[start] === "'") return endOfCharLiteral(source, start);
  RUST_RAW_STRING_START.lastIndex = start;
  const raw = RUST_RAW_STRING_START.exec(source);
  return raw === null ? undefined : endOfRawString(source, RUST_RAW_STRING_START.lastIndex, raw[1]);
}

function endOfBlockComment(source: string, start: number): number {
  let depth = 1;
  let index = start + 2;
  while (index < source.length && depth > 0) {
    const pair = source.slice(index, index + 2);
    if (pair === "/*") depth += 1;
    else if (pair === "*/") depth -= 1;
    index += pair === "/*" || pair === "*/" ? 2 : 1;
  }
  return index;
}

function endOfLineComment(source: string, start: number): number {
  const lineEnd = source.indexOf("\n", start);
  return lineEnd === -1 ? source.length : lineEnd;
}

function withoutRustComments(source: string): string {
  let result = "";
  let index = 0;
  while (index < source.length) {
    const pair = source.slice(index, index + 2);
    if (pair === "//") {
      index = endOfLineComment(source, index);
    } else if (pair === "/*") {
      index = endOfBlockComment(source, index);
      result += " ";
    } else {
      const end = endOfLiteral(source, index) ?? index + 1;
      result += source.slice(index, end);
      index = end;
    }
  }
  return result;
}

function* filesUnder(dir: string): Generator<string> {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIPPED_DIRS.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) yield* filesUnder(full);
    else if (entry.isFile()) yield full;
  }
}

function* filesOfDir(root: string, dirName: string): Generator<string> {
  const dir = join(root, dirName);
  if (existsSync(dir)) yield* filesUnder(dir);
}

function isScriptSource(pathInScripts: string): boolean {
  const parts = pathInScripts.split(sep);
  return (
    pathInScripts.endsWith(".ts") && !parts.includes(TEST_DIR_NAME) && parts.at(-1) !== CHECKER_FILE
  );
}

function wordsOf(content: string): string[] {
  return content.match(IDENTIFIER) ?? [];
}

/** Reads crates/ and scripts/ once and answers the lookups from sets of tokens. */
export function indexCode(root: string): CodeIndex {
  const words = new Set<string>();
  const scriptWords = new Set<string>();
  const options = new Set<string>();
  for (const file of filesOfDir(root, CRATES_DIR)) {
    const content = readFileSync(file, "utf8");
    for (const option of content.match(OPTION_TOKEN) ?? []) options.add(option);
    if (!file.endsWith(".rs") && !file.endsWith(".toml")) continue;
    const code = file.endsWith(".rs") ? withoutRustComments(content) : content;
    for (const word of wordsOf(code)) words.add(word);
    for (const key of code.match(ANNOTATION_KEY_TOKEN) ?? []) words.add(key);
  }
  for (const file of filesOfDir(root, SCRIPTS_DIR)) {
    if (!isScriptSource(relative(join(root, SCRIPTS_DIR), file))) continue;
    for (const word of wordsOf(readFileSync(file, "utf8"))) scriptWords.add(word);
  }
  return {
    pathExists: (relativePath) => existsSync(join(root, relativePath)),
    hasWord: (name) => words.has(name),
    hasScriptWord: (name) => scriptWords.has(name),
    hasOption: (name) => options.has(name),
  };
}

function camelCaseOfWireName(name: string): string {
  return name
    .split("_")
    .map((word) => word[0] + word.slice(1).toLowerCase())
    .join("");
}

function hasCodeName(index: CodeIndex, name: string): boolean {
  if (index.hasWord(name) || index.hasScriptWord(name)) return true;
  return UPPER_SNAKE_NAME.test(name) && index.hasWord(camelCaseOfWireName(name));
}

function emptyCounts(): Record<SpanKind, KindCounts> {
  const counts = {} as Record<SpanKind, KindCounts>;
  for (const kind of SPAN_KINDS)
    counts[kind] = { checked: 0, found: 0, allowlisted: 0, missing: 0 };
  return counts;
}

function classify(span: string): { kind: SpanKind; name: string } | undefined {
  const path = pathOfSpan(span);
  if (path !== undefined) return { kind: "path", name: path };
  const option = optionOfSpan(span);
  if (option !== undefined) return { kind: "option", name: option };
  const codeName = codeNameOfSpan(span);
  if (codeName !== undefined) return { kind: "code-name", name: codeName };
  return undefined;
}

function existsInCode(index: CodeIndex, kind: SpanKind, name: string): boolean {
  if (kind === "path") return index.pathExists(name);
  if (kind === "option") return index.hasOption(name);
  return hasCodeName(index, name);
}

/** Checks the quoted paths, code names, annotation keys and options against crates/ and scripts/ under root. */
export function checkBrief(
  text: string,
  root: string,
  allowlist: Record<string, NameOwner> = ALLOWLIST,
): Report {
  const index = indexCode(root);
  const counts = emptyCounts();
  const misses: Miss[] = [];
  for (const span of extractSpans(text)) {
    const target = classify(span.text);
    if (target === undefined) continue;
    const kindCounts = counts[target.kind];
    kindCounts.checked += 1;
    if (existsInCode(index, target.kind, target.name)) kindCounts.found += 1;
    else if (Object.hasOwn(allowlist, target.name)) kindCounts.allowlisted += 1;
    else {
      kindCounts.missing += 1;
      misses.push({ line: span.line, kind: target.kind, name: target.name });
    }
  }
  return { misses, counts };
}

/** Prints one line per miss, then one line with the counts of each kind. */
export function formatReport(report: Report): string[] {
  const missLines = report.misses.map(
    (miss) => `${BRIEF_PATH}:${miss.line}: ${miss.kind} ${miss.name}`,
  );
  const countsLine = SPAN_KINDS.map((kind) => {
    const c = report.counts[kind];
    return `${kind}: checked=${c.checked} found=${c.found} allowlisted=${c.allowlisted} missing=${c.missing}`;
  }).join("; ");
  return [...missLines, countsLine];
}

function main(): number {
  if (!existsSync(BRIEF_PATH)) {
    console.error(`brief not found: ${BRIEF_PATH}`);
    return 2;
  }
  const report = checkBrief(readFileSync(BRIEF_PATH, "utf8"), ".");
  for (const line of formatReport(report)) console.log(line);
  return report.misses.length === 0 ? 0 : 1;
}

if (import.meta.main) process.exit(main());

#!/usr/bin/env bun
/**
 * Checks that the names in docs/briefs/python-support.md exist in the code.
 * Review sweeps kept finding renamed reasons and moved files in the text.
 * Run from the repository root: bun scripts/check-python-brief.ts
 */

import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";

export type SpanKind = "path" | "code-name" | "option";

export type NameOwner = "python" | "pytest" | "os" | "tool";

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
  hasOption(name: string): boolean;
}

const BRIEF_PATH = "docs/briefs/python-support.md";
const CRATES_DIR = "crates";
const SKIPPED_DIRS = new Set(["target", "node_modules", ".git"]);
const SPAN_KINDS: SpanKind[] = ["path", "code-name", "option"];

/**
 * Names of Python, pytest, tools and the OS that the brief quotes.
 * Add a name only after a search of crates/ shows that no soll file names it.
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
  "--maxfail": "pytest",
  "--mypy": "pytest",
  "--mypy-config-file": "pytest",
  "--override-ini": "pytest",
  "--pyargs": "pytest",
  "--rootdir": "pytest",
  "--ruff": "pytest",
};

const CAMEL_CASE_NAME = /^(?:[A-Z][a-z0-9]+){2,}$/;
const UPPER_SNAKE_NAME = /^[A-Z][A-Z0-9]*(?:_[A-Z0-9]+)+$/;
const OPTION_SPAN = /^--[A-Za-z]/;
const FENCE_MARKER = /^\s*(```|~~~)/;
const INLINE_SPAN = /`([^`\n]+)`/g;
const IDENTIFIER = /[A-Za-z0-9_]+/g;
const OPTION_TOKEN = /--[A-Za-z][A-Za-z0-9-]*/g;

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

function codeNameOfSpan(span: string): string | undefined {
  return CAMEL_CASE_NAME.test(span) || UPPER_SNAKE_NAME.test(span) ? span : undefined;
}

function* filesUnder(dir: string): Generator<string> {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (SKIPPED_DIRS.has(entry.name)) continue;
    const full = join(dir, entry.name);
    if (entry.isDirectory()) yield* filesUnder(full);
    else if (entry.isFile()) yield full;
  }
}

/** Reads crates/ once and answers the three lookups from sets of tokens. */
export function indexCrates(root: string): CodeIndex {
  const words = new Set<string>();
  const options = new Set<string>();
  const cratesDir = join(root, CRATES_DIR);
  if (existsSync(cratesDir)) {
    for (const file of filesUnder(cratesDir)) {
      const content = readFileSync(file, "utf8");
      for (const option of content.match(OPTION_TOKEN) ?? []) options.add(option);
      if (!file.endsWith(".rs") && !file.endsWith(".toml")) continue;
      for (const word of content.match(IDENTIFIER) ?? []) words.add(word);
    }
  }
  return {
    pathExists: (relativePath) => existsSync(join(root, relativePath)),
    hasWord: (name) => words.has(name),
    hasOption: (name) => options.has(name),
  };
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
  return index.hasWord(name);
}

/** Checks every quoted name of the text against the crates/ tree under root. */
export function checkBrief(
  text: string,
  root: string,
  allowlist: Record<string, NameOwner> = ALLOWLIST,
): Report {
  const index = indexCrates(root);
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

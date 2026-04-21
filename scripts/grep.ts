#!/usr/bin/env bun
/**
 * Recursive content search with regex support.
 *
 * Usage:
 *   bun scripts/grep.ts <pattern> [glob] [root]
 *
 * Arguments:
 *   pattern  — regex to match against file contents
 *   glob     — file glob filter (default: "**\/*")
 *   root     — search root (default: cwd)
 *
 * Options:
 *   -i          — case-insensitive matching
 *   -l          — print only file paths (like grep -l)
 *   -c          — print match counts per file (like grep -c)
 *   -n          — show line numbers (default when printing content)
 *   -C N        — context lines around each match
 *   -A N        — lines after each match
 *   -B N        — lines before each match
 *   --limit N   — max output entries (default: 50, 0 = unlimited)
 *                 In -l mode: max files. In content mode: max matching files.
 *
 * Examples:
 *   bun scripts/grep.ts "fn main" "**\/*.rs"
 *   bun scripts/grep.ts -i "todo" "**\/*.ts" packages/
 *   bun scripts/grep.ts -l "use serde" "**\/*.rs"
 *   bun scripts/grep.ts -C 2 "impl Display" "**\/*.rs"
 *
 * Always ends with a summary on stderr.
 */

import { parseArgs } from "util";

const { values, positionals } = parseArgs({
	args: process.argv.slice(2),
	options: {
		i: { type: "boolean", default: false },
		l: { type: "boolean", default: false },
		c: { type: "boolean", default: false },
		n: { type: "boolean", default: true },
		C: { type: "string" },
		A: { type: "string" },
		B: { type: "string" },
		limit: { type: "string" },
	},
	allowPositionals: true,
	strict: true,
});

const [pattern, fileGlob, root] = positionals;

if (!pattern) {
	console.error(
		"Usage: bun scripts/grep.ts <pattern> [glob] [root]\n  -i case-insensitive  -l files only  -c counts  -C N context  --limit N cap",
	);
	process.exit(1);
}

const flags = values.i ? "gi" : "g";
const base = root ?? ".";
const globPattern = fileGlob ?? "**/*";
const contextAfter = Number(values.A ?? values.C ?? 0);
const contextBefore = Number(values.B ?? values.C ?? 0);
const limit = Number(values.limit ?? 50);

const glob = new Bun.Glob(globPattern);

let totalFiles = 0;
let totalMatches = 0;
let printedFiles = 0;

for await (const path of glob.scan({ cwd: base, dot: false })) {
	const fullPath = base === "." ? path : `${base}/${path}`;

	let text: string;
	try {
		text = await Bun.file(fullPath).text();
	} catch {
		continue;
	}

	// Skip binary files (heuristic: null bytes in first 512 chars).
	if (text.slice(0, 512).includes("\0")) continue;

	const lines = text.split("\n");
	const re = new RegExp(pattern, flags);
	const matchingLineNos: number[] = [];

	for (let i = 0; i < lines.length; i++) {
		if (re.test(lines[i])) {
			matchingLineNos.push(i);
		}
		re.lastIndex = 0;
	}

	if (matchingLineNos.length === 0) continue;

	totalFiles++;
	totalMatches += matchingLineNos.length;

	const withinLimit = limit === 0 || printedFiles < limit;

	if (values.l) {
		if (withinLimit) {
			console.log(fullPath);
			printedFiles++;
		}
		continue;
	}

	if (values.c) {
		if (withinLimit) {
			console.log(`${fullPath}:${matchingLineNos.length}`);
			printedFiles++;
		}
		continue;
	}

	// Content mode — print matching lines with optional context.
	if (withinLimit) {
		const printed = new Set<number>();
		for (const lineNo of matchingLineNos) {
			const from = Math.max(0, lineNo - contextBefore);
			const to = Math.min(lines.length - 1, lineNo + contextAfter);

			if (printed.size > 0 && !printed.has(from - 1)) {
				console.log("--");
			}

			for (let j = from; j <= to; j++) {
				if (printed.has(j)) continue;
				printed.add(j);
				const prefix = values.n ? `${fullPath}:${j + 1}:` : `${fullPath}:`;
				console.log(`${prefix}${lines[j]}`);
			}
		}
		printedFiles++;
	}
}

console.error(
	`[${printedFiles}/${totalFiles}] files, ${totalMatches} matches${totalFiles > printedFiles ? ` (${totalFiles - printedFiles} files omitted, use --limit 0 for all)` : ""}`,
);

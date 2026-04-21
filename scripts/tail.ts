#!/usr/bin/env bun
/**
 * Print the last N lines of a file, or a range starting at an offset.
 *
 * Usage:
 *   bun scripts/tail.ts <file> [n]
 *
 * Arguments:
 *   file — path to the file
 *   n    — number of lines to print (default: 50)
 *
 * Options:
 *   -n, --lines N   — number of lines (alternative to positional)
 *   --offset N      — start from line N (1-based), print up to --lines lines
 *   --limit N       — alias for --lines when used with --offset
 *
 * Line numbers are always shown. A summary footer shows
 * "[range] of [total] lines" so you know your position in the file.
 *
 * Examples:
 *   bun scripts/tail.ts crates/core/src/lib.rs
 *   bun scripts/tail.ts -n 30 Cargo.toml
 *   bun scripts/tail.ts --offset 100 crates/cli/src/main.rs
 *   bun scripts/tail.ts --offset 100 --limit 20 crates/cli/src/main.rs
 */

import { parseArgs } from "util";

const { values, positionals } = parseArgs({
	args: process.argv.slice(2),
	options: {
		lines: { type: "string", short: "n" },
		offset: { type: "string" },
		limit: { type: "string" },
	},
	allowPositionals: true,
	strict: true,
});

const filePath = positionals[0];
const count = Number(values.lines ?? values.limit ?? positionals[1] ?? 50);

if (!filePath) {
	console.error("Usage: bun scripts/tail.ts <file> [n]");
	process.exit(1);
}

let text: string;
try {
	text = await Bun.file(filePath).text();
} catch {
	console.error(`Cannot read file: ${filePath}`);
	process.exit(1);
}

const allLines = text.split("\n");

let startLine: number;
let lines: string[];

if (values.offset) {
	startLine = Number(values.offset) - 1;
	lines = allLines.slice(startLine, startLine + count);
} else {
	startLine = Math.max(0, allLines.length - count);
	lines = allLines.slice(startLine, startLine + count);
}

const endLine = startLine + lines.length;
const padWidth = String(endLine).length;

for (let i = 0; i < lines.length; i++) {
	const num = String(startLine + i + 1).padStart(padWidth);
	console.log(`${num}\t${lines[i]}`);
}

console.error(`[${startLine + 1}-${endLine}] of ${allLines.length} lines`);

#!/usr/bin/env bun
/**
 * Print the first N lines of a file (like head -n).
 *
 * Usage:
 *   bun scripts/head.ts <file> [n]
 *
 * Arguments:
 *   file — path to the file
 *   n    — number of lines to print (default: 50)
 *
 * Options:
 *   -n, --lines N  — number of lines (alternative to positional)
 *
 * Line numbers are always shown. A summary footer shows
 * "[shown/total] lines" so you know the file size at a glance.
 *
 * Examples:
 *   bun scripts/head.ts crates/core/src/lib.rs
 *   bun scripts/head.ts -n 30 Cargo.toml
 *   bun scripts/head.ts crates/cli/src/main.rs 100
 */

import { parseArgs } from "util";

const { values, positionals } = parseArgs({
	args: process.argv.slice(2),
	options: {
		lines: { type: "string", short: "n" },
	},
	allowPositionals: true,
	strict: true,
});

const filePath = positionals[0];
const count = Number(values.lines ?? positionals[1] ?? 50);

if (!filePath) {
	console.error("Usage: bun scripts/head.ts <file> [n]");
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
const lines = allLines.slice(0, count);
const padWidth = String(Math.min(count, allLines.length)).length;

for (let i = 0; i < lines.length; i++) {
	const num = String(i + 1).padStart(padWidth);
	console.log(`${num}\t${lines[i]}`);
}

console.error(`[${lines.length}/${allLines.length}] lines`);

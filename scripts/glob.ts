#!/usr/bin/env bun
/**
 * Fast file pattern matching using Bun's Glob API.
 *
 * Usage:
 *   bun scripts/glob.ts <pattern> [root]
 *
 * Options:
 *   --limit N  — max results to print (default: 50, 0 = unlimited)
 *
 * Examples:
 *   bun scripts/glob.ts "**\/*.ts"
 *   bun scripts/glob.ts "crates/**\/*.rs" .
 *   bun scripts/glob.ts --limit 10 "src/**\/*.{ts,tsx}" packages/ui
 *
 * Prints one matching path per line, relative to root (default: cwd).
 * Always ends with a summary: "[shown/total] matches".
 */

import { parseArgs } from "util";

const { values, positionals } = parseArgs({
	args: process.argv.slice(2),
	options: {
		limit: { type: "string" },
	},
	allowPositionals: true,
	strict: true,
});

const [pattern, root] = positionals;
const limit = Number(values.limit ?? 50);

if (!pattern) {
	console.error("Usage: bun scripts/glob.ts <pattern> [root]");
	process.exit(1);
}

const glob = new Bun.Glob(pattern);
const base = root ?? ".";

let total = 0;
let printed = 0;

for await (const path of glob.scan({ cwd: base, dot: false })) {
	total++;
	if (limit === 0 || printed < limit) {
		console.log(path);
		printed++;
	}
}

console.error(`[${printed}/${total}] matches${total > printed ? ` (${total - printed} omitted, use --limit 0 for all)` : ""}`);

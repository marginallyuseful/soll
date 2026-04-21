#!/usr/bin/env bun
/**
 * List directory contents with optional recursion.
 *
 * Usage:
 *   bun scripts/ls.ts [path] [options]
 *
 * Options:
 *   -r, --recursive   — list recursively
 *   -d, --dirs-only   — show only directories
 *   -f, --files-only  — show only files
 *   --depth N         — max recursion depth (default: unlimited)
 *   --limit N         — max entries to print (default: 50, 0 = unlimited)
 *
 * Examples:
 *   bun scripts/ls.ts
 *   bun scripts/ls.ts crates/
 *   bun scripts/ls.ts -r --depth 2 packages/
 *   bun scripts/ls.ts -f crates/core/src/
 *
 * Always ends with a summary on stderr.
 */

import { parseArgs } from "util";
import { readdir } from "fs/promises";
import { join } from "path";

const { values, positionals } = parseArgs({
	args: process.argv.slice(2),
	options: {
		recursive: { type: "boolean", short: "r", default: false },
		"dirs-only": { type: "boolean", short: "d", default: false },
		"files-only": { type: "boolean", short: "f", default: false },
		depth: { type: "string" },
		limit: { type: "string" },
	},
	allowPositionals: true,
	strict: true,
});

const target = positionals[0] ?? ".";
const maxDepth = values.depth ? Number(values.depth) : Infinity;
const limit = Number(values.limit ?? 50);

let total = 0;
let printed = 0;

async function list(dir: string, depth: number): Promise<void> {
	let entries;
	try {
		entries = await readdir(dir, { withFileTypes: true });
	} catch {
		console.error(`Cannot read directory: ${dir}`);
		process.exit(1);
	}

	entries.sort((a, b) => a.name.localeCompare(b.name));

	for (const entry of entries) {
		const fullPath = join(dir, entry.name);
		const isDir = entry.isDirectory();

		if (values["dirs-only"] && !isDir) continue;
		if (values["files-only"] && isDir) continue;

		total++;
		if (limit === 0 || printed < limit) {
			console.log(isDir ? `${fullPath}/` : fullPath);
			printed++;
		}

		if (isDir && values.recursive && depth < maxDepth) {
			await list(fullPath, depth + 1);
		}
	}
}

await list(target, 0);

console.error(`[${printed}/${total}] entries${total > printed ? ` (${total - printed} omitted, use --limit 0 for all)` : ""}`);

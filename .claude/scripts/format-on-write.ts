/**
 * PostToolUse hook that formats files after Write/Edit/MultiEdit.
 *
 * Reads tool_input.file_path from stdin JSON and runs the appropriate
 * formatter (oxfmt for TS/JS/MDX, rustfmt for Rust).
 * Exits 0 always (advisory only — never blocks).
 */

const input = await Bun.stdin.text();
const json = JSON.parse(input);
const filePath: string | undefined = json.tool_input?.file_path;

if (!filePath) {
  process.exit(0);
}

const TS_EXTS = [".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs", ".mdx"];
const isTs = TS_EXTS.some((ext) => filePath.endsWith(ext));
const isRust = filePath.endsWith(".rs");

if (isTs) {
  Bun.spawnSync(["npx", "oxfmt", filePath], { stderr: "ignore", stdout: "ignore" });
} else if (isRust) {
  Bun.spawnSync(["rustfmt", filePath], { stderr: "ignore", stdout: "ignore" });
}

process.exit(0);

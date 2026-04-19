/**
 * PostToolUse hook that formats files after Write/Edit/MultiEdit.
 *
 * Reads tool_input.file_path from stdin JSON and runs the appropriate
 * formatter (oxfmt for TS/JS/MDX, rustfmt for Rust).
 * Propagates formatter exit code so failures block the tool.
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
  const result = Bun.spawnSync(["npx", "oxfmt", filePath]);
  process.exit(result.exitCode);
} else if (isRust) {
  const result = Bun.spawnSync(["rustfmt", filePath]);
  process.exit(result.exitCode);
}

process.exit(0);

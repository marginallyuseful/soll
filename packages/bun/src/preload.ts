/**
 * @soll/bun preload script — intercepts test file loading to skip non-affected tests.
 *
 * Hooks into Bun's test runner via `Bun.plugin` to replace non-affected test
 * entry points with empty modules. Affected files and non-test dependencies
 * are transpiled and passed through normally.
 *
 * Register in bunfig.toml:
 * ```toml
 * [test]
 * preload = ["@marginallyuseful/soll-bun/preload"]
 * ```
 *
 * When the preload cannot compute the affected set (e.g. outside a git repo,
 * native addon missing), it falls back silently and lets all tests run.
 */

import { plugin } from "bun";
import { Soll } from "-/crates/napi/src/index.ts";
import { execSync } from "child_process";
import * as path from "path";

try {
  const gitRoot = execSync("git rev-parse --show-toplevel", {
    encoding: "utf-8",
  }).trim();

  const changedFiles = execSync(
    "git diff --name-only HEAD 2>/dev/null || git diff --name-only --cached",
    { encoding: "utf-8", cwd: gitRoot }
  )
    .trim()
    .split("\n")
    .filter(Boolean);

  const scope = new Soll({ root: gitRoot, include: [] });

  // Compute affected files from the set of changed files.
  const result = scope.getAffectedFiles(changedFiles);
  const affectedPaths = new Set(
    result.affectedFiles.map((f: { path: string }) =>
      path.resolve(gitRoot, f.path)
    )
  );

  // Get the set of known test entry points from the graph.
  // Uses the getTestFiles() napi method added by BunConfigReducer wiring.
  const testFiles = new Set(
    scope.getTestFiles().map((f: string) => path.resolve(gitRoot, f))
  );

  const transpiler = new Bun.Transpiler({ loader: "tsx" });

  plugin({
    name: "@soll/bun",
    setup(build) {
      build.onLoad(
        {
          filter:
            /\.(test|spec|_test|_spec)\.(ts|tsx|js|jsx|mjs|cjs|mts|cts)$/,
        },
        async (args) => {
          // Only skip files that are known test entry points AND not affected.
          // Non-test dependencies that match the pattern are always passed through.
          if (testFiles.has(args.path) && !affectedPaths.has(args.path)) {
            return { contents: "export {}", loader: "js" as const };
          }
          // Affected test file or non-test dependency — pass through with transpilation.
          const contents = await Bun.file(args.path).text();
          return {
            contents: transpiler.transformSync(contents),
            loader: "js" as const,
          };
        }
      );
    },
  });
} catch (e) {
  // Graceful fallback: if anything fails (git not available, native addon missing,
  // etc.), let all tests run rather than breaking the test suite.
  console.warn("[soll] Failed to compute affected tests, running all:", e);
}

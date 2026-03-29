/**
 * Discovers source files from a project's tsconfig.json.
 *
 * Uses the TypeScript compiler API to parse tsconfig.json and resolve
 * include/exclude globs, ensuring the same file set that `tsc` would compile.
 */

import * as path from "path";
import * as ts from "typescript";

/**
 * Reads `tsconfig.json` in the given directory and returns the absolute paths
 * of all `.ts`/`.tsx` files matching its `include`/`exclude` configuration.
 *
 * Falls back to an empty array if tsconfig.json is missing or contains no
 * matching files.
 */
export function discoverSourceFiles(cwd: string): string[] {
  const configPath = path.join(cwd, "tsconfig.json");
  const configFile = ts.readConfigFile(configPath, ts.sys.readFile);

  if (configFile.error) {
    return [];
  }

  const parsed = ts.parseJsonConfigFileContent(
    configFile.config,
    ts.sys,
    cwd
  );

  return parsed.fileNames;
}

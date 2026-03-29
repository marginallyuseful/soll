/**
 * Discovers source files from a project's tsconfig.json.
 *
 * Uses the TypeScript compiler API to parse tsconfig.json and resolve
 * include/exclude globs, ensuring the same file set that `tsc` would compile.
 */
/**
 * Reads `tsconfig.json` in the given directory and returns the absolute paths
 * of all `.ts`/`.tsx` files matching its `include`/`exclude` configuration.
 *
 * Falls back to an empty array if tsconfig.json is missing or contains no
 * matching files.
 */
export declare function discoverSourceFiles(cwd: string): string[];
//# sourceMappingURL=discovery.d.ts.map
/**
 * @soll/turbopack — Turbopack integration for soll.
 *
 * Scans a Turbopack production build output and writes chunk→source
 * mappings to the soll bundler plugin store. The mappings are consumed
 * by the Playwright fixture via `enable: ["bundler"]` for browser test selection.
 */

import { readFileSync, readdirSync, existsSync } from "fs";
import { resolve } from "path";
import { Soll, getGitRoot } from "-/crates/napi/src/index.ts";
import type { SollInstance } from "-/crates/napi/src/index.ts";
import { scanBuildDir } from "-/packages/turbopack/src/scanner.ts";
import type { FileReader } from "-/packages/turbopack/src/scanner.ts";

export type { ChunkEntry } from "-/packages/turbopack/src/scanner.ts";
export { normalizeTurbopackSource } from "-/packages/turbopack/src/path-normalize.ts";
export { scanBuildDir } from "-/packages/turbopack/src/scanner.ts";

/** Options for scanning a Turbopack build. */
export interface ScanTurbopackOptions {
  /** Path to the `.next/` build output directory. */
  buildDir: string;
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/** Real filesystem adapter for the scanner. */
const osFileReader: FileReader = {
  readFile(path: string): string | null {
    try {
      return readFileSync(path, "utf8");
    } catch {
      return null;
    }
  },
  readDir(dir: string): Array<{ name: string; isDirectory: boolean }> {
    try {
      return readdirSync(dir, { withFileTypes: true }).map((entry) => ({
        name: entry.name,
        isDirectory: entry.isDirectory(),
      }));
    } catch {
      return [];
    }
  },
  exists(path: string): boolean {
    return existsSync(path);
  },
};

/**
 * Scans a Turbopack production build and writes chunk→source mappings
 * to the soll bundler plugin store.
 *
 * Walks `buildDir` for JS files with sourcemaps, extracts `sources[]` arrays,
 * normalizes paths by stripping `turbopack:///[project]/` prefixes, filters
 * framework/runtime/vendor entries, and commits via the plugin-scoped API.
 *
 * @example
 * ```ts
 * import { scanTurbopack } from "@marginallyuseful/soll-turbopack";
 * scanTurbopack({ buildDir: ".next" });
 * ```
 */
export function scanTurbopack(options: ScanTurbopackOptions): void {
  const absBuildDir = resolve(options.buildDir);
  const gitRoot = options.root ?? getGitRoot(absBuildDir);

  const soll: SollInstance = new Soll({
    root: gitRoot,
    include: [],
    enable: ["bundler"],
  });

  const entries = scanBuildDir(absBuildDir, gitRoot, osFileReader);

  if (entries.length === 0) {
    console.warn(
      "[soll-turbopack] no chunks with user sources found — is productionBrowserSourceMaps enabled?",
    );
    return;
  }

  for (const entry of entries) {
    soll.addNode(entry.chunkPath, {
      plugin: "bundler",
      annotations: { type: "chunk", contentHash: entry.contentHash },
    });

    for (const sourcePath of entry.sourceFiles) {
      soll.addEdge(entry.chunkPath, sourcePath, { plugin: "bundler" });
    }
  }

  soll.commit("bundler");

  console.log(`[soll-turbopack] committed ${entries.length} chunks to bundler plugin store`);
}

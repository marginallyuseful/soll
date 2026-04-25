/**
 * @soll/vite — Vite plugin for soll.
 *
 * Extracts chunk→source file mappings from Vite's module graph
 * and writes a bundler plugin snapshot for browser test selection.
 * The snapshot is consumed by the Playwright fixture via `enable("playwright")`.
 */

import type { Plugin, ResolvedConfig } from "vite";
import { Soll, getGitRoot } from "-/crates/napi/src/index.ts";
import type { SollInstance } from "-/crates/napi/src/index.ts";
import { toGitRelative } from "-/crates/napi/src/path-utils.ts";
import * as path from "path";
import * as crypto from "crypto";

/** Configuration for the soll Vite plugin. */
export interface SollViteConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Vite plugin for soll — extracts chunk→source mappings from the module graph
 * and commits them as bundler plugin data for browser test selection.
 *
 * @example
 * ```ts
 * import soll from "@marginallyuseful/soll-vite";
 * export default defineConfig({ plugins: [soll()] });
 * ```
 */
export default function soll(config: SollViteConfig = {}): Plugin {
  let gitRoot = "";
  let resolvedConfig: ResolvedConfig;
  let sollInstance: SollInstance | undefined;

  return {
    name: "soll",

    configResolved(cfg) {
      resolvedConfig = cfg;
      try {
        gitRoot = config.root ?? getGitRoot(cfg.root);
        sollInstance = new Soll({ root: gitRoot, include: [], enable: ["bundler"] });
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[soll] plugin disabled: ${msg}`);
      }
    },

    writeBundle(options, bundle) {
      if (!gitRoot || !sollInstance) return;

      const outDir = options.dir ?? resolvedConfig.build.outDir;
      const absOutDir = path.resolve(resolvedConfig.root, outDir);

      for (const [fileName, chunk] of Object.entries(bundle)) {
        if (chunk.type !== "chunk") continue;

        const absChunkPath = path.resolve(absOutDir, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) continue;

        // Content hash from chunk source (8 bytes, truncated SHA-256).
        const hash = crypto.createHash("sha256").update(chunk.code).digest();
        const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

        // Extract source files from the chunk's module list.
        // Vite module IDs in OutputChunk.modules are absolute paths.
        // node_modules paths are excluded — they correspond to external
        // dependencies tracked separately via soll's external edge system.
        const sourceFiles: string[] = [];
        for (const moduleId of Object.keys(chunk.modules)) {
          const rel = toGitRelative(moduleId, gitRoot);
          if (rel && !rel.includes("node_modules/")) {
            sourceFiles.push(rel);
          }
        }

        if (sourceFiles.length === 0) continue;

        sollInstance.addNode(chunkPath, {
          plugin: "bundler",
          annotations: { type: "chunk", contentHash },
        });

        for (const sourcePath of sourceFiles) {
          sollInstance.addEdge(chunkPath, sourcePath, { plugin: "bundler" });
        }
      }

      try {
        sollInstance.commit("bundler");
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[soll] failed to commit bundler data: ${msg}`);
      }
    },
  };
}

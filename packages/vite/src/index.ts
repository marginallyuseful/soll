/**
 * @soll/vite — Vite plugin for soll.
 *
 * Extracts chunk→source file mappings from Vite's module graph
 * and writes a chunk overlay for browser test selection. The overlay
 * is consumed by the Playwright fixture via `mergeChunkOverlay()`.
 */

import type { Plugin, ResolvedConfig } from "vite";
import { getGitRoot, writeChunkOverlay } from "-/crates/napi/src/index.ts";
import type { ChunkEntry } from "-/crates/napi/src/index.ts";
import { toGitRelative } from "./path-utils.ts";
import * as path from "path";
import * as crypto from "crypto";

/** Configuration for the soll Vite plugin. */
export interface SollViteConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Vite plugin for soll — extracts chunk→source mappings from the module graph
 * and writes a chunk overlay for browser test selection.
 *
 * @example
 * ```ts
 * import soll from "@marginallyuseful/soll-vite";
 * export default defineConfig({ plugins: [soll()] });
 * ```
 */
export default function soll(config: SollViteConfig = {}): Plugin {
  let gitRoot: string;
  let resolvedConfig: ResolvedConfig;

  return {
    name: "soll",

    configResolved(cfg) {
      resolvedConfig = cfg;
      try {
        gitRoot = config.root ?? getGitRoot(cfg.root);
      } catch {
        // Outside a git repo — plugin is a no-op.
        gitRoot = "";
      }
    },

    writeBundle(options, bundle) {
      if (!gitRoot) return;

      const outDir = options.dir ?? resolvedConfig.build.outDir;
      const absOutDir = path.resolve(resolvedConfig.root, outDir);
      const chunks: ChunkEntry[] = [];

      for (const [fileName, chunk] of Object.entries(bundle)) {
        if (chunk.type !== "chunk") continue;

        const absChunkPath = path.resolve(absOutDir, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) continue;

        // Content hash from chunk source (8 bytes).
        const hash = crypto.createHash("sha256").update(chunk.code).digest();
        const contentHash = Array.from(hash.subarray(0, 8));

        // Extract source files from the chunk's module list.
        // Vite module IDs in OutputChunk.modules are absolute paths.
        const sourceFiles: string[] = [];
        for (const moduleId of Object.keys(chunk.modules)) {
          const rel = toGitRelative(moduleId, gitRoot);
          if (rel && !rel.includes("node_modules/")) {
            sourceFiles.push(rel);
          }
        }

        if (sourceFiles.length > 0) {
          chunks.push({ chunkPath, contentHash, sourceFiles });
        }
      }

      if (chunks.length > 0) {
        const overlayPath = path.join(gitRoot, ".soll", "chunk-overlay");
        writeChunkOverlay(overlayPath, chunks);
      }
    },
  };
}

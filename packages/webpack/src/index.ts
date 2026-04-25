/**
 * @soll/webpack — Webpack 5 plugin for soll.
 *
 * Extracts chunk-to-source file mappings from webpack's compilation
 * module graph and writes a bundler plugin snapshot for browser test
 * selection. The snapshot is consumed by the Playwright fixture via
 * `enable("playwright")`.
 */

import { createHash } from "crypto";
import { Soll, getGitRoot } from "-/crates/napi/src/index.ts";
import { toGitRelative, stripQuery } from "./path-utils.ts";
import * as path from "path";

/** Configuration for the soll webpack plugin. */
export interface SollWebpackConfig {
  /** Git root override (auto-detected if omitted). */
  root?: string;
}

/**
 * Webpack 5 plugin for soll — extracts chunk-to-source mappings from the
 * compilation module graph and commits them as bundler plugin data for
 * browser test selection.
 *
 * @example
 * ```js
 * const SollWebpackPlugin = require("@marginallyuseful/soll-webpack");
 * module.exports = { plugins: [new SollWebpackPlugin()] };
 * ```
 */
export default class SollWebpackPlugin {
  private config: SollWebpackConfig;

  constructor(config: SollWebpackConfig = {}) {
    this.config = config;
  }

  apply(compiler: any): void {
    compiler.hooks.afterEmit.tapAsync("soll", (compilation: any, callback: () => void) => {
      try {
        this.processCompilation(compiler, compilation);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        console.warn(`[soll] plugin disabled: ${msg}`);
      }
      callback();
    });
  }

  private processCompilation(compiler: any, compilation: any): void {
    const outputPath: string = compilation.outputOptions.path ?? compiler.options.output?.path;
    if (!outputPath) return;

    const gitRoot = this.config.root ?? getGitRoot(outputPath);
    if (!gitRoot) return;

    // The plugin-scoped API (addNode/addEdge/commit) is defined on the
    // bundler-plugin feature branch. Typed as `any` here because this
    // package may be built before those NAPI methods land on main.
    const sollInstance: any = new Soll({
      root: gitRoot,
      include: [],
      enable: ["bundler"],
    } as any);

    for (const chunk of compilation.chunks) {
      for (const fileName of chunk.files) {
        if (!fileName.endsWith(".js")) continue;

        const asset = compilation.getAsset(fileName);
        if (!asset?.source) continue;

        const content: string =
          typeof asset.source.source === "function" ? asset.source.source() : String(asset.source);

        const absChunkPath = path.resolve(outputPath, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) continue;

        const hash = createHash("sha256").update(content).digest();
        const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

        const sourceFiles: string[] = [];
        const seen = new Set<string>();
        const modules: any[] = compilation.chunkGraph.getChunkModules(chunk);

        for (const mod of modules) {
          this.collectResources(mod, gitRoot, seen, sourceFiles);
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
    }

    sollInstance.commit("bundler");
  }

  /**
   * Extracts git-root-relative source file paths from a webpack module.
   *
   * Handles NormalModule (has `.resource`), ConcatenatedModule (has `.modules`
   * with inner modules), and skips ExternalModule/RawModule (no `.resource`).
   */
  private collectResources(
    mod: any,
    gitRoot: string,
    seen: Set<string>,
    sourceFiles: string[],
  ): void {
    // ConcatenatedModule: iterate inner modules
    if (mod.modules && typeof mod.modules[Symbol.iterator] === "function") {
      for (const innerMod of mod.modules) {
        this.collectResources(innerMod, gitRoot, seen, sourceFiles);
      }
      return;
    }

    // NormalModule: extract .resource
    if (!mod.resource) return;

    const cleaned = stripQuery(mod.resource);
    const rel = toGitRelative(cleaned, gitRoot);
    if (rel === null) return;
    if (rel.includes("node_modules/")) return;
    if (seen.has(rel)) return;

    seen.add(rel);
    sourceFiles.push(rel);
  }
}

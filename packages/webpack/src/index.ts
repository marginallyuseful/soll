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
import type { SollInstance } from "-/crates/napi/src/index.ts";
import { toGitRelative, stripQuery } from "-/crates/napi/src/path-utils.ts";
import type { Compiler, Compilation, Module, NormalModule, WebpackError } from "webpack";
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

  apply(compiler: Compiler): void {
    compiler.hooks.afterEmit.tapAsync("soll", (compilation: Compilation, callback: () => void) => {
      try {
        this.processCompilation(compiler, compilation);
      } catch (err) {
        const error = new Error(`[soll] ${err instanceof Error ? err.message : String(err)}`);
        compilation.errors.push(error as WebpackError);
      }
      callback();
    });
  }

  private processCompilation(compiler: Compiler, compilation: Compilation): void {
    const outputPath = compilation.outputOptions.path ?? compiler.options.output?.path;
    if (!outputPath) {
      throw new Error("[soll] no output path configured on compilation or compiler");
    }

    const gitRoot = this.config.root ?? getGitRoot(outputPath);
    if (!gitRoot) {
      throw new Error(`[soll] could not determine git root from ${outputPath}`);
    }

    const sollInstance: SollInstance = new Soll({
      root: gitRoot,
      include: [],
      enable: ["bundler"],
    });

    for (const chunk of compilation.chunks) {
      for (const fileName of chunk.files) {
        const asset = compilation.getAsset(fileName);
        if (!asset) continue;

        const content =
          typeof asset.source.source === "function"
            ? (asset.source.source() as string)
            : String(asset.source);

        const absChunkPath = path.resolve(outputPath, fileName);
        const chunkPath = toGitRelative(absChunkPath, gitRoot);
        if (!chunkPath) {
          throw new Error(`[soll] chunk ${absChunkPath} is outside git root ${gitRoot}`);
        }

        const hash = createHash("sha256").update(content).digest();
        const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

        const sourceFiles: string[] = [];
        const seen = new Set<string>();
        const modules: Iterable<Module> = compilation.chunkGraph.getChunkModules(chunk);

        for (const mod of modules) {
          this.collectResources(mod, gitRoot, seen, sourceFiles);
        }

        sollInstance.addNode(chunkPath, {
          plugin: "bundler",
          annotations: { type: "chunk", contentHash },
        });

        for (const sourcePath of sourceFiles) {
          sollInstance.addEdge(chunkPath, sourcePath, { plugin: "bundler" });
        }
      }
    }

    // Emit parent→child chunk edges for Module Federation.
    // The remote entry chunk (e.g., __remote/entry.js) is loaded by the browser,
    // and its child chunks contain the actual source modules. Without these edges,
    // a test that loads remoteEntry.js would not be connected to the source files
    // in the child chunks. The stats chunk relationships give us parent→children.
    const statsJson = compilation.getStats().toJson({
      chunks: true,
      chunkRelations: true,
      chunkModules: false,
      modules: false,
      assets: false,
    });

    const chunkIdToPath = new Map<number | string, string>();
    for (const chunk of statsJson.chunks ?? []) {
      const jsFile = chunk.files?.find((f) => f.endsWith(".js"));
      if (!jsFile) continue;
      const absPath = path.resolve(outputPath, jsFile);
      const relPath = toGitRelative(absPath, gitRoot);
      if (relPath) {
        chunkIdToPath.set(chunk.id!, relPath);
      }
    }

    for (const chunk of statsJson.chunks ?? []) {
      const parentPath = chunkIdToPath.get(chunk.id!);
      if (!parentPath) continue;

      for (const childId of chunk.children ?? []) {
        const childPath = chunkIdToPath.get(childId);
        if (childPath) {
          sollInstance.addEdge(parentPath, childPath, { plugin: "bundler" });
        }
      }
    }

    sollInstance.commit("bundler");
  }

  /**
   * Extracts git-root-relative source file paths from a webpack module.
   *
   * Handles NormalModule (has `.resource`), ConcatenatedModule (has inner
   * `.modules`), and skips ExternalModule/RawModule (no `.resource`).
   */
  private collectResources(
    mod: Module,
    gitRoot: string,
    seen: Set<string>,
    sourceFiles: string[],
  ): void {
    // ConcatenatedModule: iterate inner modules.
    // ConcatenatedModule is not exported from webpack's public types,
    // so we duck-type via the `modules` iterable property.
    const maybeConcat = mod as Module & { modules?: Iterable<Module> };
    if (maybeConcat.modules && typeof maybeConcat.modules[Symbol.iterator] === "function") {
      for (const innerMod of maybeConcat.modules) {
        this.collectResources(innerMod, gitRoot, seen, sourceFiles);
      }
      return;
    }

    // NormalModule: extract .resource
    const maybeNormal = mod as NormalModule;
    if (!maybeNormal.resource) return;

    const cleaned = stripQuery(maybeNormal.resource);
    const rel = toGitRelative(cleaned, gitRoot);
    if (rel === null) return;
    if (rel.includes("node_modules/")) return;
    if (seen.has(rel)) return;

    seen.add(rel);
    sourceFiles.push(rel);
  }
}

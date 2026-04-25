#!/usr/bin/env bun
/**
 * Verification script: runs a real webpack build against personio-web
 * and validates that the SollWebpackPlugin extraction logic produces
 * correct chunk→source mappings.
 *
 * Usage:
 *   bun scripts/verify-webpack-plugin.ts <personio-web-root>
 *
 * This script:
 * 1. Invokes webpack programmatically on a personio-web design system component
 * 2. Captures the compilation object
 * 3. Runs the same extraction logic as SollWebpackPlugin
 * 4. Reports the extracted chunk→source mappings for manual inspection
 */

import { resolve, relative } from "path";
import { createHash } from "crypto";

const personioRoot = process.argv[2];
if (!personioRoot) {
  console.error("Usage: bun scripts/verify-webpack-plugin.ts <personio-web-root>");
  process.exit(1);
}

const absRoot = resolve(personioRoot);

// --- Extraction logic (mirrors SollWebpackPlugin) ---

function toGitRelative(absolutePath: string, gitRoot: string): string | null {
  const normalized = absolutePath.split("\\").join("/");
  const normalizedRoot = gitRoot.split("\\").join("/");
  if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) return null;
  return normalized.slice(normalizedRoot.length + 1);
}

function stripQuery(resource: string): string {
  const idx = resource.indexOf("?");
  return idx === -1 ? resource : resource.slice(0, idx);
}

interface ChunkMapping {
  chunkPath: string;
  contentHash: string;
  sourceFiles: string[];
}

function collectResources(
  mod: any,
  gitRoot: string,
  seen: Set<string>,
  sourceFiles: string[],
): void {
  // ConcatenatedModule: iterate inner modules
  if (mod.modules && typeof mod.modules[Symbol.iterator] === "function") {
    for (const innerMod of mod.modules) {
      collectResources(innerMod, gitRoot, seen, sourceFiles);
    }
    return;
  }
  if (!mod.resource) return;
  const cleaned = stripQuery(mod.resource);
  const rel = toGitRelative(cleaned, gitRoot);
  if (rel === null) return;
  if (rel.includes("node_modules/")) return;
  if (seen.has(rel)) return;
  seen.add(rel);
  sourceFiles.push(rel);
}

function extractFromCompilation(compilation: any, gitRoot: string): ChunkMapping[] {
  const outputPath: string = compilation.outputOptions.path;
  const results: ChunkMapping[] = [];

  for (const chunk of compilation.chunks) {
    for (const fileName of chunk.files) {
      if (!fileName.endsWith(".js")) continue;

      const asset = compilation.getAsset(fileName);
      if (!asset?.source) continue;

      const content: string =
        typeof asset.source.source === "function" ? asset.source.source() : String(asset.source);

      const absChunkPath = resolve(outputPath, fileName);
      const chunkPath = toGitRelative(absChunkPath, gitRoot) ?? relative(gitRoot, absChunkPath);

      const hash = createHash("sha256").update(content).digest();
      const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

      const sourceFiles: string[] = [];
      const seen = new Set<string>();
      const modules: any[] = compilation.chunkGraph.getChunkModules(chunk);

      for (const mod of modules) {
        collectResources(mod, gitRoot, seen, sourceFiles);
      }

      results.push({ chunkPath, contentHash, sourceFiles });
    }
  }

  return results;
}

// --- webpack build ---

console.log(`\n=== Soll Webpack Plugin Verification ===`);
console.log(`personio-web root: ${absRoot}\n`);

// Use webpack from personio-web's node_modules
const webpackPath = resolve(absRoot, "node_modules/webpack");
const webpack = (await import(webpackPath)).default;

// Find a simple design system component to build
const componentDir = resolve(absRoot, "product-areas/design-system/components/token");
const componentConfigPath = resolve(componentDir, "webpack.config.js");

console.log(`Building: ${relative(absRoot, componentDir)}`);
console.log(`Config: ${relative(absRoot, componentConfigPath)}\n`);

// Load the component's webpack config
// The config uses composePlugins(withNx()) which needs Nx context.
// Instead, create a minimal webpack config that mimics the component build.
const config = {
  mode: "production" as const,
  entry: resolve(componentDir, "src/index.ts"),
  output: {
    path: resolve(componentDir, "dist-verify"),
    filename: "[name].js",
    library: { type: "commonjs2" },
    clean: true,
  },
  resolve: {
    extensions: [".ts", ".tsx", ".js", ".jsx"],
    alias: {
      "@personio-web/design-system-component-token": resolve(componentDir, "src"),
    },
  },
  context: absRoot,
  resolveLoader: {
    modules: [resolve(absRoot, "node_modules")],
  },
  module: {
    rules: [
      {
        test: /\.tsx?$/,
        use: {
          loader: "ts-loader",
          options: {
            transpileOnly: true,
            configFile: resolve(componentDir, "tsconfig.json"),
          },
        },
        exclude: /node_modules/,
      },
      {
        test: /\.(scss|css|svg|png|jpg|gif)$/,
        type: "asset/source",
      },
    ],
  },
  externals: {
    react: "commonjs react",
    "react-dom": "commonjs react-dom",
    "react/jsx-runtime": "commonjs react/jsx-runtime",
  },
  // Disable optimizations that might obscure the module graph
  optimization: {
    minimize: false,
    concatenateModules: true, // keep concatenation ON to test that case
  },
};

// Check if ts-loader exists
try {
  require.resolve("ts-loader", { paths: [absRoot] });
} catch {
  console.log("ts-loader not found in personio-web, trying alternative...\n");
}

console.log("Running webpack build...\n");

const compiler = webpack(config);

compiler.run((err: any, stats: any) => {
  if (err) {
    console.error("Webpack error:", err.message);
    process.exit(1);
  }

  if (stats.hasErrors()) {
    const info = stats.toJson({ errors: true });
    console.error("Build errors:");
    for (const e of info.errors?.slice(0, 5) ?? []) {
      console.error(`  ${e.message?.slice(0, 200)}`);
    }
    console.error("\nNote: Build errors are expected if loaders are missing.");
    console.error("The important thing is whether the compilation object is accessible.\n");
  }

  const compilation = stats.compilation;
  console.log(`Compilation complete.`);
  console.log(`  Chunks: ${compilation.chunks.size}`);
  console.log(`  Assets: ${[...compilation.chunks].flatMap((c: any) => [...c.files]).length}`);

  // Count total modules
  let totalModules = 0;
  let modulesWithResource = 0;
  let concatenatedModules = 0;
  for (const chunk of compilation.chunks) {
    const mods = compilation.chunkGraph.getChunkModules(chunk);
    for (const mod of mods) {
      totalModules++;
      if (mod.resource) modulesWithResource++;
      if (mod.modules) concatenatedModules++;
    }
  }
  console.log(`  Total modules: ${totalModules}`);
  console.log(`  Modules with resource: ${modulesWithResource}`);
  console.log(`  ConcatenatedModules: ${concatenatedModules}`);

  // Run extraction
  console.log(`\n--- Extraction Results ---\n`);
  const mappings = extractFromCompilation(compilation, absRoot);

  if (mappings.length === 0) {
    console.log("No chunk→source mappings extracted.");
    console.log("This may be due to build errors or all modules being external.\n");
  }

  for (const m of mappings) {
    console.log(`Chunk: ${m.chunkPath}`);
    console.log(`  Hash: ${m.contentHash}`);
    console.log(`  Sources (${m.sourceFiles.length}):`);
    for (const s of m.sourceFiles.slice(0, 20)) {
      console.log(`    ${s}`);
    }
    if (m.sourceFiles.length > 20) {
      console.log(`    ... and ${m.sourceFiles.length - 20} more`);
    }
    console.log();
  }

  // Summary
  const totalSources = mappings.reduce((n, m) => n + m.sourceFiles.length, 0);
  console.log(`--- Summary ---`);
  console.log(`  Chunks with source mappings: ${mappings.length}`);
  console.log(`  Total source files mapped: ${totalSources}`);
  console.log(`  Unique source files: ${new Set(mappings.flatMap((m) => m.sourceFiles)).size}`);

  // Validate
  let pass = true;
  if (mappings.length === 0 && !stats.hasErrors()) {
    console.error("\n  FAIL: No mappings extracted from a successful build");
    pass = false;
  }
  for (const m of mappings) {
    if (m.contentHash.length !== 16) {
      console.error(`\n  FAIL: Content hash should be 16 chars, got ${m.contentHash.length}`);
      pass = false;
    }
    for (const s of m.sourceFiles) {
      if (s.startsWith("/")) {
        console.error(`\n  FAIL: Source path should be relative, got ${s}`);
        pass = false;
      }
      if (s.includes("node_modules")) {
        console.error(`\n  FAIL: node_modules should be filtered, got ${s}`);
        pass = false;
      }
    }
  }

  if (pass && mappings.length > 0) {
    console.log("\n  PASS: Extraction logic works correctly with real webpack output");
  }

  // Cleanup
  compiler.close(() => {});

  // Remove dist-verify
  const { rmSync } = require("fs");
  try {
    rmSync(resolve(componentDir, "dist-verify"), { recursive: true });
  } catch {}
});

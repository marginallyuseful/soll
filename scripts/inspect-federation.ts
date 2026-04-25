#!/usr/bin/env bun
/**
 * Inspect webpack Module Federation compilation structure.
 *
 * Explores how remoteEntry.js relates to federated chunk modules
 * in the compilation object, to determine if we can statically
 * extract remoteEntry → chunk → source edges.
 *
 * Usage:
 *   bun scripts/inspect-federation.ts <personio-web-root>
 */

import { resolve, relative } from "path";

const personioRoot = process.argv[2];
if (!personioRoot) {
  console.error("Usage: bun scripts/inspect-federation.ts <personio-web-root>");
  process.exit(1);
}

const absRoot = resolve(personioRoot);

// Import webpack from personio-web
const webpack = (await import(resolve(absRoot, "node_modules/webpack"))).default;

// Build a product area that uses Module Federation.
// The design-system components use @nx/webpack with ModuleFederationPlugin.
// Let's use a minimal federation config to see the compilation structure.

const distDir = resolve(absRoot, "product-areas/design-system/components/token/dist-federation");

const config = {
  mode: "production" as const,
  entry: {},
  context: absRoot,
  output: {
    path: distDir,
    filename: "[name].js",
    clean: true,
    publicPath: "auto",
  },
  resolve: {
    extensions: [".ts", ".tsx", ".js", ".jsx"],
  },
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
            configFile: resolve(
              absRoot,
              "product-areas/design-system/components/token/tsconfig.json",
            ),
          },
        },
        exclude: /node_modules/,
      },
      {
        test: /\.(scss|css|svg|png|jpg|gif)$/,
        type: "asset/source" as const,
      },
    ],
  },
  externals: {
    react: "commonjs react",
    "react-dom": "commonjs react-dom",
    "react/jsx-runtime": "commonjs react/jsx-runtime",
  },
  optimization: {
    minimize: false,
    concatenateModules: false,
  },
  plugins: [
    new webpack.container.ModuleFederationPlugin({
      name: "designSystemToken",
      filename: "__remote/entry.js",
      exposes: {
        "./Token": resolve(
          absRoot,
          "product-areas/design-system/components/token/src/index.ts",
        ),
      },
      shared: {
        react: { singleton: true, eager: false },
        "react-dom": { singleton: true, eager: false },
      },
    }),
  ],
};

console.log("=== Module Federation Compilation Inspection ===\n");
console.log("Building with ModuleFederationPlugin...\n");

const stats: any = await new Promise((res, rej) => {
  webpack(config, (err: any, stats: any) => {
    if (err) rej(err);
    else res(stats);
  });
});

if (stats.hasErrors()) {
  const info = stats.toJson({ errors: true });
  for (const e of info.errors?.slice(0, 3) ?? []) {
    console.error(`  Error: ${e.message?.slice(0, 200)}`);
  }
}

const compilation = stats.compilation;

// --- Inspect chunks ---
console.log("--- Chunks ---\n");

for (const chunk of compilation.chunks) {
  const files = [...chunk.files];
  const isEntry = chunk.hasRuntime();
  const isRemoteEntry = files.some((f: string) => f.includes("entry"));

  const modules = compilation.chunkGraph.getChunkModules(chunk);
  const moduleTypes = new Map<string, number>();
  let sourcePaths: string[] = [];

  for (const mod of modules) {
    const type = mod.constructor.name;
    moduleTypes.set(type, (moduleTypes.get(type) ?? 0) + 1);
    if (mod.resource) {
      const rel =
        mod.resource.startsWith(absRoot)
          ? relative(absRoot, mod.resource)
          : mod.resource;
      sourcePaths.push(rel);
    }
    // Check for inner modules (ConcatenatedModule)
    if (mod.modules) {
      for (const inner of mod.modules) {
        if (inner.resource) {
          const rel =
            inner.resource.startsWith(absRoot)
              ? relative(absRoot, inner.resource)
              : inner.resource;
          sourcePaths.push(rel);
        }
      }
    }
  }

  console.log(`Chunk: ${files.join(", ") || "(no files)"}`);
  console.log(`  ID: ${chunk.id}, Name: ${chunk.name ?? "(none)"}`);
  console.log(`  Entry: ${isEntry}, RemoteEntry: ${isRemoteEntry}`);
  console.log(`  Modules: ${modules.length}`);
  for (const [type, count] of moduleTypes) {
    console.log(`    ${type}: ${count}`);
  }
  if (sourcePaths.length > 0) {
    console.log(`  Source files (${sourcePaths.length}):`);
    for (const p of sourcePaths.slice(0, 10)) {
      console.log(`    ${p}`);
    }
    if (sourcePaths.length > 10) {
      console.log(`    ... and ${sourcePaths.length - 10} more`);
    }
  }

  // Check chunk groups (parent-child relationships)
  for (const group of chunk.groupsIterable ?? []) {
    if (group.chunks?.length > 1) {
      const groupChunkFiles = group.chunks
        .filter((c: any) => c !== chunk)
        .flatMap((c: any) => [...c.files]);
      if (groupChunkFiles.length > 0) {
        console.log(`  ChunkGroup "${group.name}": sibling chunks: ${groupChunkFiles.join(", ")}`);
      }
    }
    // Check child chunk groups (async imports from this chunk)
    if (group.childrenIterable) {
      for (const child of group.childrenIterable) {
        const childFiles = child.chunks.flatMap((c: any) => [...c.files]);
        console.log(`  → async child: ${child.name ?? "(anon)"} → ${childFiles.join(", ")}`);
      }
    }
  }
  console.log();
}

// --- Inspect entrypoints ---
console.log("--- Entrypoints ---\n");
for (const [name, entrypoint] of compilation.entrypoints) {
  const files = entrypoint.chunks.flatMap((c: any) => [...c.files]);
  console.log(`Entrypoint "${name}": ${files.join(", ")}`);

  // Check child chunk groups
  if (entrypoint.childrenIterable) {
    for (const child of entrypoint.childrenIterable) {
      const childFiles = child.chunks.flatMap((c: any) => [...c.files]);
      console.log(`  → child group: "${child.name ?? "(anon)"}": ${childFiles.join(", ")}`);
    }
  }
}

// --- Inspect named chunk groups ---
console.log("\n--- Named Chunk Groups ---\n");
for (const [name, group] of compilation.namedChunkGroups) {
  const files = group.chunks.flatMap((c: any) => [...c.files]);
  if (name !== "main") {
    console.log(`Group "${name}": ${files.join(", ")}`);
  }
}

// --- Inspect ContainerPlugin exposes ---
console.log("\n--- Module Federation Container ---\n");
for (const mod of compilation.modules) {
  const type = mod.constructor.name;
  if (
    type.includes("Container") ||
    type.includes("Remote") ||
    type.includes("Federation") ||
    type.includes("Provide") ||
    type.includes("Consume")
  ) {
    console.log(`${type}: ${mod.identifier?.()?.slice(0, 120) ?? "(no id)"}`);
    if (mod._blocks) {
      for (const block of mod._blocks) {
        const deps = block.dependencies ?? [];
        for (const dep of deps) {
          if (dep.request || dep.userRequest) {
            console.log(`  dep: ${dep.request ?? dep.userRequest}`);
          }
        }
      }
    }
  }
}

// --- Check stats.json for chunk relationships ---
console.log("\n--- Stats Chunk Relationships ---\n");
const statsJson = stats.toJson({
  chunks: true,
  chunkRelations: true,
  chunkModules: false,
  modules: false,
  assets: false,
});

for (const chunk of statsJson.chunks ?? []) {
  if (chunk.children?.length > 0 || chunk.siblings?.length > 0 || chunk.parents?.length > 0) {
    console.log(`Chunk ${chunk.id} (${chunk.files?.join(", ")}):`);
    if (chunk.parents?.length) console.log(`  parents: ${chunk.parents.join(", ")}`);
    if (chunk.children?.length) console.log(`  children: ${chunk.children.join(", ")}`);
    if (chunk.siblings?.length) console.log(`  siblings: ${chunk.siblings.join(", ")}`);
  }
}

// Cleanup
const { rmSync } = require("fs");
try {
  rmSync(distDir, { recursive: true });
} catch {}

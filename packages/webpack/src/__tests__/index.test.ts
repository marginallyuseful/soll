/**
 * Tests for the soll webpack plugin.
 *
 * These tests validate the plugin's extraction logic without
 * requiring a real webpack build. We call the afterEmit hook
 * directly with mock compilation objects.
 */

import { describe, test, expect, mock, beforeEach } from "bun:test";

// Mock the NAPI bindings before importing the plugin.
let capturedNodes: Array<{ path: string; options: any }> = [];
let capturedEdges: Array<{ from: string; to: string; options: any }> = [];
let committedPlugins: string[] = [];

mock.module("-/crates/napi/src/index.ts", () => ({
  getGitRoot: (_dir?: string) => "/repo",
  Soll: class {
    addNode(path: string, options: any) {
      capturedNodes.push({ path, options });
    }
    addEdge(from: string, to: string, options: any) {
      capturedEdges.push({ from, to, options });
    }
    commit(pluginName: string) {
      committedPlugins.push(pluginName);
    }
    getStats() {
      return { toJson: () => ({ chunks: [] }) };
    }
  },
}));

mock.module("-/crates/napi/src/path-utils.ts", () => ({
  toGitRelative(absolutePath: string, gitRoot: string): string | null {
    const normalized = absolutePath.split("\\").join("/");
    const normalizedRoot = gitRoot.split("\\").join("/");
    if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) return null;
    return normalized.slice(normalizedRoot.length + 1);
  },
  isInsideRoot(absolutePath: string, gitRoot: string): boolean {
    const normalized = absolutePath.split("\\").join("/");
    const normalizedRoot = gitRoot.split("\\").join("/");
    if (!normalized.startsWith(normalizedRoot + "/") && normalized !== normalizedRoot) return false;
    const rel = normalized.slice(normalizedRoot.length + 1);
    return !rel.includes("node_modules/");
  },
  isUserSource(normalizedPath: string): boolean {
    return !normalizedPath.includes("node_modules/");
  },
  stripQuery(resource: string): string {
    const idx = resource.indexOf("?");
    return idx === -1 ? resource : resource.slice(0, idx);
  },
}));

// Import after mock registration so the plugin picks up mocks.
const { default: SollWebpackPlugin } = await import("../index.ts");

/** Creates a mock webpack module with a resource path. */
function normalModule(resource: string) {
  return { resource };
}

/** Creates a mock ConcatenatedModule with inner modules. */
function concatenatedModule(resources: string[]) {
  return {
    modules: resources.map((r) => ({ resource: r })),
  };
}

/** Creates a mock module without a resource (ExternalModule, RawModule, etc.). */
function externalModule() {
  return {};
}

/** Creates a mock webpack compilation object. */
function fakeCompilation(options: {
  outputPath?: string;
  chunks: Array<{
    id?: number | string;
    files: Set<string>;
    modules: any[];
    children?: Array<number | string>;
  }>;
  assets?: Record<string, { source: () => string }>;
}) {
  const { outputPath = "/repo/dist", chunks, assets = {} } = options;

  // Build default assets from chunk files if not explicitly provided
  const resolvedAssets = { ...assets };
  for (const chunk of chunks) {
    for (const file of chunk.files) {
      if (!(file in resolvedAssets)) {
        resolvedAssets[file] = { source: () => `// ${file} content` };
      }
    }
  }

  const chunkModulesMap = new Map();
  const compilationChunks = new Set();

  for (let i = 0; i < chunks.length; i++) {
    const chunk = chunks[i]!;
    const chunkObj = { files: chunk.files };
    compilationChunks.add(chunkObj);
    chunkModulesMap.set(chunkObj, chunk.modules);
  }

  // Build stats chunks for getStats().toJson()
  const statsChunks = chunks.map((chunk, i) => ({
    id: chunk.id ?? i,
    files: [...chunk.files],
    children: chunk.children ?? [],
  }));

  return {
    outputOptions: { path: outputPath },
    chunks: compilationChunks,
    chunkGraph: {
      getChunkModules(chunk: any) {
        return chunkModulesMap.get(chunk) ?? [];
      },
    },
    getAsset(name: string) {
      const asset = resolvedAssets[name];
      return asset ? { source: asset } : undefined;
    },
    getStats() {
      return {
        toJson(_opts: any) {
          return { chunks: statsChunks };
        },
      };
    },
  };
}

/** Creates a mock webpack compiler that captures the afterEmit hook. */
function fakeCompiler(compilation: any) {
  let afterEmitCallback: ((compilation: any, cb: () => void) => void) | null = null;

  const compiler = {
    options: { output: { path: compilation.outputOptions.path } },
    hooks: {
      afterEmit: {
        tapAsync(_name: string, fn: (compilation: any, cb: () => void) => void) {
          afterEmitCallback = fn;
        },
      },
    },
    /** Triggers the afterEmit hook. Returns a promise that resolves when the callback fires. */
    triggerAfterEmit(): Promise<void> {
      return new Promise<void>((resolve, reject) => {
        if (!afterEmitCallback) {
          reject(new Error("afterEmit not registered"));
          return;
        }
        afterEmitCallback(compilation, () => resolve());
      });
    },
  };

  return compiler;
}

describe("SollWebpackPlugin", () => {
  beforeEach(() => {
    capturedNodes = [];
    capturedEdges = [];
    committedPlugins = [];
  });

  test("extracts chunk-to-source mappings from compilation", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/checkout-a1b2.js"]),
          modules: [
            normalModule("/repo/src/pages/checkout.tsx"),
            normalModule("/repo/src/lib/cart.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    expect(capturedNodes[0]!.path).toBe("dist/assets/checkout-a1b2.js");
    expect(capturedNodes[0]!.options.plugin).toBe("bundler");
    expect(capturedNodes[0]!.options.annotations.type).toBe("chunk");
    expect(capturedNodes[0]!.options.annotations.contentHash).toHaveLength(16);

    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toContain("src/pages/checkout.tsx");
    expect(edgeTos).toContain("src/lib/cart.ts");
    for (const edge of capturedEdges) {
      expect(edge.from).toBe("dist/assets/checkout-a1b2.js");
      expect(edge.options.plugin).toBe("bundler");
    }

    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("filters node_modules from source files", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/vendor-c3d4.js"]),
          modules: [
            normalModule("/repo/src/app.ts"),
            normalModule("/repo/node_modules/react/index.js"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toEqual(["src/app.ts"]);
  });

  test("emits node with no edges for chunks with only external modules", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/vendor.js"]),
          modules: [
            normalModule("/repo/node_modules/react/index.js"),
            normalModule("/repo/node_modules/react-dom/index.js"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    expect(capturedNodes[0]!.path).toBe("dist/assets/vendor.js");
    expect(capturedEdges).toHaveLength(0);
  });

  test("processes non-.js chunk files (CSS flows into bundles)", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/style.css"]),
          modules: [normalModule("/repo/src/styles.css")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    expect(capturedNodes[0]!.path).toBe("dist/assets/style.css");
    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toEqual(["src/styles.css"]);
  });

  test("handles multiple chunks in one compilation", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/checkout.js"]),
          modules: [normalModule("/repo/src/checkout.ts")],
        },
        {
          files: new Set(["assets/cart.js"]),
          modules: [normalModule("/repo/src/cart.ts")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(2);
    const paths = capturedNodes.map((n) => n.path).sort();
    expect(paths).toEqual(["dist/assets/cart.js", "dist/assets/checkout.js"]);
    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("content hash differs for different chunk content", async () => {
    const compilation1 = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/a.js"]),
          modules: [normalModule("/repo/src/a.ts")],
        },
      ],
      assets: { "assets/a.js": { source: () => "version_1()" } },
    });

    const plugin1 = new SollWebpackPlugin({ root: "/repo" });
    const compiler1 = fakeCompiler(compilation1);
    plugin1.apply(compiler1 as any);
    await compiler1.triggerAfterEmit();
    const hash1 = capturedNodes[0]!.options.annotations.contentHash;

    capturedNodes = [];
    capturedEdges = [];
    committedPlugins = [];

    const compilation2 = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/a.js"]),
          modules: [normalModule("/repo/src/a.ts")],
        },
      ],
      assets: { "assets/a.js": { source: () => "version_2()" } },
    });

    const plugin2 = new SollWebpackPlugin({ root: "/repo" });
    const compiler2 = fakeCompiler(compilation2);
    plugin2.apply(compiler2 as any);
    await compiler2.triggerAfterEmit();
    const hash2 = capturedNodes[0]!.options.annotations.contentHash;

    expect(hash1).not.toEqual(hash2);
  });

  test("strips query strings from module resources", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [
            normalModule("/repo/src/App.tsx?type=style"),
            normalModule("/repo/src/utils.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toContain("src/App.tsx");
    expect(edgeTos).toContain("src/utils.ts");
    expect(edgeTos).not.toContain("src/App.tsx?type=style");
  });

  test("extracts source files from ConcatenatedModule inner modules", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/bundle.js"]),
          modules: [
            concatenatedModule(["/repo/src/a.ts", "/repo/src/b.ts"]),
            normalModule("/repo/src/c.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to).sort();
    expect(edgeTos).toEqual(["src/a.ts", "src/b.ts", "src/c.ts"]);
  });

  test("skips modules without resource property", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [normalModule("/repo/src/app.ts"), externalModule()],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(1);
    const edgeTos = capturedEdges.map((e) => e.to);
    expect(edgeTos).toEqual(["src/app.ts"]);
  });

  test("commit('bundler') is called after all nodes and edges", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          files: new Set(["assets/app.js"]),
          modules: [normalModule("/repo/src/app.ts")],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(committedPlugins).toEqual(["bundler"]);
  });

  test("is no-op when compilation has no chunks with source files", async () => {
    const compilation = fakeCompilation({ chunks: [] });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    expect(capturedNodes).toHaveLength(0);
    expect(capturedEdges).toHaveLength(0);
  });

  test("emits parent→child chunk edges for Module Federation", async () => {
    const compilation = fakeCompilation({
      chunks: [
        {
          id: 0,
          files: new Set(["__remote/entry.js"]),
          modules: [], // remote entry has no user source modules
          children: [1],
        },
        {
          id: 1,
          files: new Set(["assets/exposed-module.js"]),
          modules: [
            normalModule("/repo/src/components/Token.tsx"),
            normalModule("/repo/src/lib/utils.ts"),
          ],
        },
      ],
    });

    const plugin = new SollWebpackPlugin({ root: "/repo" });
    const compiler = fakeCompiler(compilation);
    plugin.apply(compiler as any);
    await compiler.triggerAfterEmit();

    // Both chunks get nodes — remote entry (no sources) and exposed module (with sources)
    expect(capturedNodes).toHaveLength(2);
    const nodePaths = capturedNodes.map((n) => n.path).sort();
    expect(nodePaths).toEqual(["dist/__remote/entry.js", "dist/assets/exposed-module.js"]);

    // Parent→child edge: remote entry → exposed module chunk
    const parentChildEdge = capturedEdges.find(
      (e) => e.from === "dist/__remote/entry.js" && e.to === "dist/assets/exposed-module.js",
    );
    expect(parentChildEdge).toBeDefined();
    expect(parentChildEdge!.options.plugin).toBe("bundler");

    // Source edges still present
    const sourceEdges = capturedEdges.filter((e) => e.from === "dist/assets/exposed-module.js");
    expect(sourceEdges.map((e) => e.to).sort()).toEqual([
      "src/components/Token.tsx",
      "src/lib/utils.ts",
    ]);
  });
});

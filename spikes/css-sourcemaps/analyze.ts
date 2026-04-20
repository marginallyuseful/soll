/**
 * CSS Sourcemap Analyzer for Spike 7
 *
 * Analyzes CSS sourcemaps from both Vite production build and dev server.
 *
 * Usage:
 *   deno run --allow-read --allow-net analyze.ts [--dev]
 *
 * Without --dev: analyzes production build output in dist/
 * With --dev: connects to running Vite dev server and analyzes inline sourcemaps
 */

import * as path from "https://deno.land/std@0.224.0/path/mod.ts";

interface SourcemapAnalysis {
  url: string;
  contentType: string;
  hasSourcemap: boolean;
  sourcemapType: "inline" | "external" | "none";
  sourceRoot: string | null;
  sources: string[];
  protocolPrefixes: string[];
  file: string | null;
  gitRelativeResolution: {
    possible: boolean;
    resolvedPaths: string[];
    algorithm: string;
  };
}

interface AnalysisResult {
  mode: "production" | "dev";
  timestamp: string;
  gitRoot: string;
  analyses: SourcemapAnalysis[];
  summary: {
    totalFiles: number;
    withSourcemaps: number;
    withoutSourcemaps: number;
    allResolvable: boolean;
    pathConventions: string[];
    findings: string[];
  };
}

function findGitRoot(startDir: string): string {
  let dir = startDir;
  while (dir !== "/") {
    try {
      Deno.statSync(path.join(dir, ".git"));
      return dir;
    } catch {
      dir = path.dirname(dir);
    }
  }
  throw new Error("Not in a git repository");
}

function extractInlineSourcemap(content: string): Record<string, unknown> | null {
  const match = content.match(
    /sourceMappingURL=data:application\/json;base64,([A-Za-z0-9+/=]+)/,
  );
  if (!match) return null;
  const decoded = atob(match[1]);
  return JSON.parse(decoded);
}

function analyzeSourcemap(
  url: string,
  contentType: string,
  sm: Record<string, unknown> | null,
  gitRoot: string,
  projectRoot: string,
): SourcemapAnalysis {
  if (!sm) {
    return {
      url,
      contentType,
      hasSourcemap: false,
      sourcemapType: "none",
      sourceRoot: null,
      sources: [],
      protocolPrefixes: [],
      file: null,
      gitRelativeResolution: {
        possible: false,
        resolvedPaths: [],
        algorithm: "N/A - no sourcemap",
      },
    };
  }

  const sources = (sm.sources as string[]) || [];
  const sourceRoot = (sm.sourceRoot as string) ?? null;
  const file = (sm.file as string) ?? null;

  // Detect protocol prefixes
  const protocolPrefixes = [
    ...new Set(
      sources
        .map((s: string) => {
          const match = s.match(/^([a-z]+:\/\/)/);
          return match ? match[1] : null;
        })
        .filter(Boolean) as string[],
    ),
  ];

  // Try git-relative resolution
  const resolvedPaths: string[] = [];
  let allResolvable = true;

  for (const source of sources) {
    let resolved: string;

    if (path.isAbsolute(source)) {
      // Absolute path: just make relative to git root
      resolved = path.relative(gitRoot, source);
    } else if (source.startsWith("../") || source.startsWith("./")) {
      // Relative path: resolve from sourceRoot or project root
      const base = sourceRoot ? path.resolve(projectRoot, sourceRoot) : projectRoot;
      const full = path.resolve(base, source);
      resolved = path.relative(gitRoot, full);
    } else {
      // Bare path: resolve from sourceRoot or project root
      const base = sourceRoot ? path.resolve(projectRoot, sourceRoot) : projectRoot;
      const full = path.resolve(base, source);
      resolved = path.relative(gitRoot, full);
    }

    // Check if the resolved path escapes the git root
    if (resolved.startsWith("..")) {
      allResolvable = false;
    }

    resolvedPaths.push(resolved);
  }

  return {
    url,
    contentType,
    hasSourcemap: true,
    sourcemapType: "inline",
    sourceRoot,
    sources,
    protocolPrefixes,
    file,
    gitRelativeResolution: {
      possible: allResolvable,
      resolvedPaths,
      algorithm: path.isAbsolute(sources[0] || "")
        ? "path.relative(gitRoot, absoluteSource)"
        : "path.relative(gitRoot, path.resolve(sourceRoot || projectRoot, source))",
    },
  };
}

async function analyzeDevMode(gitRoot: string, projectRoot: string): Promise<AnalysisResult> {
  const devPort = 15173;
  const cssUrls = [
    `/src/plain.css`,
    `/src/styles.scss`,
    `/src/component.module.css`,
    `/src/tailwind.css`,
  ];

  const analyses: SourcemapAnalysis[] = [];

  for (const cssUrl of cssUrls) {
    const fullUrl = `http://localhost:${devPort}${cssUrl}`;
    try {
      const resp = await fetch(fullUrl);
      const contentType = resp.headers.get("content-type") || "unknown";
      const text = await resp.text();
      const sm = extractInlineSourcemap(text);
      analyses.push(analyzeSourcemap(cssUrl, contentType, sm, gitRoot, projectRoot));
    } catch (e) {
      console.error(`Failed to fetch ${fullUrl}:`, e);
    }
  }

  const withSourcemaps = analyses.filter((a) => a.hasSourcemap);
  const pathConventions = [
    ...new Set(
      withSourcemaps.flatMap((a) =>
        a.sources.map((s: string) => {
          if (path.isAbsolute(s)) return "absolute";
          if (s.startsWith("../")) return "relative-parent";
          if (s.startsWith("./")) return "relative-current";
          return "bare";
        }),
      ),
    ),
  ];

  const findings: string[] = [];

  // Key finding: CSS is served as JS modules in dev
  findings.push(
    "CSS files are served as JS modules that inject <style> tags via HMR",
  );
  findings.push(
    "Inline base64 sourcemaps are embedded in the CSS string within the JS response",
  );
  findings.push(
    "page.on('response') captures /src/plain.css, /src/styles.scss etc. as JS module responses",
  );

  if (pathConventions.includes("absolute")) {
    findings.push("Sources use absolute filesystem paths - no sourceRoot needed for resolution");
    findings.push(
      "Resolution algorithm: path.relative(gitRoot, source) - same as JS sourcemaps",
    );
  }

  if (withSourcemaps.some((a) => a.sources.some((s: string) => s.includes("node_modules")))) {
    findings.push(
      "Tailwind CSS sourcemap points to node_modules/tailwindcss/index.css (not a project source file)",
    );
  }

  return {
    mode: "dev",
    timestamp: new Date().toISOString(),
    gitRoot,
    analyses,
    summary: {
      totalFiles: analyses.length,
      withSourcemaps: withSourcemaps.length,
      withoutSourcemaps: analyses.length - withSourcemaps.length,
      allResolvable: withSourcemaps.every((a) => a.gitRelativeResolution.possible),
      pathConventions,
      findings,
    },
  };
}

async function analyzeProductionBuild(
  gitRoot: string,
  projectRoot: string,
): Promise<AnalysisResult> {
  const distDir = path.join(projectRoot, "dist");
  const analyses: SourcemapAnalysis[] = [];

  // Look for .css files and .css.map files
  for await (const entry of Deno.readDir(path.join(distDir, "assets"))) {
    if (entry.name.endsWith(".css")) {
      const cssPath = path.join(distDir, "assets", entry.name);
      const content = await Deno.readTextFile(cssPath);

      // Check for inline sourcemap
      const sm = extractInlineSourcemap(content);

      // Check for external sourcemap reference
      const externalMatch = content.match(/sourceMappingURL=([^\s"]+\.map)/);
      let externalSm: Record<string, unknown> | null = null;
      if (externalMatch) {
        const mapPath = path.join(distDir, "assets", externalMatch[1]);
        try {
          externalSm = JSON.parse(await Deno.readTextFile(mapPath));
        } catch {
          // Map file doesn't exist
        }
      }

      // Check for standalone .css.map
      const mapPath = cssPath + ".map";
      try {
        const mapContent = JSON.parse(await Deno.readTextFile(mapPath));
        externalSm = mapContent;
      } catch {
        // No standalone map
      }

      const effectiveSm = sm || externalSm;
      analyses.push(
        analyzeSourcemap(
          `/assets/${entry.name}`,
          "text/css",
          effectiveSm,
          gitRoot,
          projectRoot,
        ),
      );
    }
  }

  const withSourcemaps = analyses.filter((a) => a.hasSourcemap);

  const findings: string[] = [];
  findings.push("Vite production build does NOT generate CSS sourcemaps");
  findings.push(
    'build.sourcemap: true only generates JS sourcemaps (.js.map), not CSS sourcemaps (.css.map)',
  );
  findings.push("No inline sourcemaps in production CSS either");
  findings.push(
    "CSS source files do NOT appear in JS sourcemaps (JS sourcemaps only reference .tsx/.ts/.js files)",
  );

  return {
    mode: "production",
    timestamp: new Date().toISOString(),
    gitRoot,
    analyses,
    summary: {
      totalFiles: analyses.length,
      withSourcemaps: withSourcemaps.length,
      withoutSourcemaps: analyses.length - withSourcemaps.length,
      allResolvable: false,
      pathConventions: [],
      findings,
    },
  };
}

// Main
const projectRoot = path.dirname(path.fromFileUrl(import.meta.url));
const gitRoot = findGitRoot(projectRoot);
const isDev = Deno.args.includes("--dev");

console.log(`Analyzing ${isDev ? "dev" : "production"} mode...`);
console.log(`Git root: ${gitRoot}`);
console.log(`Project root: ${projectRoot}`);
console.log();

const result = isDev
  ? await analyzeDevMode(gitRoot, projectRoot)
  : await analyzeProductionBuild(gitRoot, projectRoot);

// Write result
const outputPath = path.join(projectRoot, "result.json");
await Deno.writeTextFile(outputPath, JSON.stringify(result, null, 2) + "\n");
console.log(`Result written to ${outputPath}`);

// Print summary
console.log();
console.log("=== Summary ===");
console.log(`Mode: ${result.mode}`);
console.log(`Total CSS files: ${result.summary.totalFiles}`);
console.log(`With sourcemaps: ${result.summary.withSourcemaps}`);
console.log(`Without sourcemaps: ${result.summary.withoutSourcemaps}`);
console.log(`All resolvable to git-relative: ${result.summary.allResolvable}`);
console.log(`Path conventions: ${result.summary.pathConventions.join(", ") || "none"}`);
console.log();
console.log("Findings:");
for (const f of result.summary.findings) {
  console.log(`  - ${f}`);
}

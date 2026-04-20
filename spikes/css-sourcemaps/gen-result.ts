/**
 * Generate the final result.json by connecting to the dev server and
 * parsing inline CSS sourcemaps from each CSS type.
 *
 * Usage: deno run --allow-read --allow-write --allow-net gen-result.ts
 * Prerequisite: Vite dev server running on port 15173
 */

const cssUrls = [
  "/src/plain.css",
  "/src/styles.scss",
  "/src/component.module.css",
  "/src/tailwind.css",
];

interface SourcemapInfo {
  url: string;
  sourceRoot: string | undefined;
  sources: string[];
  file: string | undefined;
}

const devResults: SourcemapInfo[] = [];

for (const cssUrl of cssUrls) {
  const text = await (await fetch(`http://localhost:15173${cssUrl}`)).text();
  const match = text.match(
    /sourceMappingURL=data:application\/json;base64,([A-Za-z0-9+/=]+)/,
  );
  if (match) {
    const sm = JSON.parse(atob(match[1]));
    devResults.push({
      url: cssUrl,
      sourceRoot: sm.sourceRoot,
      sources: sm.sources,
      file: sm.file,
    });
  }
}

const result = {
  production: {
    cssSourcemaps: false,
    jsSourcemapIncludesCss: false,
    findings: [
      "Vite 6 production build does NOT generate CSS sourcemaps (.css.map files)",
      "build.sourcemap: true only affects JS output",
      "No inline sourcemaps in production CSS either",
      "CSS source files do NOT appear in JS sourcemaps",
    ],
  },
  dev: {
    cssSourcemaps: true,
    sourcemapType: "inline-base64-in-js-module",
    cssDeliveryMechanism: "JS modules that inject <style> tags via HMR",
    sourcemaps: devResults,
    pathConvention: "absolute filesystem paths",
    sourceRootBehavior: {
      plainCss: "not set (undefined)",
      scss: "empty string",
      cssModules: "not set (undefined)",
      tailwind: "not set (undefined)",
    },
    protocolPrefixes: "none detected",
    findings: [
      "All CSS types (plain, SCSS, CSS Modules, Tailwind) have inline sourcemaps in dev mode",
      "sources[] always uses absolute filesystem paths",
      "No protocol prefixes (no vite://, file://, etc.)",
      "sourceRoot is either undefined or empty string - irrelevant because paths are absolute",
      "Resolution: path.relative(gitRoot, source) works for all CSS types - IDENTICAL to JS sourcemaps",
      "SCSS partials (@use) appear in sources[] of the parent SCSS file sourcemap",
      "CSS @import inlines content; imported file appears in parent sourcemap sources[]",
      "Tailwind sourcemap points to node_modules/tailwindcss/index.css",
    ],
  },
  playwrightRecording: {
    mechanism: "page.on('response') captures CSS files as JS module HTTP responses",
    urlPattern: "/src/<file>.css or /src/<file>.scss",
    urlToSourceMapping: {
      directMapping: true,
      description:
        "URL path (stripped of origin) maps directly to source file path relative to project root",
      caveat:
        "In monorepos, need project-root-to-git-root offset to convert URL path to git-relative path",
    },
    transitiveCSSDependencies: {
      capturedByUrl: false,
      capturedBySourcemap: true,
      description:
        "CSS @import and SCSS @use/@forward resolve at transform time. The imported files do NOT generate separate HTTP requests but DO appear in the parent files sourcemap sources[]",
    },
    sourcemapAccess: {
      requiresResponseBody: true,
      description:
        "Sourcemaps are inline base64 within the CSS string embedded in the JS module response body",
      alternative:
        "Could resolve from filesystem post-test instead of parsing response body",
    },
  },
  hypothesis: {
    statement:
      "CSS sourcemaps use the same sources[]/sourceRoot conventions as JS sourcemaps, and the existing normalizeToGitRelative algorithm resolves them without modification",
    verdict: "CONFIRMED for dev mode, NOT APPLICABLE for production",
    evidence: [
      "Dev mode: sources[] uses absolute filesystem paths, same as Vite JS sourcemaps",
      "Dev mode: path.relative(gitRoot, absoluteSource) resolves all CSS sourcemap sources to git-relative paths",
      "Dev mode: no sourceRoot or protocol prefix complications",
      "Production: no CSS sourcemaps generated at all, so the question is moot for prod builds",
    ],
  },
};

await Deno.writeTextFile("result.json", JSON.stringify(result, null, 2) + "\n");
console.log("result.json written");

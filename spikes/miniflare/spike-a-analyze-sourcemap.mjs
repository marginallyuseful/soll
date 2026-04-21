/**
 * Spike A: Analyze wrangler build sourcemap output.
 * Checks whether wrangler produces sourcemaps and if `sources[]` maps back to original files.
 */
import { readFile } from "node:fs/promises";
import { resolve, relative, normalize } from "node:path";

const DIST = resolve(import.meta.dirname, "worker-app/dist");
const PROJECT_ROOT = resolve(import.meta.dirname, "worker-app");

async function analyze() {
  const results = {
    mapFileExists: false,
    mapFileSize: 0,
    sourcemapVersion: null,
    sourceRoot: null,
    sources: [],
    resolvedSources: [],
    sourcesContent: { present: false, count: 0 },
    hasOriginalSourceFiles: false,
    findings: [],
  };

  // 1. Read the sourcemap
  let mapData;
  try {
    const raw = await readFile(resolve(DIST, "index.js.map"), "utf-8");
    mapData = JSON.parse(raw);
    results.mapFileExists = true;
    results.mapFileSize = raw.length;
  } catch (e) {
    results.findings.push(`FAIL: No sourcemap found: ${e.message}`);
    return results;
  }

  // 2. Basic structure
  results.sourcemapVersion = mapData.version;
  results.sourceRoot = mapData.sourceRoot ?? null;
  results.sources = mapData.sources;

  // 3. Resolve sources relative to project root
  const sourceRoot = mapData.sourceRoot || "";
  results.resolvedSources = mapData.sources.map((s) => {
    // Sources are relative to the dist directory
    const absPath = resolve(DIST, s);
    return {
      raw: s,
      absolute: absPath,
      relativeToProject: relative(PROJECT_ROOT, absPath),
    };
  });

  // 4. Check sourcesContent
  if (mapData.sourcesContent) {
    results.sourcesContent.present = true;
    results.sourcesContent.count = mapData.sourcesContent.length;
    results.sourcesContent.nonNullCount = mapData.sourcesContent.filter(
      (c) => c != null
    ).length;
  }

  // 5. Categorize sources
  const appSources = results.resolvedSources.filter(
    (s) => !s.raw.includes("node_modules")
  );
  const vendorSources = results.resolvedSources.filter((s) =>
    s.raw.includes("node_modules")
  );

  results.appSources = appSources;
  results.vendorSources = vendorSources;
  results.hasOriginalSourceFiles = appSources.length > 0;

  // 6. Check if app sources match our actual source files
  const expectedFiles = [
    "src/index.ts",
    "src/lib/db.ts",
    "src/routes/users.ts",
    "src/routes/orders.ts",
  ];

  const matchedFiles = expectedFiles.filter((expected) =>
    appSources.some(
      (s) =>
        normalize(s.relativeToProject) === normalize(expected) ||
        s.raw.includes(expected)
    )
  );

  results.expectedFiles = expectedFiles;
  results.matchedFiles = matchedFiles;
  results.allSourcesFound = matchedFiles.length === expectedFiles.length;

  // 7. Findings
  results.findings.push(
    `Sourcemap produced by default with wrangler deploy --dry-run --outdir dist`
  );
  results.findings.push(`Version: ${mapData.version}`);
  results.findings.push(`sourceRoot: ${JSON.stringify(mapData.sourceRoot)}`);
  results.findings.push(
    `Total sources: ${mapData.sources.length} (${appSources.length} app, ${vendorSources.length} vendor)`
  );
  results.findings.push(
    `sourcesContent present: ${results.sourcesContent.present} (${results.sourcesContent.nonNullCount} non-null entries)`
  );
  results.findings.push(
    `All expected app sources found: ${results.allSourcesFound}`
  );
  results.findings.push(`Matched files: ${JSON.stringify(matchedFiles)}`);

  if (results.allSourcesFound) {
    results.findings.push(
      `SUCCESS: Sourcemap contains all original TypeScript source files. ` +
        `Route-level mapping is feasible.`
    );
  } else {
    results.findings.push(
      `PARTIAL: Only ${matchedFiles.length}/${expectedFiles.length} source files found in sourcemap.`
    );
  }

  return results;
}

const results = await analyze();
console.log(JSON.stringify(results, null, 2));

// Also write to file
import { writeFile } from "node:fs/promises";
await writeFile(
  resolve(import.meta.dirname, "result-build.json"),
  JSON.stringify(results, null, 2)
);
console.log("\nWritten to result-build.json");

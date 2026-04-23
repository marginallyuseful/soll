/**
 * EXP-02: Proof-of-concept sourcemap scanner for Turbopack builds.
 *
 * Walks .next/ build output, parses sourcemaps, produces ChunkEntry[].
 *
 * Usage: node scan-chunks.mjs [buildDir]
 */
import { readFileSync, readdirSync, statSync, existsSync } from "fs";
import { join, resolve, relative } from "path";
import { createHash } from "crypto";

const buildDir = resolve(process.argv[2] || ".next");
const projectRoot = resolve(".");

/**
 * Resolve the sourcemap file for a JS chunk.
 *
 * Turbopack uses split naming: the .js file has a content hash for caching,
 * but its //# sourceMappingURL= comment references a .map file with the
 * original chunk hash. So we follow the comment rather than assuming .js → .js.map.
 */
function resolveMapFile(jsFile) {
  // Strategy 1: follow sourceMappingURL in the JS file
  const content = readFileSync(jsFile, "utf8");
  const match = content.match(/\/\/# sourceMappingURL=(.+)$/m);
  if (match) {
    const mapPath = join(jsFile, "..", match[1].trim());
    if (existsSync(mapPath)) return mapPath;
  }
  // Strategy 2: fallback to .js.map convention
  if (existsSync(jsFile + ".map")) return jsFile + ".map";
  return null;
}

/** Recursively find all .js files that have a resolvable sourcemap. */
function findChunksWithMaps(dir, results = []) {
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry);
    const stat = statSync(full);
    if (stat.isDirectory()) {
      findChunksWithMaps(full, results);
    } else if (entry.endsWith(".js")) {
      const mapFile = resolveMapFile(full);
      if (mapFile) results.push({ jsFile: full, mapFile });
    }
  }
  return results;
}

/**
 * Strip Turbopack protocol prefix and resolve to a project-relative path.
 *
 * Known prefixes:
 *   turbopack:///[project]/...  → user/project files
 *   turbopack:///[next]/...     → Next.js internal
 *   turbopack:///[turbopack]/.. → Turbopack runtime
 */
function normalizeTurbopackSource(source, projectRoot) {
  // Only process [project] sources — skip [next], [turbopack], etc.
  const projectPrefix = "turbopack:///[project]/";
  if (!source.startsWith(projectPrefix)) return null;

  let path = source.slice(projectPrefix.length);

  // Filter virtual modules: __nextjs-internal-proxy.mjs suffix
  if (path.includes("/__nextjs-internal-proxy.mjs")) {
    // Extract the real file path before the virtual suffix
    path = path.replace("/__nextjs-internal-proxy.mjs", "");
  }

  // Filter query string modules (e.g., "?5cc3")
  if (path.startsWith("?")) return null;

  return path;
}

/** Determine if a normalized path is a user source file (not node_modules). */
function isUserSource(normalizedPath) {
  if (!normalizedPath) return false;
  if (normalizedPath.includes("node_modules/")) return false;
  // Must contain the test-app src directory (specific to this spike's layout)
  return true;
}

// --- Main ---

console.log("Build dir:", buildDir);
console.log("Project root:", projectRoot);
console.log();

const chunkFiles = findChunksWithMaps(buildDir);
console.log(`Found ${chunkFiles.length} chunks with sourcemaps\n`);

/** @type {Array<{chunkPath: string, contentHash: number[], sourceFiles: string[]}>} */
const chunkEntries = [];

for (const { jsFile: chunkFile, mapFile } of chunkFiles) {
  const mapData = JSON.parse(readFileSync(mapFile, "utf8"));

  // Handle both standard and index-format sourcemaps
  let allSources = [];
  if (mapData.sources && mapData.sources.length > 0) {
    allSources = mapData.sources;
  } else if (mapData.sections) {
    for (const section of mapData.sections) {
      if (section.map && section.map.sources) {
        allSources.push(...section.map.sources);
      }
    }
  }

  if (allSources.length === 0) continue;

  // Normalize and filter sources
  const sourceFiles = [];
  for (const source of allSources) {
    const normalized = normalizeTurbopackSource(source, projectRoot);
    if (normalized && isUserSource(normalized)) {
      sourceFiles.push(normalized);
    }
  }

  if (sourceFiles.length === 0) continue;

  // Compute chunk path (relative to build dir parent = project root)
  const chunkPath = relative(projectRoot, chunkFile);

  // Content hash (8 bytes of SHA256)
  const content = readFileSync(chunkFile);
  const hash = createHash("sha256").update(content).digest();
  const contentHash = Array.from(hash.subarray(0, 8));

  chunkEntries.push({ chunkPath, contentHash, sourceFiles });
}

console.log(`Produced ${chunkEntries.length} ChunkEntry records\n`);

// Report
const allSourceFiles = new Set();
for (const entry of chunkEntries) {
  console.log(`--- ${entry.chunkPath} ---`);
  console.log(`  hash: [${entry.contentHash.join(",")}]`);
  console.log(`  sources (${entry.sourceFiles.length}):`);
  for (const sf of entry.sourceFiles) {
    console.log(`    ${sf}`);
    allSourceFiles.add(sf);
  }
  console.log();
}

console.log("=== All unique user source files across all chunks ===");
for (const sf of [...allSourceFiles].sort()) {
  console.log(`  ${sf}`);
}

// Verify expected files are present
const expected = [
  "src/lib/format.ts",
  "src/lib/data.ts",
  "src/components/ItemCard.tsx",
  "src/app/page.tsx",
  "src/app/layout.tsx",
  "src/app/api/items/route.ts",
];

console.log("\n=== Coverage check ===");
for (const exp of expected) {
  const found = [...allSourceFiles].some((sf) => sf.endsWith(exp));
  console.log(`  ${found ? "OK" : "MISSING"}: ${exp}`);
}

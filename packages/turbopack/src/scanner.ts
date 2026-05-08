/**
 * Sourcemap scanner for Turbopack production builds.
 *
 * Walks a build output directory, finds JS files with sourcemaps,
 * parses the sourcemap `sources[]` arrays, and produces normalized
 * chunk→source entries ready for the soll plugin store.
 */

import { createHash } from "crypto";
import { isUserSource } from "-/crates/napi/src/path-utils.ts";
import { normalizeTurbopackSource } from "-/packages/turbopack/src/path-normalize.ts";

/** A chunk→source mapping extracted from a sourcemap. */
export interface ChunkEntry {
  /** Git-root-relative path to the JS chunk file. */
  chunkPath: string;
  /** 8-byte content hash as hex string (16 chars). */
  contentHash: string;
  /** Git-root-relative paths of source files in this chunk. */
  sourceFiles: string[];
}

/** Filesystem abstraction for testability. */
export interface FileReader {
  readFile(path: string): string | null;
  readDir(dir: string): Array<{ name: string; isDirectory: boolean }>;
  exists(path: string): boolean;
}

/**
 * Resolves the sourcemap file path for a JS chunk.
 *
 * Turbopack uses split naming for client chunks: the JS file has a content
 * hash for caching, but `sourceMappingURL` references a `.map` file with
 * a different hash. This function follows the comment first, then falls
 * back to the `.js.map` convention.
 */
function resolveMapFile(jsPath: string, jsContent: string, reader: FileReader): string | null {
  const matches = [...jsContent.matchAll(/\/\/# sourceMappingURL=(.+)$/gm)];
  const match = matches.at(-1);
  if (match) {
    const dir = jsPath.slice(0, jsPath.lastIndexOf("/"));
    const mapPath = dir + "/" + match[1]!.trim();
    if (reader.exists(mapPath)) return mapPath;
  }

  const fallback = jsPath + ".map";
  if (reader.exists(fallback)) return fallback;

  return null;
}

/** Recursively finds all `.js` files under a directory. */
function findJsFiles(dir: string, reader: FileReader): string[] {
  const results: string[] = [];
  for (const entry of reader.readDir(dir)) {
    const fullPath = dir + "/" + entry.name;
    if (entry.isDirectory) {
      results.push(...findJsFiles(fullPath, reader));
    } else if (entry.name.endsWith(".js")) {
      results.push(fullPath);
    }
  }
  return results;
}

/** Parsed sourcemap — only the fields we need. */
interface SourceMap {
  sources?: string[];
  sections?: Array<{ map?: { sources?: string[] } }>;
}

/** Extracts all source paths from a sourcemap (standard or index format). */
function extractSources(mapJson: string): string[] {
  let map: SourceMap;
  try {
    map = JSON.parse(mapJson);
  } catch {
    console.warn("Failed to parse sourcemap JSON; skipping.");
    return [];
  }

  if (map.sources && map.sources.length > 0) {
    return map.sources;
  }

  if (map.sections) {
    const sources: string[] = [];
    for (const section of map.sections) {
      if (section.map?.sources) {
        sources.push(...section.map.sources);
      }
    }
    return sources;
  }

  return [];
}

/**
 * Scans a Turbopack build output directory and returns chunk→source entries.
 *
 * @param buildDir  Path to the `.next/` build output directory.
 * @param gitRoot   Absolute path to the git repository root (unused in normalization
 *                  but reserved for future dev-mode absolute path handling).
 * @param reader    Filesystem abstraction (real or mock).
 */
export function scanBuildDir(buildDir: string, _gitRoot: string, reader: FileReader): ChunkEntry[] {
  const jsFiles = findJsFiles(buildDir, reader);
  const entries: ChunkEntry[] = [];

  for (const jsPath of jsFiles) {
    const jsContent = reader.readFile(jsPath);
    if (jsContent === null) continue;

    const mapPath = resolveMapFile(jsPath, jsContent, reader);
    if (mapPath === null) continue;

    const mapContent = reader.readFile(mapPath);
    if (mapContent === null) continue;

    const rawSources = extractSources(mapContent);

    const sourceFiles: string[] = [];
    const seen = new Set<string>();
    for (const raw of rawSources) {
      const normalized = normalizeTurbopackSource(raw);
      if (normalized !== null && isUserSource(normalized) && !seen.has(normalized)) {
        seen.add(normalized);
        sourceFiles.push(normalized);
      }
    }

    if (sourceFiles.length === 0) continue;

    const hash = createHash("sha256").update(jsContent).digest();
    const contentHash = Buffer.from(hash.subarray(0, 8)).toString("hex");

    entries.push({ chunkPath: jsPath, contentHash, sourceFiles });
  }

  return entries;
}

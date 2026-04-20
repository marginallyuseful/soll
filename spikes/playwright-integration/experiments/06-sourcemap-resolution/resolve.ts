import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";

/**
 * Result when an inline sourcemap (data: URI) is found.
 * The sources array contains the original source file paths
 * as recorded in the sourcemap JSON.
 */
export interface InlineSourcemapResult {
  type: "inline";
  sources: string[];
}

/**
 * Result when an external sourcemap (.map file) is found.
 * The sources array contains the original source file paths
 * as recorded in the .map file's JSON.
 */
export interface ExternalSourcemapResult {
  type: "external";
  sources: string[];
}

/**
 * Result when no sourcemap is present in the file.
 * Returned for non-JS files or JS files without a sourceMappingURL comment.
 */
export interface NoSourcemapResult {
  type: "none";
}

/** Union of all possible sourcemap resolution outcomes. */
export type SourcemapResult = InlineSourcemapResult | ExternalSourcemapResult | NoSourcemapResult;

/**
 * Resolves a browser URL back to its original source files via sourcemap.
 *
 * Takes a URL recorded during a test (e.g. http://localhost:3999/app.js) and
 * a filesystem path to the server's static root. Strips the URL origin to get
 * the URL path, resolves that path against staticRoot to find the file on disk,
 * scans the last 5 lines for a `//# sourceMappingURL=` comment, then:
 * - For inline data: URIs: decodes the base64 JSON and extracts sources[].
 * - For relative URL references: reads the .map file from disk and extracts sources[].
 * - If no sourcemap comment is found: returns `{ type: 'none' }`.
 *
 * @param url - A full URL string as recorded from a browser request.
 * @param staticRoot - Absolute or relative filesystem path to the static file root.
 * @returns Parsed sourcemap result indicating how the URL mapped (or did not map) to sources.
 */
export function resolveSourcemap(url: string, staticRoot: string): SourcemapResult {
  // Strip origin to get the URL path (e.g. "/app.js")
  let urlPath: string;
  try {
    urlPath = new URL(url).pathname;
  } catch {
    // Not a valid URL — treat as no sourcemap
    return { type: "none" };
  }

  // Remove leading slash so path.resolve doesn't treat it as absolute
  const relativePath = urlPath.replace(/^\//, "");
  const filePath = resolve(staticRoot, relativePath);

  // Try to read the file from disk; non-existent files → no sourcemap
  let content: string;
  try {
    content = readFileSync(filePath, "utf-8");
  } catch {
    return { type: "none" };
  }

  // Scan the last 5 lines for the sourceMappingURL comment
  const lines = content.trimEnd().split("\n");
  const lastLines = lines.slice(Math.max(0, lines.length - 5));
  const sourceMappingComment = lastLines
    .map((line) => line.trim())
    .find((line) => line.startsWith("//# sourceMappingURL="));

  if (!sourceMappingComment) {
    return { type: "none" };
  }

  const mappingValue = sourceMappingComment.slice("//# sourceMappingURL=".length);

  // Inline sourcemap: data: URI with base64-encoded JSON
  if (mappingValue.startsWith("data:")) {
    const base64Match = mappingValue.match(/^data:application\/json;base64,(.+)$/);
    if (!base64Match) {
      return { type: "none" };
    }
    const json = Buffer.from(base64Match[1], "base64").toString("utf-8");
    const parsed = JSON.parse(json) as { sources: string[] };
    return { type: "inline", sources: parsed.sources ?? [] };
  }

  // External sourcemap: relative URL → resolve against the JS file's directory
  const mapFilePath = resolve(dirname(filePath), mappingValue);
  let mapContent: string;
  try {
    mapContent = readFileSync(mapFilePath, "utf-8");
  } catch {
    return { type: "none" };
  }

  const mapParsed = JSON.parse(mapContent) as { sources: string[] };
  return { type: "external", sources: mapParsed.sources ?? [] };
}

/**
 * categorize.ts — shared file-kind categorization for soll's affected/blast-radius helpers.
 *
 * Used by:
 *   - scripts/affected.ts
 *   - scripts/branch-summary.ts
 *   - .pi/extensions/soll-tools.ts (via re-export — see note)
 *
 * The categories are deliberately coarse: "what kind of file is this?" not
 * "what should we do with it?". Downstream consumers map categories to
 * verify scope, lint runs, doc deploys, etc.
 *
 * Note on the pi extension: pi loads `.pi/extensions/soll-tools.ts` via
 * jiti, which can resolve relative imports from the repo. We import this
 * module directly there too so categorization stays in one place.
 */

export type Category = "test" | "source" | "config" | "doc" | "other";

/** Tests live under */
const TEST_PATTERN = /(?:^|\/)(?:tests?|specs?|e2e|__tests__)(?:\/|$)|\.(?:test|spec)\.[^/]+$/i;

/** Generic config/lockfile extensions. */
const CONFIG_EXTS = /\.(?:toml|json|yaml|yml|lock)$/i;

/** Special config filenames recognized regardless of extension match. */
const CONFIG_NAMES =
  /^(?:Cargo\.toml|package\.json|tsconfig.*\.json|soll\.toml|bun\.lock|Cargo\.lock)$/;

/** Documentation extensions. */
const DOC_EXTS = /\.(?:md|mdx)$/i;

/** First-class source-language extensions soll cares about. */
const SOURCE_EXTS = /\.(?:rs|ts|tsx|mts|cts|js|jsx|mjs|cjs|kt|kts|php)$/i;

/**
 * Classify a path into one of five buckets. Pure function — no I/O, no
 * filesystem checks. Path is treated as a string only.
 *
 * Precedence (highest first):
 *   test  > doc  > config  > source  > other
 *
 * "test" wins over "source" so a file like `crates/foo/tests/lib_test.rs`
 * is classified as a test, not a source. Same for `.test.ts` in package src.
 */
export function categorize(path: string): Category {
  const basename = path.split("/").pop() ?? "";
  if (TEST_PATTERN.test(path)) return "test";
  if (DOC_EXTS.test(path)) return "doc";
  if (CONFIG_NAMES.test(basename) || CONFIG_EXTS.test(path)) return "config";
  if (SOURCE_EXTS.test(path)) return "source";
  return "other";
}

/** Bucket type with all categories present (counts may be 0). */
export type Buckets = Record<Category, string[]>;

/** Categorize a list of paths into sorted buckets. */
export function bucket(paths: string[]): Buckets {
  const out: Buckets = { test: [], source: [], config: [], doc: [], other: [] };
  for (const p of paths) out[categorize(p)].push(p);
  for (const k of Object.keys(out) as Category[]) out[k].sort();
  return out;
}

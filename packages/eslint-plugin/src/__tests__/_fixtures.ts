/**
 * Fixture preflight helper.
 *
 * Each fixture under `__fixtures__/<name>/` needs a `.git/HEAD` marker so
 * `getGitRoot` stops at the fixture root rather than walking up into the
 * surrounding soll repo. Git refuses to track files inside `.git/`
 * subdirectories (it treats them as nested repository data), so the
 * markers can't be committed — they have to be materialised at test
 * runtime.
 *
 * Call `ensureFixtureGitRoots()` from any test file that consults
 * fixtures. It's idempotent and cheap.
 */

import { mkdirSync, writeFileSync, existsSync, readdirSync, statSync } from "node:fs";
import { resolve, join } from "node:path";

const FIXTURES_DIR = resolve(import.meta.dirname, "../../__fixtures__");
const HEAD_CONTENT = "ref: refs/heads/main\n";

let ensured = false;

/**
 * Walks `__fixtures__/` and writes `.git/HEAD` into every immediate
 * subdirectory that lacks one.
 */
export function ensureFixtureGitRoots(): void {
  if (ensured) return;
  if (!existsSync(FIXTURES_DIR)) {
    ensured = true;
    return;
  }
  for (const name of readdirSync(FIXTURES_DIR)) {
    const fixtureRoot = join(FIXTURES_DIR, name);
    if (!statSync(fixtureRoot).isDirectory()) continue;
    const gitDir = join(fixtureRoot, ".git");
    const headFile = join(gitDir, "HEAD");
    if (existsSync(headFile)) continue;
    mkdirSync(gitDir, { recursive: true });
    writeFileSync(headFile, HEAD_CONTENT);
  }
  ensured = true;
}

ensureFixtureGitRoots();

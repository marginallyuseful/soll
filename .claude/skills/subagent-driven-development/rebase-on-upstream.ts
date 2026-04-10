#!/usr/bin/env -S deno run --allow-read --allow-write --allow-run
/**
 * Rebases local advisor-pattern changes onto a new superpowers upstream.
 *
 * Usage:
 *   deno run --allow-read --allow-write --allow-run rebase-on-upstream.ts
 *
 * What it does:
 *   1. Finds the current superpowers plugin version in the cache
 *   2. Copies fresh upstream skill files to a temp dir
 *   3. Applies advisor.patch on top
 *   4. If clean: replaces local skill files with the result
 *   5. If conflicts: shows them and leaves files untouched
 *
 * After running, verify the skill still loads correctly:
 *   claude> /subagent-driven-development
 */

const SKILLS_DIR = new URL(".", import.meta.url).pathname;
const PLUGIN_CACHE = `${Deno.env.get("HOME")}/.claude/plugins/cache/claude-plugins-official/superpowers`;
const PATCH_FILE = `${SKILLS_DIR}advisor.patch`;
const SKILL_FILES = ["SKILL.md", "implementer-prompt.md", "spec-reviewer-prompt.md", "code-quality-reviewer-prompt.md"];

async function findUpstreamVersion(): Promise<string | null> {
  for await (const entry of Deno.readDir(PLUGIN_CACHE)) {
    if (entry.isDirectory && /^\d+\.\d+\.\d+$/.test(entry.name)) {
      return entry.name;
    }
  }
  return null;
}

async function run(cmd: string[]): Promise<{ code: number; stdout: string; stderr: string }> {
  const proc = new Deno.Command(cmd[0], {
    args: cmd.slice(1),
    stdout: "piped",
    stderr: "piped",
  });
  const output = await proc.output();
  return {
    code: output.code,
    stdout: new TextDecoder().decode(output.stdout),
    stderr: new TextDecoder().decode(output.stderr),
  };
}

async function main() {
  // 1. Find upstream version
  const version = await findUpstreamVersion();
  if (!version) {
    console.error("No superpowers plugin version found in cache");
    Deno.exit(1);
  }
  const upstreamDir = `${PLUGIN_CACHE}/${version}/skills/subagent-driven-development`;
  console.log(`Found upstream: superpowers@${version}`);

  // 2. Verify patch file exists
  try {
    await Deno.stat(PATCH_FILE);
  } catch {
    console.error(`Patch file not found: ${PATCH_FILE}`);
    console.error("Run the diff manually to regenerate it.");
    Deno.exit(1);
  }

  // 3. Copy upstream to temp dir
  const tmpDir = await Deno.makeTempDir({ prefix: "sdd-rebase-" });
  const tmpUpstream = `${tmpDir}/upstream`;
  const tmpPatched = `${tmpDir}/patched`;
  await Deno.mkdir(tmpUpstream, { recursive: true });
  await Deno.mkdir(tmpPatched, { recursive: true });

  for (const file of SKILL_FILES) {
    try {
      const content = await Deno.readTextFile(`${upstreamDir}/${file}`);
      await Deno.writeTextFile(`${tmpUpstream}/${file}`, content);
      await Deno.writeTextFile(`${tmpPatched}/${file}`, content);
    } catch {
      // File may not exist in upstream (e.g. new files we added)
    }
  }

  // 4. Rewrite patch to use temp paths
  const patchContent = await Deno.readTextFile(PATCH_FILE);

  // 5. Try applying with patch -p0 in dry-run first
  const dryRun = await run([
    "patch", "-p0", "--dry-run", "--directory", tmpDir,
    "-i", PATCH_FILE,
  ]);

  if (dryRun.code !== 0) {
    // Try with fuzz
    const fuzzRun = await run([
      "patch", "-p0", "--dry-run", "--fuzz=3", "--directory", tmpDir,
      "-i", PATCH_FILE,
    ]);

    if (fuzzRun.code !== 0) {
      console.error("\n--- CONFLICTS ---");
      console.error("Patch does not apply cleanly to the new upstream.");
      console.error(fuzzRun.stderr || fuzzRun.stdout);
      console.error("\nManual resolution needed:");
      console.error(`  Upstream: ${upstreamDir}/`);
      console.error(`  Local:    ${SKILLS_DIR}`);
      console.error(`  Patch:    ${PATCH_FILE}`);
      console.error("\nSteps:");
      console.error("  1. Diff upstream vs local to understand your changes");
      console.error("  2. Copy fresh upstream files to local skill dir");
      console.error("  3. Re-apply your changes manually");
      console.error("  4. Regenerate patch: diff -ruN <upstream> <local> > advisor.patch");
      await Deno.remove(tmpDir, { recursive: true });
      Deno.exit(1);
    }
    console.log("Patch applies with fuzz — review result carefully");
  }

  // 6. Apply for real using a different strategy: fresh copy + manual patch
  //    Since patch paths are absolute from the original diff, we apply differently:
  //    Copy upstream to local dir, then apply the patch
  const applyDir = `${tmpDir}/apply`;
  await Deno.mkdir(applyDir, { recursive: true });

  // Copy upstream files as the base
  for (const file of SKILL_FILES) {
    try {
      const content = await Deno.readTextFile(`${upstreamDir}/${file}`);
      await Deno.writeTextFile(`${applyDir}/${file}`, content);
    } catch {
      // skip
    }
  }

  // Create a normalized patch with relative paths
  const normalizedPatch = patchContent
    .replace(/^--- .*?\/skills\/subagent-driven-development\//gm, "--- a/")
    .replace(/^\+\+\+ .*?\/skills\/subagent-driven-development\//gm, "+++ b/");

  const normalizedPatchFile = `${tmpDir}/normalized.patch`;
  await Deno.writeTextFile(normalizedPatchFile, normalizedPatch);

  // Apply using git apply for better conflict handling
  const applyResult = await run([
    "git", "apply", "--directory", applyDir,
    "--unsafe-paths", normalizedPatchFile,
  ]);

  if (applyResult.code !== 0) {
    // Fallback: use patch command
    const patchResult = await run([
      "patch", "-p1", "--directory", applyDir,
      "-i", normalizedPatchFile,
    ]);

    if (patchResult.code !== 0) {
      console.error("Failed to apply patch. See above for details.");
      console.error(patchResult.stderr || patchResult.stdout);
      await Deno.remove(tmpDir, { recursive: true });
      Deno.exit(1);
    }
  }

  // 7. Copy result to local skills dir
  for (const file of SKILL_FILES) {
    try {
      const content = await Deno.readTextFile(`${applyDir}/${file}`);
      await Deno.writeTextFile(`${SKILLS_DIR}${file}`, content);
      console.log(`  Updated: ${file}`);
    } catch {
      // skip files that don't exist
    }
  }

  // 8. Regenerate patch against new upstream
  const newDiff = await run([
    "diff", "-ruN", `${upstreamDir}/`, `${SKILLS_DIR}`,
  ]);
  // diff returns 1 when files differ (not an error)
  if (newDiff.stdout) {
    await Deno.writeTextFile(PATCH_FILE, newDiff.stdout);
    console.log(`  Updated: advisor.patch`);
  }

  // Cleanup
  await Deno.remove(tmpDir, { recursive: true });

  console.log(`\nDone. Local skill rebased onto superpowers@${version}.`);
  console.log("Verify: invoke /subagent-driven-development in a new conversation.");
}

main();

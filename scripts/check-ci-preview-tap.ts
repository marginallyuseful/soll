#!/usr/bin/env bun
/**
 * Sanity check: assert the CI plumbing for the public soll-preview tap
 * (TAP-004 / TAP-005) stays in shape. Failing this script means a future
 * edit silently broke the contract documented in
 * `docs/briefs/soll-preview-tap.md`.
 *
 * Checks:
 *   1. .github/workflows/ci.yml has a `publish-homebrew-preview` job
 *      that depends on `scope`, `check-crates`, `build-cli`, gates on
 *      `github.event_name == 'pull_request'`, downloads soll-* artifacts,
 *      invokes ./.github/actions/publish-homebrew with tap-repo
 *      `marginallyuseful/homebrew-soll-preview` and a `soll-pr-<N>`
 *      formula name, and posts an install-snippet comment.
 *   2. .github/workflows/cleanup-preview-tap.yml exists, triggers on
 *      `pull_request: [closed]` + a daily cron, and uses the new
 *      ./.github/actions/cleanup-homebrew-tap action.
 *   3. Documentation surface: README.md mentions `soll-preview` and
 *      docs/preview-tap-readme.md exists.
 */

import yaml from "js-yaml";
import fs from "node:fs";

interface Step {
  name?: string;
  uses?: string;
  if?: string;
  with?: Record<string, unknown>;
  run?: string;
}
interface Job {
  needs?: string | string[];
  if?: string;
  "runs-on"?: string;
  steps: Step[];
  on?: unknown;
  permissions?: unknown;
}
interface Workflow {
  on?: unknown;
  jobs: Record<string, Job>;
}

const failures: string[] = [];

function expect(cond: unknown, msg: string): void {
  if (!cond) failures.push(msg);
}

function loadYaml<T>(path: string): T {
  return yaml.load(fs.readFileSync(path, "utf8")) as T;
}

// ── ci.yml ───────────────────────────────────────────────────────────
const ci = loadYaml<Workflow>(".github/workflows/ci.yml");
const job = ci.jobs["publish-homebrew-preview"];
expect(!!job, "ci.yml: publish-homebrew-preview job missing");
if (job) {
  const needs = Array.isArray(job.needs) ? job.needs : job.needs ? [job.needs] : [];
  for (const dep of ["scope", "check-crates", "build-cli"]) {
    expect(needs.includes(dep), `ci.yml: publish-homebrew-preview must need '${dep}'`);
  }
  expect(
    (job.if ?? "").includes("github.event_name == 'pull_request'"),
    "ci.yml: publish-homebrew-preview must gate on pull_request event",
  );
  expect(
    (job.if ?? "").includes("build-cli.result == 'success'"),
    "ci.yml: publish-homebrew-preview must require build-cli success",
  );

  const usesPublish = job.steps.find((s) => s.uses === "./.github/actions/publish-homebrew");
  expect(!!usesPublish, "ci.yml: must invoke ./.github/actions/publish-homebrew");
  if (usesPublish) {
    const w = usesPublish.with ?? {};
    expect(
      w["tap-repo"] === "marginallyuseful/homebrew-soll-preview",
      "ci.yml: tap-repo must be marginallyuseful/homebrew-soll-preview",
    );
    expect(w["prerelease"] === "true", "ci.yml: preview release must be prerelease=true");
    // The literal 'soll-pr-<N>' string is constructed in the preceding
    // `run:` step (`steps.meta.outputs.formula`); the publish-homebrew step
    // just references that output for both inputs.
    const formulaInput = w["formula-name"];
    const binInput = w["bin-name"];
    expect(
      typeof formulaInput === "string" &&
        (formulaInput as string).includes("steps.meta.outputs.formula"),
      "ci.yml: formula-name must reference steps.meta.outputs.formula",
    );
    expect(
      typeof binInput === "string" && binInput === formulaInput,
      "ci.yml: bin-name must mirror formula-name",
    );
    // And the metadata step must construct the soll-pr-<N> name.
    expect(
      job.steps.some((s) => (s.run ?? "").includes('FORMULA="soll-pr-')),
      "ci.yml: metadata step must build FORMULA='soll-pr-<N>' from the PR number",
    );
    expect(typeof w["caveats"] === "string", "ci.yml: caveats input must be supplied");
  }

  expect(
    job.steps.some((s) => (s.uses ?? "").startsWith("actions/download-artifact")),
    "ci.yml: publish-homebrew-preview must download soll-* artifacts",
  );
  // Replaced PR comment with a check-run posting (matches the pattern used
  // by deploy-site-preview). The check makes install instructions visible
  // in the PR's Checks tab, including for forks where comment-write may be
  // blocked.
  expect(
    job.steps.some((s) => (s.name ?? "").includes("Post Soll Preview — Homebrew check")),
    "ci.yml: publish-homebrew-preview must post a 'Soll Preview — Homebrew' check run",
  );
  expect(
    (job.permissions as Record<string, string> | undefined)?.["checks"] === "write",
    "ci.yml: publish-homebrew-preview must declare checks: write",
  );
}

// Both npm publish jobs must post their own preview check runs on PRs so
// reviewers see the GHCR install snippet in the PR's Checks tab. Each job's
// `if:` already gates publishing on PR/main; the check step gates further on
// `github.event_name == 'pull_request'`.
for (const [jobName, checkName] of [
  ["publish-npm", "Soll Preview — npm (native)"],
  ["publish-npm-cli", "Soll Preview — npm (CLI)"],
] as const) {
  const j = ci.jobs[jobName];
  expect(!!j, `ci.yml: ${jobName} job missing`);
  if (!j) continue;
  expect(
    (j.permissions as Record<string, string> | undefined)?.["checks"] === "write",
    `ci.yml: ${jobName} must declare checks: write`,
  );
  const step = j.steps.find((s) => (s.name ?? "").includes(checkName));
  expect(!!step, `ci.yml: ${jobName} must post a '${checkName}' check run`);
  if (step) {
    expect(
      (step.if ?? "").includes("github.event_name == 'pull_request'"),
      `ci.yml: ${jobName} '${checkName}' step must gate on pull_request`,
    );
    expect(
      (step.run ?? "").includes("repos/${{ github.repository }}/check-runs"),
      `ci.yml: ${jobName} '${checkName}' step must POST to the check-runs API`,
    );
    expect(
      (step.run ?? "").includes("npm.pkg.github.com"),
      `ci.yml: ${jobName} '${checkName}' summary must include the GHCR install snippet`,
    );
  }
}

// ── cleanup-preview-tap.yml ──────────────────────────────────────────
const cleanupPath = ".github/workflows/cleanup-preview-tap.yml";
expect(fs.existsSync(cleanupPath), `${cleanupPath} missing`);
if (fs.existsSync(cleanupPath)) {
  const wf = loadYaml<Workflow>(cleanupPath);
  const on = wf.on as Record<string, unknown> | undefined;
  expect(!!on, `${cleanupPath}: 'on:' block missing`);
  if (on) {
    const pr = on["pull_request"] as { types?: string[] } | undefined;
    expect(
      Array.isArray(pr?.types) && pr.types.includes("closed"),
      `${cleanupPath}: must trigger on pull_request: [closed]`,
    );
    expect("schedule" in on, `${cleanupPath}: must have a daily schedule trigger`);
  }
  const cleanupJob = Object.values(wf.jobs)[0]!;
  expect(
    cleanupJob.steps.some((s) => s.uses === "./.github/actions/cleanup-homebrew-tap"),
    `${cleanupPath}: must invoke ./.github/actions/cleanup-homebrew-tap`,
  );
  // Regression guard for PR #91 (2026-05-01): the cleanup action calls
  // GET /repos/marginallyuseful/soll/pulls/<n>, so the App token must
  // scope to the source repo as well as the tap.
  const tokenStep = cleanupJob.steps.find((s) =>
    (s.uses ?? "").startsWith("actions/create-github-app-token"),
  );
  const reposRaw = String(tokenStep?.with?.["repositories"] ?? "");
  expect(
    /(^|\s)soll(\s|$)/.test(reposRaw),
    `${cleanupPath}: create-github-app-token 'repositories' must include 'soll' (got: ${reposRaw.trim() || "<empty>"})`,
  );
}

// ── docs surface ─────────────────────────────────────────────────────
const readme = fs.existsSync("README.md") ? fs.readFileSync("README.md", "utf8") : "";
expect(readme.includes("soll-preview"), "README.md: must mention 'soll-preview'");
expect(
  fs.existsSync("docs/preview-tap-readme.md"),
  "docs/preview-tap-readme.md missing (seed README for the public tap)",
);

if (failures.length > 0) {
  console.error(`✗ ${failures.length} preview-tap check(s) failed:`);
  for (const f of failures) console.error(`  - ${f}`);
  process.exit(1);
}
console.log("✓ preview-tap CI plumbing OK");

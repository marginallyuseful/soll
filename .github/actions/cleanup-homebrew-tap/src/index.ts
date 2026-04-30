import * as core from "@actions/core";
import pLimit from "p-limit";
import { readInputs } from "./lib/inputs";
import { parseFormulaName, parseReleaseTag } from "./lib/parse";
import { planCleanup, type FormulaRef, type ReleaseRef, type PrInfo } from "./lib/plan";
import { ResilientOctokit, type Client, isNotFound } from "./lib/octokit";

interface OwnerRepo {
  owner: string;
  repo: string;
}

function splitRepo(spec: string): OwnerRepo {
  const idx = spec.indexOf("/");
  if (idx <= 0 || idx === spec.length - 1) {
    throw new Error(`Invalid repo spec: '${spec}'. Expected 'owner/name'.`);
  }
  return { owner: spec.slice(0, idx), repo: spec.slice(idx + 1) };
}

async function run(): Promise<void> {
  const inputs = readInputs();
  const tap = splitRepo(inputs.tapRepo);

  const octokit: Client = new ResilientOctokit({
    auth: inputs.token,
    throttle: {
      onRateLimit: (retryAfter, options, _ok, retryCount) => {
        core.warning(
          `Primary rate limit on ${options.method} ${options.url}; retry ${retryCount} after ${retryAfter}s`,
        );
        return retryCount < 3;
      },
      onSecondaryRateLimit: (retryAfter, options) => {
        core.warning(
          `Secondary rate limit on ${options.method} ${options.url}; retry after ${retryAfter}s`,
        );
        return true;
      },
    },
  });

  // ── 1. List per-PR formulae on the tap repo ───────────────────────
  // The tap repo's default branch holds Formula/*.rb. We list the
  // contents of /Formula and filter by the configured prefix.
  let formulaContents: { name: string; path: string; sha: string }[] = [];
  try {
    const { data } = await octokit.rest.repos.getContent({
      owner: tap.owner,
      repo: tap.repo,
      path: "Formula",
    });
    if (!Array.isArray(data)) {
      throw new Error("Formula path on tap repo is not a directory");
    }
    formulaContents = data
      .filter((entry) => entry.type === "file" && entry.name.endsWith(".rb"))
      .map((entry) => ({ name: entry.name, path: entry.path, sha: entry.sha }));
  } catch (err) {
    if (!isNotFound(err)) throw err;
    core.info(`Tap repo ${inputs.tapRepo} has no Formula/ directory yet; nothing to prune.`);
  }

  const formulas: (FormulaRef & { sha: string })[] = [];
  for (const file of formulaContents) {
    const stem = file.name.replace(/\.rb$/, "");
    const parsed = parseFormulaName(stem, inputs.formulaPrefix);
    if (parsed === null) continue;
    formulas.push({ path: file.path, prNumber: parsed.prNumber, sha: file.sha });
  }
  core.info(
    `Tap ${inputs.tapRepo}: ${formulas.length} preview formula(e) with prefix '${inputs.formulaPrefix}'`,
  );

  // ── 2. List per-PR releases on the tap repo ───────────────────────
  const releasesRaw = await octokit.paginate(octokit.rest.repos.listReleases, {
    owner: tap.owner,
    repo: tap.repo,
    per_page: 100,
  });
  const releases: ReleaseRef[] = [];
  for (const rel of releasesRaw) {
    const parsed = parseReleaseTag(rel.tag_name, inputs.releaseTagPrefix);
    if (parsed === null) continue;
    releases.push({
      id: rel.id,
      tag: rel.tag_name,
      prNumber: parsed.prNumber,
      shortSha: parsed.shortSha,
    });
  }
  core.info(
    `Tap ${inputs.tapRepo}: ${releases.length} preview release(s) with prefix '${inputs.releaseTagPrefix}'`,
  );

  // ── 3. Resolve PR state for the union of referenced PR numbers ────
  const prNumbers = new Set<number>();
  for (const f of formulas) prNumbers.add(f.prNumber);
  for (const r of releases) prNumbers.add(r.prNumber);

  const prs = new Map<number, PrInfo>();
  for (const prNumber of prNumbers) {
    try {
      const { data } = await octokit.rest.pulls.get({
        owner: inputs.owner,
        repo: inputs.repo,
        pull_number: prNumber,
      });
      const state = data.state === "open" ? "open" : "closed";
      let recentShortShas: string[] = [];
      if (state === "open") {
        const { data: commits } = await octokit.rest.repos.listCommits({
          owner: inputs.owner,
          repo: inputs.repo,
          sha: data.head.sha,
          per_page: inputs.keepRecentCommits,
        });
        recentShortShas = commits.map((c) => c.sha.slice(0, 8));
      }
      prs.set(prNumber, { number: prNumber, state, recentShortShas });
    } catch (err) {
      if (!isNotFound(err)) throw err;
      // Leave the PR out of the map → planCleanup treats as 'pr-not-found'.
    }
  }

  // ── 4. Compute the cleanup plan ───────────────────────────────────
  const plan = planCleanup({
    formulas,
    releases,
    prs,
    restrictToPrs: inputs.prNumbers.size > 0 ? inputs.prNumbers : undefined,
  });

  for (const d of plan.deleteFormulas) {
    core.info(
      `  ${inputs.dryRun ? "would delete" : "delete"} formula: ${d.ref.path} (PR #${d.ref.prNumber}, ${d.reason})`,
    );
  }
  for (const d of plan.deleteReleases) {
    core.info(
      `  ${inputs.dryRun ? "would delete" : "delete"} release: ${d.ref.tag} (PR #${d.ref.prNumber}, ${d.reason})`,
    );
  }

  if (inputs.dryRun) {
    summarize(plan, inputs.dryRun, inputs.keepRecentCommits);
    return;
  }

  // ── 5. Execute deletions ──────────────────────────────────────────
  const limit = pLimit(inputs.concurrency);

  // 5a. Delete releases via API (also drops their assets), then their tags.
  await Promise.all(
    plan.deleteReleases.map((d) =>
      limit(async () => {
        try {
          await octokit.rest.repos.deleteRelease({
            owner: tap.owner,
            repo: tap.repo,
            release_id: d.ref.id,
          });
        } catch (err) {
          if (!isNotFound(err)) throw err;
        }
        try {
          await octokit.rest.git.deleteRef({
            owner: tap.owner,
            repo: tap.repo,
            ref: `tags/${d.ref.tag}`,
          });
        } catch (err) {
          if (!isNotFound(err)) throw err;
        }
      }),
    ),
  );

  // 5b. Delete formulae. We use the contents API per file: it's a single
  //     authenticated call and avoids the clone+commit+push dance.
  const sha = new Map<string, string>();
  for (const f of formulas) sha.set(f.path, f.sha);
  await Promise.all(
    plan.deleteFormulas.map((d) =>
      limit(async () => {
        const fileSha = sha.get(d.ref.path);
        if (fileSha === undefined) return;
        try {
          await octokit.rest.repos.deleteFile({
            owner: tap.owner,
            repo: tap.repo,
            path: d.ref.path,
            message: `Cleanup ${d.ref.path} (PR #${d.ref.prNumber}, ${d.reason})`,
            sha: fileSha,
            committer: { name: "Soll CI", email: "noreply@github.com" },
            author: { name: "Soll CI", email: "noreply@github.com" },
          });
        } catch (err) {
          if (!isNotFound(err)) throw err;
        }
      }),
    ),
  );

  summarize(plan, inputs.dryRun, inputs.keepRecentCommits);
}

function summarize(
  plan: ReturnType<typeof planCleanup>,
  dryRun: boolean,
  keepRecentCommits: number,
): void {
  const verb = dryRun ? "would have deleted" : "deleted";
  core.info(
    `Done: ${verb} ${plan.deleteFormulas.length} formula(e) and ${plan.deleteReleases.length} release(s); ` +
      `kept ${plan.keptFormulas} formula(e) and ${plan.keptReleases} release(s) ` +
      `(open PRs, within last ${keepRecentCommits} commits of head).`,
  );
}

run().catch((error: unknown) => {
  core.setFailed(error instanceof Error ? error.message : String(error));
});

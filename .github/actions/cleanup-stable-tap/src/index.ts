import * as core from "@actions/core";
import pLimit from "p-limit";
import { readInputs } from "./lib/inputs";
import { planDeletion } from "./lib/plan";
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

  // ── 1. List all releases on the tap repo ─────────────────────────
  const releasesRaw = await octokit.paginate(octokit.rest.repos.listReleases, {
    owner: tap.owner,
    repo: tap.repo,
    per_page: 100,
  });

  const releases = releasesRaw.map((r) => ({
    id: r.id,
    tag: r.tag_name,
    createdAt: r.created_at,
  }));

  core.info(
    `Tap ${inputs.tapRepo}: ${releases.length} release(s) found` +
      (inputs.releaseTagPrefix ? ` (prefix filter: '${inputs.releaseTagPrefix}')` : ""),
  );

  // ── 2. Compute the deletion plan ─────────────────────────────────
  const plan = planDeletion({
    releases,
    keep: inputs.keep,
    releaseTagPrefix: inputs.releaseTagPrefix || undefined,
  });

  for (const d of plan.deleteReleases) {
    core.info(
      `  ${inputs.dryRun ? "would delete" : "delete"} release: ${d.ref.tag} (created ${d.ref.createdAt})`,
    );
  }

  core.info(
    `Plan: ${inputs.dryRun ? "would delete" : "will delete"} ${plan.deleteReleases.length} release(s), keep ${plan.keptReleases}`,
  );

  if (inputs.dryRun) return;

  // ── 3. Execute deletions ──────────────────────────────────────────
  const limit = pLimit(inputs.concurrency);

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

  core.info(
    `Done: deleted ${plan.deleteReleases.length} release(s); kept ${plan.keptReleases} most-recent.`,
  );
}

run().catch((error: unknown) => {
  core.setFailed(error instanceof Error ? error.message : String(error));
});

import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { copyFileSync, mkdirSync, writeFileSync } from "fs";
import { join } from "path";
import { generateFormula, type FormulaAsset } from "./formula";
import { resolveInputs, assetFileName, assetDownloadUrl, type RawInputs } from "./inputs";

function readRawInputs(): RawInputs {
  return {
    version: core.getInput("version", { required: true }),
    assets: core.getInput("assets", { required: true }),
    tapRepo: core.getInput("tap-repo"),
    formulaName: core.getInput("formula-name"),
    binName: core.getInput("bin-name"),
    releaseTag: core.getInput("release-tag"),
    prerelease: core.getInput("prerelease"),
    releaseTitle: core.getInput("release-title"),
    releaseNotes: core.getInput("release-notes"),
    commitMessage: core.getInput("commit-message"),
    caveats: core.getInput("caveats"),
    desc: core.getInput("desc"),
    assetNamePrefix: core.getInput("asset-name-prefix"),
  };
}

async function run(): Promise<void> {
  try {
    const token = core.getInput("token", { required: true });
    const plan = resolveInputs(readRawInputs());

    // Clone the tap repo so we can write the new formula and push.
    const tapDir = "homebrew-tap";
    await exec.exec("git", [
      "clone",
      `https://x-access-token:${token}@github.com/${plan.tapRepo}.git`,
      tapDir,
      "--depth",
      "1",
    ]);

    const ghEnv = { ...process.env, GH_TOKEN: token };

    // Create the GitHub Release on the tap repo (idempotent: if it exists
    // we fall through and re-upload assets with --clobber below).
    const createArgs = [
      "release",
      "create",
      plan.releaseTag,
      "--repo",
      plan.tapRepo,
      "--title",
      plan.releaseTitle,
      "--notes",
      plan.releaseNotes,
    ];
    if (plan.prerelease) createArgs.push("--prerelease");
    try {
      await exec.exec("gh", createArgs, { env: ghEnv });
    } catch {
      core.info(`Release ${plan.releaseTag} may already exist on ${plan.tapRepo}, continuing`);
    }

    // Stage uploads under deterministic file names and push them.
    mkdirSync("homebrew-staging", { recursive: true });
    const publicAssets: FormulaAsset[] = [];
    for (const asset of plan.assets) {
      if (!asset.localPath) continue;
      const fileName = assetFileName(plan, asset.platform, asset.arch);
      const stagedPath = join("homebrew-staging", fileName);
      copyFileSync(asset.localPath, stagedPath);

      await exec.exec(
        "gh",
        ["release", "upload", plan.releaseTag, stagedPath, "--repo", plan.tapRepo, "--clobber"],
        { env: ghEnv },
      );

      publicAssets.push({
        platform: asset.platform,
        arch: asset.arch,
        url: assetDownloadUrl(plan, fileName),
        sha256: asset.sha256,
      });
    }

    const formula = generateFormula({
      name: plan.formulaName,
      binName: plan.binName,
      version: plan.version,
      desc: plan.desc,
      caveats: plan.caveats,
      assets: publicAssets,
    });
    core.info("Generated formula:");
    core.info(formula);

    // Configure git identity for CI commits.
    await exec.exec("git", ["-C", tapDir, "config", "user.name", "Soll CI"]);
    await exec.exec("git", ["-C", tapDir, "config", "user.email", "noreply@github.com"]);

    const formulaPath = join(tapDir, plan.formulaPath);
    mkdirSync(join(tapDir, "Formula"), { recursive: true });
    writeFileSync(formulaPath, formula);

    await exec.exec("git", ["-C", tapDir, "add", plan.formulaPath]);
    // Commit only if there are staged changes (formula content may be
    // unchanged on a re-run with the same SHA).
    const diffExit = await exec.exec("git", ["-C", tapDir, "diff", "--cached", "--quiet"], {
      ignoreReturnCode: true,
    });
    if (diffExit !== 0) {
      await exec.exec("git", ["-C", tapDir, "commit", "-m", plan.commitMessage]);
      await exec.exec("git", ["-C", tapDir, "push"]);
      core.info(`Updated ${plan.tapRepo} to ${plan.releaseTag}`);
    } else {
      core.info(`Formula ${plan.formulaPath} unchanged on ${plan.tapRepo}; skipping commit`);
    }
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

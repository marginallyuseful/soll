import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { writeFileSync, readFileSync } from "fs";
import { join } from "path";
import { generateFormula, type FormulaAsset } from "./formula";

async function run(): Promise<void> {
  try {
    const version = core.getInput("version", { required: true });
    const assetsJson = core.getInput("assets", { required: true });
    const tapRepo = core.getInput("tap-repo") || "marginallyuseful/homebrew-tap";
    const token = core.getInput("token", { required: true });

    const assets: FormulaAsset[] = JSON.parse(assetsJson);

    // Upload binaries to the public homebrew-tap repo as release assets.
    const tapDir = "homebrew-tap";
    await exec.exec("git", [
      "clone",
      `https://x-access-token:${token}@github.com/${tapRepo}.git`,
      tapDir,
      "--depth",
      "1",
    ]);

    const ghEnv = { ...process.env, GH_TOKEN: token };

    // Create release on tap repo (idempotent)
    try {
      await exec.exec(
        "gh",
        [
          "release",
          "create",
          version,
          "--repo",
          tapRepo,
          "--title",
          `soll ${version}`,
          "--notes",
          `soll CLI ${version}`,
        ],
        { env: ghEnv },
      );
    } catch {
      core.info(`Release ${version} may already exist, continuing`);
    }

    // Copy binaries to named files and upload
    const { copyFileSync } = await import("fs");
    const publicAssets: FormulaAsset[] = [];
    for (const asset of assets) {
      if (!asset.localPath) continue;
      const fileName = `soll-${asset.platform}-${asset.arch}`;
      const stagedPath = join("homebrew-staging", fileName);
      const { mkdirSync } = await import("fs");
      mkdirSync("homebrew-staging", { recursive: true });
      copyFileSync(asset.localPath, stagedPath);

      await exec.exec(
        "gh",
        ["release", "upload", version, stagedPath, "--repo", tapRepo, "--clobber"],
        { env: ghEnv },
      );

      publicAssets.push({
        platform: asset.platform,
        arch: asset.arch,
        url: `https://github.com/${tapRepo}/releases/download/${version}/${fileName}`,
        sha256: asset.sha256,
      });
    }

    const formula = generateFormula("soll", version, publicAssets);
    core.info("Generated formula:");
    core.info(formula);

    // Configure git identity for CI commits
    await exec.exec("git", ["-C", tapDir, "config", "user.name", "Soll CI"]);
    await exec.exec("git", ["-C", tapDir, "config", "user.email", "noreply@github.com"]);

    const formulaPath = join(tapDir, "Formula", "soll.rb");
    writeFileSync(formulaPath, formula);

    await exec.exec("git", ["-C", tapDir, "add", "Formula/soll.rb"]);
    await exec.exec("git", ["-C", tapDir, "commit", "-m", `soll ${version}`]);
    await exec.exec("git", ["-C", tapDir, "push"]);

    core.info(`Updated ${tapRepo} to version ${version}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

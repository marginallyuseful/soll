import * as core from "@actions/core";
import * as exec from "@actions/exec";
import { writeFileSync } from "fs";
import { join } from "path";
import { generateFormula, type FormulaAsset } from "./formula";

async function run(): Promise<void> {
  try {
    const version = core.getInput("version", { required: true });
    const assetsJson = core.getInput("assets", { required: true });
    const tapRepo = core.getInput("tap-repo") || "marginallyuseful/homebrew-tap";
    const token = core.getInput("token", { required: true });

    const assets: FormulaAsset[] = JSON.parse(assetsJson);
    const formula = generateFormula("soll", version, assets);

    core.info("Generated formula:");
    core.info(formula);

    const tapDir = "homebrew-tap";
    await exec.exec("git", [
      "clone",
      `https://x-access-token:${token}@github.com/${tapRepo}.git`,
      tapDir,
      "--depth",
      "1",
    ]);

    // Configure git identity for CI commits
    await exec.exec("git", ["-C", tapDir, "config", "user.name", "Soll CI"]);
    await exec.exec("git", [
      "-C",
      tapDir,
      "config",
      "user.email",
      "noreply@github.com",
    ]);

    const formulaPath = join(tapDir, "Formula", "soll.rb");
    writeFileSync(formulaPath, formula);

    await exec.exec("git", ["-C", tapDir, "add", "Formula/soll.rb"]);
    await exec.exec("git", [
      "-C",
      tapDir,
      "commit",
      "-m",
      `soll ${version}`,
    ]);
    await exec.exec("git", ["-C", tapDir, "push"]);

    core.info(`Updated ${tapRepo} to version ${version}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

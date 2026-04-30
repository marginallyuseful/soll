/**
 * Pure input-parsing layer for the publish-homebrew action.
 *
 * Why split: the action's index.ts performs git/gh side effects that are
 * impractical to unit-test. Reducing input handling to a pure function lets
 * us snapshot exactly which strings get passed into `gh release create`,
 * which formula path gets written, and which release tag the formula's URLs
 * point at — across both the production and preview code paths.
 */

import type { FormulaAsset } from "./formula";

/** Raw inputs as `core.getInput` would return them (all strings). */
export interface RawInputs {
  version: string;
  assets: string;
  tapRepo: string;
  formulaName: string;
  binName: string;
  releaseTag: string;
  prerelease: string;
  releaseTitle: string;
  releaseNotes: string;
  commitMessage: string;
  caveats: string;
  desc: string;
  assetNamePrefix: string;
}

/** Resolved, fully-defaulted plan the runner consumes. */
export interface PublishPlan {
  /** GitHub repo holding the tap (`Formula/<formulaName>.rb`). */
  tapRepo: string;
  /** Formula filename stem. */
  formulaName: string;
  /** Path inside the tap clone. */
  formulaPath: string;
  /** Binary installed onto PATH. */
  binName: string;
  /** Prefix for uploaded asset filenames. */
  assetNamePrefix: string;
  /** Version string embedded in the formula. */
  version: string;
  /** GitHub Release tag on the tap repo. */
  releaseTag: string;
  /** Whether to mark the release as a prerelease. */
  prerelease: boolean;
  /** Release title. */
  releaseTitle: string;
  /** Release body. */
  releaseNotes: string;
  /** Commit message used when pushing the formula update. */
  commitMessage: string;
  /** Optional caveats block. */
  caveats: string | undefined;
  /** Optional formula desc override. */
  desc: string | undefined;
  /** Parsed assets array (still has localPath populated). */
  assets: FormulaAsset[];
}

/**
 * Resolve raw action inputs into a fully-defaulted publish plan.
 *
 * Defaults are chosen so that omitting every preview-only input reproduces
 * the production action's pre-existing behaviour exactly.
 */
export function resolveInputs(raw: RawInputs): PublishPlan {
  const formulaName = raw.formulaName.trim() || "soll";
  const binName = raw.binName.trim() || formulaName;
  const assetNamePrefix = raw.assetNamePrefix.trim() || binName;
  const version = raw.version;
  const releaseTag = raw.releaseTag.trim() || version;
  const tapRepo = raw.tapRepo.trim() || "marginallyuseful/homebrew-tap";
  const prerelease = parseBoolean(raw.prerelease);
  const releaseTitle = raw.releaseTitle.trim() || `soll ${version}`;
  const releaseNotes = raw.releaseNotes.trim() || `soll CLI ${version}`;
  const commitMessage = raw.commitMessage.trim() || `soll ${version}`;
  const caveats = raw.caveats.length > 0 ? raw.caveats : undefined;
  const desc = raw.desc.trim().length > 0 ? raw.desc.trim() : undefined;

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw.assets);
  } catch (err) {
    throw new Error(`assets input is not valid JSON: ${(err as Error).message}`);
  }
  if (!Array.isArray(parsed)) {
    throw new Error("assets input must be a JSON array");
  }
  const assets = parsed as FormulaAsset[];

  return {
    tapRepo,
    formulaName,
    formulaPath: `Formula/${formulaName}.rb`,
    binName,
    assetNamePrefix,
    version,
    releaseTag,
    prerelease,
    releaseTitle,
    releaseNotes,
    commitMessage,
    caveats,
    desc,
    assets,
  };
}

/** Permissive boolean parse mirroring `core.getBooleanInput`. */
function parseBoolean(raw: string): boolean {
  const v = raw.trim().toLowerCase();
  return v === "true" || v === "1" || v === "yes";
}

/** File name uploaded for one platform/arch. */
export function assetFileName(plan: PublishPlan, platform: string, arch: string): string {
  return `${plan.assetNamePrefix}-${platform}-${arch}`;
}

/** Public download URL for one platform/arch on the tap repo. */
export function assetDownloadUrl(plan: PublishPlan, fileName: string): string {
  return `https://github.com/${plan.tapRepo}/releases/download/${plan.releaseTag}/${fileName}`;
}

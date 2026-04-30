import { describe, it, expect } from "bun:test";
import { resolveInputs, assetFileName, assetDownloadUrl, type RawInputs } from "../inputs";

const baseAssets = JSON.stringify([
  { platform: "macos", arch: "arm64", url: "", sha256: "a", localPath: "p" },
  { platform: "linux", arch: "x64", url: "", sha256: "b", localPath: "q" },
  { platform: "linux", arch: "arm64", url: "", sha256: "c", localPath: "r" },
]);

function blank(): RawInputs {
  return {
    version: "",
    assets: baseAssets,
    tapRepo: "",
    formulaName: "",
    binName: "",
    releaseTag: "",
    prerelease: "",
    releaseTitle: "",
    releaseNotes: "",
    commitMessage: "",
    caveats: "",
    desc: "",
    assetNamePrefix: "",
  };
}

describe("publish-homebrew inputs", () => {
  it("production defaults: only version + assets supplied", () => {
    const plan = resolveInputs({ ...blank(), version: "soll-0.0.1-deadbeef" });
    expect(plan.tapRepo).toBe("marginallyuseful/homebrew-tap");
    expect(plan.formulaName).toBe("soll");
    expect(plan.formulaPath).toBe("Formula/soll.rb");
    expect(plan.binName).toBe("soll");
    expect(plan.assetNamePrefix).toBe("soll");
    expect(plan.releaseTag).toBe("soll-0.0.1-deadbeef");
    expect(plan.prerelease).toBe(false);
    expect(plan.releaseTitle).toBe("soll soll-0.0.1-deadbeef");
    expect(plan.releaseNotes).toBe("soll CLI soll-0.0.1-deadbeef");
    expect(plan.commitMessage).toBe("soll soll-0.0.1-deadbeef");
    expect(plan.caveats).toBeUndefined();
    expect(plan.desc).toBeUndefined();
    expect(plan.assets.length).toBe(3);
  });

  it("preview path: PR-qualified inputs override defaults", () => {
    const plan = resolveInputs({
      ...blank(),
      version: "0.0.0-pr.123.deadbeef",
      tapRepo: "marginallyuseful/homebrew-soll-preview",
      formulaName: "soll-pr-123",
      binName: "soll-pr-123",
      releaseTag: "pr-123-deadbeef",
      prerelease: "true",
      releaseTitle: "soll PR #123 @ deadbeef",
      releaseNotes: "Preview build for PR #123",
      commitMessage: "soll-pr-123 @ deadbeef",
      caveats: "Experimental.",
      desc: "Soll preview build (PR #123)",
    });
    expect(plan.tapRepo).toBe("marginallyuseful/homebrew-soll-preview");
    expect(plan.formulaName).toBe("soll-pr-123");
    expect(plan.formulaPath).toBe("Formula/soll-pr-123.rb");
    expect(plan.binName).toBe("soll-pr-123");
    expect(plan.assetNamePrefix).toBe("soll-pr-123");
    expect(plan.releaseTag).toBe("pr-123-deadbeef");
    expect(plan.prerelease).toBe(true);
    expect(plan.releaseTitle).toBe("soll PR #123 @ deadbeef");
    expect(plan.releaseNotes).toBe("Preview build for PR #123");
    expect(plan.commitMessage).toBe("soll-pr-123 @ deadbeef");
    expect(plan.caveats).toBe("Experimental.");
    expect(plan.desc).toBe("Soll preview build (PR #123)");
  });

  it("bin-name falls back to formula-name; asset prefix falls back to bin-name", () => {
    const plan = resolveInputs({
      ...blank(),
      version: "v",
      formulaName: "soll-pr-9",
    });
    expect(plan.binName).toBe("soll-pr-9");
    expect(plan.assetNamePrefix).toBe("soll-pr-9");
  });

  it("asset-name-prefix can override bin-name", () => {
    const plan = resolveInputs({
      ...blank(),
      version: "v",
      formulaName: "soll-pr-9",
      binName: "soll-pr-9",
      assetNamePrefix: "soll-experimental",
    });
    expect(plan.assetNamePrefix).toBe("soll-experimental");
  });

  it("prerelease accepts true / 1 / yes (case-insensitive)", () => {
    for (const v of ["true", "TRUE", "1", "yes", "YES"]) {
      expect(resolveInputs({ ...blank(), version: "v", prerelease: v }).prerelease).toBe(true);
    }
    for (const v of ["", "false", "0", "no", "FALSE"]) {
      expect(resolveInputs({ ...blank(), version: "v", prerelease: v }).prerelease).toBe(false);
    }
  });

  it("rejects malformed assets JSON", () => {
    expect(() => resolveInputs({ ...blank(), version: "v", assets: "not-json" })).toThrow();
    expect(() => resolveInputs({ ...blank(), version: "v", assets: "{}" })).toThrow();
  });

  it("assetFileName + assetDownloadUrl compose correctly", () => {
    const plan = resolveInputs({
      ...blank(),
      version: "v",
      formulaName: "soll-pr-12",
      releaseTag: "pr-12-cafef00d",
      tapRepo: "marginallyuseful/homebrew-soll-preview",
    });
    expect(assetFileName(plan, "macos", "arm64")).toBe("soll-pr-12-macos-arm64");
    expect(assetDownloadUrl(plan, "soll-pr-12-macos-arm64")).toBe(
      "https://github.com/marginallyuseful/homebrew-soll-preview/releases/download/pr-12-cafef00d/soll-pr-12-macos-arm64",
    );
  });
});

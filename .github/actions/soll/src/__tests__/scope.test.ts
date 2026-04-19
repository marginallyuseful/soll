import { describe, it, expect, mock, spyOn, beforeEach, afterEach } from "bun:test";
import * as core from "@actions/core";
import { extractAffectedJobs, emitDiagnostics, type AffectedFileEntry } from "../index";

function file(path: string, annotations: Record<string, unknown> = {}): AffectedFileEntry {
  return { path, annotations };
}

describe("extractAffectedJobs", () => {
  it("extracts affected jobs from workflow file annotations", () => {
    const files = [
      file(".github/workflows/ci.yml", { "gha.affected_jobs": ["build-cli", "scope"] }),
      file("crates/cli/src/main.rs"),
    ];
    expect(extractAffectedJobs(files)).toEqual(["build-cli", "scope"]);
  });

  it("returns empty array when no workflow files are affected", () => {
    const files = [file("crates/cli/src/main.rs")];
    expect(extractAffectedJobs(files)).toEqual([]);
  });

  it("unions jobs from multiple workflow files", () => {
    const files = [
      file(".github/workflows/ci.yml", { "gha.affected_jobs": ["build-cli", "scope"] }),
      file(".github/workflows/release.yml", { "gha.affected_jobs": ["publish"] }),
    ];
    expect(extractAffectedJobs(files)).toEqual(["build-cli", "publish", "scope"]);
  });

  it("deduplicates jobs across workflow files", () => {
    const files = [
      file(".github/workflows/ci.yml", { "gha.affected_jobs": ["scope", "build"] }),
      file(".github/workflows/release.yml", { "gha.affected_jobs": ["scope", "publish"] }),
    ];
    const jobs = extractAffectedJobs(files);
    expect(new Set(jobs).size).toBe(jobs.length);
  });

  it("returns sorted array", () => {
    const files = [
      file(".github/workflows/ci.yml", { "gha.affected_jobs": ["zebra", "alpha", "middle"] }),
    ];
    expect(extractAffectedJobs(files)).toEqual(["alpha", "middle", "zebra"]);
  });

  it("ignores non-array gha.affected_jobs values", () => {
    const files = [file(".github/workflows/ci.yml", { "gha.affected_jobs": "not-an-array" })];
    expect(extractAffectedJobs(files)).toEqual([]);
  });

  it("expands affected jobs to include transitive needs", () => {
    const files = [
      file(".github/workflows/ci.yml", {
        "gha.affected_jobs": ["publish-npm"],
        "gha.needs_graph": {
          "scope": [],
          "check-crates": ["scope"],
          "build-napi": ["scope"],
          "check-packages": ["scope", "build-napi"],
          "publish-npm": ["scope", "check-crates", "build-napi", "check-packages"],
        },
      }),
    ];
    expect(extractAffectedJobs(files)).toEqual([
      "build-napi",
      "check-crates",
      "check-packages",
      "publish-npm",
      "scope",
    ]);
  });

  it("expands needs transitively through multiple levels", () => {
    const files = [
      file(".github/workflows/ci.yml", {
        "gha.affected_jobs": ["deploy"],
        "gha.needs_graph": {
          "lint": [],
          "build": ["lint"],
          "test": ["build"],
          "deploy": ["test"],
        },
      }),
    ];
    expect(extractAffectedJobs(files)).toEqual(["build", "deploy", "lint", "test"]);
  });

  it("works without needs_graph annotation (no expansion)", () => {
    const files = [
      file(".github/workflows/ci.yml", { "gha.affected_jobs": ["build", "test"] }),
    ];
    expect(extractAffectedJobs(files)).toEqual(["build", "test"]);
  });
});

describe("emitDiagnostics", () => {
  let warnSpy: ReturnType<typeof spyOn>;

  beforeEach(() => {
    warnSpy = spyOn(core, "warning").mockImplementation(() => {});
  });

  afterEach(() => {
    warnSpy.mockRestore();
  });

  it("emits DIAGNOSTIC entries as warnings with file annotation", () => {
    emitDiagnostics([
      { code: "DIAGNOSTIC", message: "file too large", file: "dist/bundle.js" },
    ]);
    expect(warnSpy).toHaveBeenCalledWith("file too large", { file: "dist/bundle.js" });
  });

  it("skips non-DIAGNOSTIC entries", () => {
    emitDiagnostics([
      { code: "HARD_FAILURE", message: "something broke" },
      { code: "DIAGNOSTIC", message: "a warning" },
    ]);
    expect(warnSpy).toHaveBeenCalledTimes(1);
    expect(warnSpy).toHaveBeenCalledWith("a warning", undefined);
  });

  it("handles empty errors array", () => {
    emitDiagnostics([]);
    expect(warnSpy).not.toHaveBeenCalled();
  });
});

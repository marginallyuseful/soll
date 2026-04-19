import { describe, it, expect } from "bun:test";
import { collectAffectedJobs, deriveNeedsGraph, expandNeeds, type AffectedFileEntry } from "../scope";
import { filterAffectedVirtualNodes } from "../index";

/** Needs graph matching ci.yml — tests use this to stay in sync with the real workflow. */
const NEEDS_GRAPH: Record<string, string[]> = {
  "scope": [],
  "check-crates": ["scope"],
  "build-cli": ["scope"],
  "build-napi": ["scope"],
  "check-packages": ["scope", "build-napi"],
  "publish-npm": ["scope", "check-crates", "build-napi", "check-packages"],
  "publish-homebrew": ["scope", "check-crates", "build-cli"],
};

function file(path: string, annotations: Record<string, unknown> = {}): AffectedFileEntry {
  return { path, annotations };
}

function job(workflow: string, jobKey: string, needs: string[] = []): AffectedFileEntry {
  return {
    path: `${workflow}#${jobKey}`,
    annotations: { "gha.job": { jobKey, workflow, needs } },
  };
}

describe("deriveNeedsGraph", () => {
  it("extracts needs from gha.job annotations", () => {
    const entries = [
      job("ci.yml", "build-cli", []),
      job("ci.yml", "check-packages", ["scope", "build-napi"]),
      file("crates/cli/src/main.rs"),
    ];
    const graph = deriveNeedsGraph(entries);
    expect(graph).toEqual({
      "build-cli": [],
      "check-packages": ["scope", "build-napi"],
    });
  });

  it("returns empty graph when no gha.job annotations present", () => {
    const entries = [file("crates/cli/src/main.rs")];
    expect(deriveNeedsGraph(entries)).toEqual({});
  });

  it("handles missing needs field as empty array", () => {
    const entry: AffectedFileEntry = {
      path: "ci.yml#build",
      annotations: { "gha.job": { jobKey: "build", workflow: "ci.yml" } },
    };
    const graph = deriveNeedsGraph([entry]);
    expect(graph).toEqual({ "build": [] });
  });
});

describe("expandNeeds", () => {
  it("returns input unchanged when jobs have no dependencies", () => {
    const result = expandNeeds(new Set(["build-cli"]), NEEDS_GRAPH);
    expect(result).toContain("build-cli");
    expect(result).toContain("scope");
  });

  it("adds build-napi when check-packages is triggered", () => {
    const result = expandNeeds(new Set(["check-packages"]), NEEDS_GRAPH);
    expect(result).toContain("check-packages");
    expect(result).toContain("build-napi");
    expect(result).toContain("scope");
  });

  it("adds transitive dependencies for publish-npm", () => {
    const result = expandNeeds(new Set(["publish-npm"]), NEEDS_GRAPH);
    expect(result).toContain("publish-npm");
    expect(result).toContain("check-packages");
    expect(result).toContain("build-napi");
    expect(result).toContain("scope");
  });

  it("adds build-cli when publish-homebrew is triggered", () => {
    const result = expandNeeds(new Set(["publish-homebrew"]), NEEDS_GRAPH);
    expect(result).toContain("publish-homebrew");
    expect(result).toContain("build-cli");
    expect(result).toContain("scope");
  });

  it("handles unknown jobs gracefully", () => {
    const result = expandNeeds(new Set(["unknown-job"]), NEEDS_GRAPH);
    expect(result).toEqual(new Set(["unknown-job"]));
  });
});

describe("filterAffectedVirtualNodes", () => {
  it("includes virtual nodes whose base file is in the affected set", () => {
    const virtualNodes = [
      job(".github/workflows/ci.yml", "check-crates", ["scope"]),
      job(".github/workflows/ci.yml", "build-cli", ["scope"]),
      job(".github/workflows/ci.yml", "build-napi", ["scope"]),
    ];
    const affectedFiles = [
      file(".github/workflows/ci.yml"),
      file("crates/cli/src/main.rs"),
    ];
    const result = filterAffectedVirtualNodes(virtualNodes, affectedFiles);
    expect(result).toEqual(virtualNodes);
  });

  it("excludes virtual nodes when their base file is not affected", () => {
    const virtualNodes = [
      job(".github/workflows/ci.yml", "check-crates", ["scope"]),
      job(".github/workflows/ci.yml", "build-cli", ["scope"]),
      job(".github/workflows/ci.yml", "build-napi", ["scope"]),
    ];
    const affectedFiles = [
      file("crates/cli/src/main.rs"),
      file("crates/core/src/lib.rs"),
    ];
    const result = filterAffectedVirtualNodes(virtualNodes, affectedFiles);
    expect(result).toEqual([]);
  });

  it("filters to only virtual nodes whose base workflow is affected", () => {
    const virtualNodes = [
      job(".github/workflows/ci.yml", "check-crates", ["scope"]),
      job(".github/workflows/release.yml", "publish", []),
    ];
    const affectedFiles = [
      file(".github/workflows/ci.yml"),
    ];
    const result = filterAffectedVirtualNodes(virtualNodes, affectedFiles);
    expect(result.length).toBe(1);
    expect(result[0].path).toBe(".github/workflows/ci.yml#check-crates");
  });

  it("returns empty array when no virtual nodes exist", () => {
    const result = filterAffectedVirtualNodes([], [file("crates/cli/src/main.rs")]);
    expect(result).toEqual([]);
  });

  it("returns empty array when no affected files exist", () => {
    const virtualNodes = [job(".github/workflows/ci.yml", "build-cli")];
    const result = filterAffectedVirtualNodes(virtualNodes, []);
    expect(result).toEqual([]);
  });
});

describe("collectAffectedJobs", () => {
  it("collects job keys from gha.job annotations", () => {
    const entries = [
      job("ci.yml", "build-cli"),
      file("crates/cli/src/main.rs"),
    ];
    const jobs = collectAffectedJobs(entries, NEEDS_GRAPH);
    expect(jobs).toContain("build-cli");
    expect(jobs).toContain("scope"); // needs expansion
  });

  it("returns empty array when no annotations present", () => {
    const entries = [file("crates/cli/src/main.rs"), file("crates/core/src/lib.rs")];
    const jobs = collectAffectedJobs(entries, NEEDS_GRAPH);
    expect(jobs).toEqual([]);
  });

  it("expands needs for check-packages annotation", () => {
    const entries = [
      job("ci.yml", "check-packages", ["scope", "build-napi"]),
    ];
    const jobs = collectAffectedJobs(entries, NEEDS_GRAPH);
    expect(jobs).toContain("check-packages");
    expect(jobs).toContain("build-napi");
    expect(jobs).toContain("scope");
  });

  it("expands full chain for publish-npm annotation", () => {
    const entries = [
      job("ci.yml", "publish-npm", ["scope", "build-napi", "check-packages"]),
    ];
    const jobs = collectAffectedJobs(entries, NEEDS_GRAPH);
    expect(jobs).toContain("publish-npm");
    expect(jobs).toContain("build-napi");
    expect(jobs).toContain("check-packages");
    expect(jobs).toContain("scope");
  });

  it("returns sorted deduplicated array", () => {
    const entries = [
      job("ci.yml", "build-cli"),
      job("ci.yml", "build-napi"),
    ];
    const jobs = collectAffectedJobs(entries, NEEDS_GRAPH);
    expect(jobs).toEqual([...jobs].sort());
    expect(new Set(jobs).size).toBe(jobs.length);
  });

  it("works with empty needs graph", () => {
    const entries = [job("ci.yml", "build-cli")];
    const jobs = collectAffectedJobs(entries, {});
    expect(jobs).toEqual(["build-cli"]);
  });
});

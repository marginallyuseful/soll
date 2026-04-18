import { describe, it, expect } from "bun:test";
import { determineScope, deriveNeedsGraph, expandNeeds, type AffectedFileEntry } from "../scope";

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

function scope(
  affected: AffectedFileEntry[],
  changed: AffectedFileEntry[],
) {
  return determineScope(affected, changed, NEEDS_GRAPH);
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

describe("determineScope", () => {
  it("marks CLI rebuild when cli crate is affected", () => {
    const result = scope([file("crates/cli/src/main.rs")], [file("crates/cli/src/main.rs")]);
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks NAPI rebuild when napi crate is affected", () => {
    const result = scope([file("crates/napi/src/lib.rs")], [file("crates/napi/src/lib.rs")]);
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks both when shared crate is affected", () => {
    const result = scope(
      [file("crates/core/src/lib.rs"), file("crates/cli/src/main.rs"), file("crates/napi/src/lib.rs")],
      [file("crates/core/src/lib.rs")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(true);
  });

  it("rebuilds everything when Cargo.lock changes", () => {
    const result = scope([], [file("Cargo.lock")]);
    expect(result).toEqual({
      checkCrates: true,
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
      deploySite: false,
    });
  });

  it("marks build-cli when build-cli job is affected via annotation", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "build-cli")],
      [file(".github/actions/build-cli/action.yml")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks build-napi when build-napi job is affected via annotation", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/actions/build-napi/action.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("does NOT force-all when workflow file changes", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("triggers Homebrew update when CLI needs rebuild", () => {
    const result = scope([file("crates/cli/src/main.rs")], [file("crates/cli/src/main.rs")]);
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers npm publish when NAPI needs rebuild", () => {
    const result = scope([file("crates/napi/src/lib.rs")], [file("crates/napi/src/lib.rs")]);
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("marks check-crates when a leaf crate changes without affecting cli or napi", () => {
    const result = scope(
      [file("crates/nextest-soll/src/lib.rs")],
      [file("crates/nextest-soll/src/lib.rs")],
    );
    expect(result.checkCrates).toBe(true);
    expect(result.buildCli).toBe(false);
    expect(result.buildNapi).toBe(false);
  });

  it("marks check-crates when cli crate is affected", () => {
    const result = scope([file("crates/cli/src/main.rs")], [file("crates/cli/src/main.rs")]);
    expect(result.checkCrates).toBe(true);
    expect(result.buildCli).toBe(true);
  });

  it("returns all false when only docs change", () => {
    const result = scope([], [file("docs/README.md")]);
    expect(result).toEqual({
      checkCrates: false,
      buildCli: false,
      buildNapi: false,
      updateHomebrew: false,
      publishNpm: false,
      deploySite: false,
    });
  });

  it("handles check-packages job annotation triggering npm publish", () => {
    const result = scope([job(".github/workflows/ci.yml", "check-packages", ["scope", "build-napi"])], []);
    expect(result.publishNpm).toBe(true);
  });

  // Needs-backwards tracing
  it("triggers build-napi when packages/ change (check-packages needs build-napi)", () => {
    const result = scope(
      [file("packages/jest/src/index.ts")],
      [file("packages/jest/src/index.ts")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("triggers build-napi when check-packages annotation fires", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "check-packages", ["scope", "build-napi"])],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
  });

  it("triggers build-cli when publish-homebrew annotation fires", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "publish-homebrew", ["scope", "build-cli"])],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers full chain when publish-npm annotation fires", () => {
    const result = scope(
      [job(".github/workflows/ci.yml", "publish-npm", ["scope", "build-napi", "check-packages"])],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("works with empty needs graph (no backwards expansion)", () => {
    const result = determineScope(
      [file("packages/jest/src/index.ts")],
      [file("packages/jest/src/index.ts")],
      {},
    );
    // check-packages triggered but no needs expansion, so build-napi stays false
    expect(result.buildNapi).toBe(false);
    expect(result.buildCli).toBe(false);
  });

  it("marks site deploy when sites/landing/ is affected", () => {
    const result = scope(
      [file("sites/landing/content/docs/index.mdx")],
      [file("sites/landing/content/docs/index.mdx")],
    );
    expect(result.deploySite).toBe(true);
    expect(result.buildCli).toBe(false);
    expect(result.buildNapi).toBe(false);
  });

  it("marks site deploy when sites/landing/src changes", () => {
    const result = scope(
      [file("sites/landing/src/app/page.tsx")],
      [file("sites/landing/src/app/page.tsx")],
    );
    expect(result.deploySite).toBe(true);
  });

  it("does not mark site deploy when only Rust crates change", () => {
    const result = scope(
      [file("crates/core/src/lib.rs"), file("crates/cli/src/main.rs")],
      [file("crates/core/src/lib.rs")],
    );
    expect(result.deploySite).toBe(false);
  });

  it("does not mark site deploy on Cargo.lock change", () => {
    const result = scope([], [file("Cargo.lock")]);
    expect(result.deploySite).toBe(false);
  });
});

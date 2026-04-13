import { determineScope, expandNeeds, type AffectedFileEntry, type ScopeOutputs } from "../scope";

function file(path: string, annotations: Record<string, unknown> = {}): AffectedFileEntry {
  return { path, annotations };
}

function job(workflow: string, jobKey: string): AffectedFileEntry {
  return {
    path: `${workflow}#${jobKey}`,
    annotations: { "gha.job": { jobKey, workflow } },
  };
}

describe("expandNeeds", () => {
  it("returns input unchanged when jobs have no dependencies", () => {
    const result = expandNeeds(new Set(["build-cli"]));
    expect(result).toEqual(new Set(["build-cli"]));
  });

  it("adds build-napi when check-packages is triggered", () => {
    const result = expandNeeds(new Set(["check-packages"]));
    expect(result).toContain("check-packages");
    expect(result).toContain("build-napi");
  });

  it("adds transitive dependencies for publish-npm", () => {
    const result = expandNeeds(new Set(["publish-npm"]));
    expect(result).toContain("publish-npm");
    expect(result).toContain("check-packages");
    expect(result).toContain("build-napi");
  });

  it("adds build-cli when publish-homebrew is triggered", () => {
    const result = expandNeeds(new Set(["publish-homebrew"]));
    expect(result).toContain("publish-homebrew");
    expect(result).toContain("build-cli");
  });

  it("handles unknown jobs gracefully", () => {
    const result = expandNeeds(new Set(["unknown-job"]));
    expect(result).toEqual(new Set(["unknown-job"]));
  });
});

describe("determineScope", () => {
  it("marks CLI rebuild when cli crate is affected", () => {
    const result = determineScope([file("crates/cli/src/main.rs")], [file("crates/cli/src/main.rs")]);
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks NAPI rebuild when napi crate is affected", () => {
    const result = determineScope([file("crates/napi/src/lib.rs")], [file("crates/napi/src/lib.rs")]);
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks both when shared crate is affected", () => {
    const result = determineScope(
      [file("crates/core/src/lib.rs"), file("crates/cli/src/main.rs"), file("crates/napi/src/lib.rs")],
      [file("crates/core/src/lib.rs")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(true);
  });

  it("rebuilds everything when Cargo.lock changes", () => {
    const result = determineScope([], [file("Cargo.lock")]);
    expect(result).toEqual({ buildCli: true, buildNapi: true, updateHomebrew: true, publishNpm: true });
  });

  it("marks build-cli when build-cli job is affected via annotation", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-cli")],
      [file(".github/actions/build-cli/action.yml")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks build-napi when build-napi job is affected via annotation", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/actions/build-napi/action.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("does NOT force-all when workflow file changes", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "build-napi")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("triggers Homebrew update when CLI needs rebuild", () => {
    const result = determineScope([file("crates/cli/src/main.rs")], [file("crates/cli/src/main.rs")]);
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers npm publish when NAPI needs rebuild", () => {
    const result = determineScope([file("crates/napi/src/lib.rs")], [file("crates/napi/src/lib.rs")]);
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("returns all false when only docs change", () => {
    const result = determineScope([], [file("docs/README.md")]);
    expect(result).toEqual({ buildCli: false, buildNapi: false, updateHomebrew: false, publishNpm: false });
  });

  it("handles check-packages job annotation triggering npm publish", () => {
    const result = determineScope([job(".github/workflows/ci.yml", "check-packages")], []);
    expect(result.publishNpm).toBe(true);
  });

  // Needs-backwards tracing
  it("triggers build-napi when packages/ change (check-packages needs build-napi)", () => {
    const result = determineScope(
      [file("packages/jest/src/index.ts")],
      [file("packages/jest/src/index.ts")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("triggers build-napi when check-packages annotation fires", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "check-packages")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
  });

  it("triggers build-cli when publish-homebrew annotation fires", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "publish-homebrew")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers full chain when publish-npm annotation fires", () => {
    const result = determineScope(
      [job(".github/workflows/ci.yml", "publish-npm")],
      [file(".github/workflows/ci.yml")],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });
});

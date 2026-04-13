import { determineScope, type AffectedFileEntry, type ScopeOutputs } from "../scope";

function file(path: string, annotations: Record<string, unknown> = {}): AffectedFileEntry {
  return { path, annotations };
}

function job(workflow: string, jobKey: string): AffectedFileEntry {
  return {
    path: `${workflow}#${jobKey}`,
    annotations: { "gha.job": { jobKey, workflow } },
  };
}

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
});

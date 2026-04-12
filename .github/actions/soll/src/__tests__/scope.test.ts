import { determineScope, type ScopeOutputs } from "../scope";

describe("determineScope", () => {
  it("marks CLI rebuild when cli crate is affected", () => {
    const result = determineScope(
      ["crates/cli/src/main.rs"],
      ["crates/cli/src/main.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks NAPI rebuild when napi crate is affected", () => {
    const result = determineScope(
      ["crates/napi/src/lib.rs"],
      ["crates/napi/src/lib.rs"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks both when shared crate is affected", () => {
    const result = determineScope(
      ["crates/core/src/lib.rs", "crates/cli/src/main.rs", "crates/napi/src/lib.rs"],
      ["crates/core/src/lib.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(true);
  });

  it("rebuilds everything when ci.yml changes", () => {
    const result = determineScope([], [".github/workflows/ci.yml"]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("rebuilds everything when any workflow file changes", () => {
    const result = determineScope([], [".github/workflows/release.yml"]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("rebuilds everything when Cargo.lock changes", () => {
    const result = determineScope([], ["Cargo.lock"]);
    expect(result).toEqual({
      buildCli: true,
      buildNapi: true,
      updateHomebrew: true,
      publishNpm: true,
    });
  });

  it("marks CLI rebuild when build-cli action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/build-cli/src/index.ts"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.buildNapi).toBe(false);
  });

  it("marks CLI rebuild when soll action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/soll/src/index.ts"],
    );
    expect(result.buildCli).toBe(true);
  });

  it("marks NAPI rebuild when build-napi action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/build-napi/src/index.ts"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.buildCli).toBe(false);
  });

  it("marks Homebrew update when publish-homebrew action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/publish-homebrew/src/index.ts"],
    );
    expect(result.updateHomebrew).toBe(true);
  });

  it("marks npm publish when publish-npm action changes", () => {
    const result = determineScope(
      [],
      [".github/actions/publish-npm/src/index.ts"],
    );
    expect(result.publishNpm).toBe(true);
  });

  it("triggers Homebrew update when CLI needs rebuild", () => {
    const result = determineScope(
      ["crates/cli/src/main.rs"],
      ["crates/cli/src/main.rs"],
    );
    expect(result.buildCli).toBe(true);
    expect(result.updateHomebrew).toBe(true);
  });

  it("triggers npm publish when NAPI needs rebuild", () => {
    const result = determineScope(
      ["crates/napi/src/lib.rs"],
      ["crates/napi/src/lib.rs"],
    );
    expect(result.buildNapi).toBe(true);
    expect(result.publishNpm).toBe(true);
  });

  it("returns all false when only docs change", () => {
    const result = determineScope([], ["docs/README.md"]);
    expect(result).toEqual({
      buildCli: false,
      buildNapi: false,
      updateHomebrew: false,
      publishNpm: false,
    });
  });
});

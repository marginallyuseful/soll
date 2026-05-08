import { describe, test, expect, beforeEach } from "bun:test";
import { resolve } from "node:path";
import { getEntryForFile, _resetState } from "../graph.ts";

const FIXTURE_ROOT = resolve(import.meta.dirname, "../../__fixtures__/basic");
const INDEX = resolve(FIXTURE_ROOT, "src/index.ts");
const HELPER = resolve(FIXTURE_ROOT, "src/helper.ts");
// Root-relative paths the rule helper should produce. `getGitRoot` walks up
// from the fixture file to the soll repo root, so `entry.path` is the path
// from the soll repo to the fixture source — not from the fixture to its src.
const INDEX_REL = "packages/eslint-plugin/__fixtures__/basic/src/index.ts";
const HELPER_REL = "packages/eslint-plugin/__fixtures__/basic/src/helper.ts";
// `/tmp` has no `.git` ancestor on macOS/Linux, so `getGitRoot` throws and
// the helper should return null without trying to consult Soll.
const OUTSIDE = "/tmp/__soll_eslint_plugin_outside__.ts";

describe("getEntryForFile", () => {
  beforeEach(() => _resetState());

  test("returns the entry for a file inside the workspace", () => {
    const entry = getEntryForFile(INDEX);
    expect(entry).not.toBeNull();
    expect(entry?.path).toBe(INDEX_REL);
    expect(entry?.imports.map((e) => e.rawSpecifier)).toEqual(["./helper.ts", "./util.ts"]);
  });

  test("returns the entry for a sibling file via cached instance", () => {
    getEntryForFile(INDEX);
    const entry = getEntryForFile(HELPER);
    expect(entry?.path).toBe(HELPER_REL);
  });

  test("returns null for a file outside any git root or with no Soll match", () => {
    const entry = getEntryForFile(OUTSIDE);
    expect(entry).toBeNull();
  });
});

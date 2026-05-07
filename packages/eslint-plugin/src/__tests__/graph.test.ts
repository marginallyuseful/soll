import { describe, test, expect, beforeEach } from "bun:test";
import { resolve } from "node:path";
import "./_fixtures.ts";
import { getEntryForFile, _resetState } from "../graph.ts";

const FIXTURE_ROOT = resolve(import.meta.dirname, "../../__fixtures__/basic");
const INDEX = resolve(FIXTURE_ROOT, "src/index.ts");
const HELPER = resolve(FIXTURE_ROOT, "src/helper.ts");
// `/tmp` has no `.git` ancestor on macOS/Linux, so `getGitRoot` throws and
// the helper should return null without trying to consult Soll.
const OUTSIDE = "/tmp/__soll_eslint_plugin_outside__.ts";

describe("getEntryForFile", () => {
  beforeEach(() => _resetState());

  test("returns the entry for a file inside the workspace", () => {
    const entry = getEntryForFile(INDEX);
    expect(entry).not.toBeNull();
    expect(entry?.path).toBe("src/index.ts");
    expect(entry?.imports.map((e) => e.rawSpecifier)).toEqual(["./helper.ts", "./util.ts"]);
  });

  test("returns the entry for a sibling file via cached instance", () => {
    getEntryForFile(INDEX);
    const entry = getEntryForFile(HELPER);
    expect(entry?.path).toBe("src/helper.ts");
  });

  test("returns null for a file outside any git root or with no Soll match", () => {
    const entry = getEntryForFile(OUTSIDE);
    expect(entry).toBeNull();
  });
});

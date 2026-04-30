import { describe, it, expect } from "bun:test";
import { planCleanup, type PrInfo, type FormulaRef, type ReleaseRef } from "../lib/plan";

const f = (n: number): FormulaRef => ({ path: `Formula/soll-pr-${n}.rb`, prNumber: n });
const r = (n: number, sha: string, id = n * 100): ReleaseRef => ({
  id,
  tag: `pr-${n}-${sha}`,
  prNumber: n,
  shortSha: sha,
});
const open = (n: number, recents: string[]): PrInfo => ({
  number: n,
  state: "open",
  recentShortShas: recents,
});
const closed = (n: number): PrInfo => ({ number: n, state: "closed", recentShortShas: [] });

describe("planCleanup — cleanup-homebrew-tap planner", () => {
  it("keeps formulae and recent releases for open PRs", () => {
    const plan = planCleanup({
      formulas: [f(1), f(2)],
      releases: [r(1, "aaaaaaaa"), r(1, "bbbbbbbb"), r(2, "cccccccc")],
      prs: new Map([
        [1, open(1, ["aaaaaaaa", "bbbbbbbb"])],
        [2, open(2, ["cccccccc"])],
      ]),
    });
    expect(plan.deleteFormulas).toEqual([]);
    expect(plan.deleteReleases).toEqual([]);
    expect(plan.keptFormulas).toBe(2);
    expect(plan.keptReleases).toBe(3);
  });

  it("deletes stale releases on open PRs while keeping the formula", () => {
    const plan = planCleanup({
      formulas: [f(1)],
      releases: [
        r(1, "aaaaaaaa"), // recent → keep
        r(1, "bbbbbbbb"), // recent → keep
        r(1, "cccccccc"), // not in recents → delete
        r(1, "dddddddd"), // not in recents → delete
      ],
      prs: new Map([[1, open(1, ["aaaaaaaa", "bbbbbbbb"])]]),
    });
    expect(plan.deleteFormulas).toEqual([]);
    expect(plan.keptFormulas).toBe(1);
    expect(plan.deleteReleases.map((d) => [d.ref.shortSha, d.reason])).toEqual([
      ["cccccccc", "stale-commit"],
      ["dddddddd", "stale-commit"],
    ]);
    expect(plan.keptReleases).toBe(2);
  });

  it("deletes formula and all releases when PR is closed", () => {
    const plan = planCleanup({
      formulas: [f(7)],
      releases: [r(7, "aaaaaaaa"), r(7, "bbbbbbbb")],
      prs: new Map([[7, closed(7)]]),
    });
    expect(plan.deleteFormulas).toEqual([{ ref: f(7), reason: "pr-closed" }]);
    expect(plan.deleteReleases.map((d) => [d.ref.shortSha, d.reason])).toEqual([
      ["aaaaaaaa", "pr-closed"],
      ["bbbbbbbb", "pr-closed"],
    ]);
  });

  it("deletes orphan formula/releases whose PR is missing entirely", () => {
    const plan = planCleanup({
      formulas: [f(99)],
      releases: [r(99, "deadbeef")],
      prs: new Map(),
    });
    expect(plan.deleteFormulas).toEqual([{ ref: f(99), reason: "pr-not-found" }]);
    expect(plan.deleteReleases.map((d) => d.reason)).toEqual(["pr-not-found"]);
  });

  it("restrictToPrs scopes pruning to the listed PR numbers", () => {
    const plan = planCleanup({
      formulas: [f(1), f(2)],
      releases: [r(1, "aaaaaaaa"), r(2, "bbbbbbbb")],
      prs: new Map([
        [1, closed(1)],
        [2, closed(2)],
      ]),
      restrictToPrs: new Set([1]),
    });
    // Only PR #1 artifacts are touched; PR #2 left alone (not even counted).
    expect(plan.deleteFormulas.map((d) => d.ref.prNumber)).toEqual([1]);
    expect(plan.deleteReleases.map((d) => d.ref.prNumber)).toEqual([1]);
    expect(plan.keptFormulas).toBe(0);
    expect(plan.keptReleases).toBe(0);
  });

  it("mixes closed and open PRs in one pass", () => {
    const plan = planCleanup({
      formulas: [f(1), f(2), f(3)],
      releases: [
        r(1, "11111111"),
        r(2, "22222222"),
        r(2, "22220000"), // stale
        r(3, "33333333"),
      ],
      prs: new Map([
        [1, closed(1)],
        [2, open(2, ["22222222"])],
        [3, open(3, ["33333333"])],
      ]),
    });
    expect(plan.deleteFormulas.map((d) => d.ref.prNumber)).toEqual([1]);
    expect(plan.deleteReleases.map((d) => [d.ref.prNumber, d.ref.shortSha, d.reason])).toEqual([
      [1, "11111111", "pr-closed"],
      [2, "22220000", "stale-commit"],
    ]);
    expect(plan.keptFormulas).toBe(2); // PRs 2 and 3 both open
    expect(plan.keptReleases).toBe(2); // PR 2 recent + PR 3 recent
  });
});

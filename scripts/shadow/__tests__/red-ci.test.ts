/**
 * Tests for the red-CI backtest driver's pure sharding logic.
 *
 * The live reproduction (git fetch + pnpm install + vitest + soll) is Linux-only
 * and operator/CI-driven; only the deterministic shard partitioning is unit-tested.
 */

import { describe, expect, test } from "bun:test";
import { shardCandidates } from "../red-ci.ts";

describe("shardCandidates", () => {
  const ids = ["a", "b", "c", "d", "e", "f", "g"];

  test("round-robin partition covers every candidate exactly once across shards", () => {
    const total = 3;
    const union = [0, 1, 2].flatMap((i) => shardCandidates(ids, i, total));
    expect(union.sort()).toEqual([...ids].sort());
  });

  test("shards are disjoint", () => {
    const total = 3;
    const s0 = new Set(shardCandidates(ids, 0, total));
    const s1 = new Set(shardCandidates(ids, 1, total));
    const s2 = new Set(shardCandidates(ids, 2, total));
    for (const x of s0) expect(s1.has(x) || s2.has(x)).toBe(false);
    for (const x of s1) expect(s2.has(x)).toBe(false);
  });

  test("round-robin spreads adjacent (date-ordered) candidates across shards", () => {
    expect(shardCandidates(ids, 0, 3)).toEqual(["a", "d", "g"]);
    expect(shardCandidates(ids, 1, 3)).toEqual(["b", "e"]);
    expect(shardCandidates(ids, 2, 3)).toEqual(["c", "f"]);
  });

  test("total of 1 returns everything", () => {
    expect(shardCandidates(ids, 0, 1)).toEqual(ids);
  });

  test("more shards than candidates yields empty tail shards", () => {
    expect(shardCandidates(["x", "y"], 2, 5)).toEqual([]);
  });
});

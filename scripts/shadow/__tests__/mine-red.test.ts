/**
 * Tests for red-CI commit miner (SHADOW-006).
 *
 * Focus: selectRedCandidates pure logic — filter failures, match test/CI workflow patterns,
 * deduplicate by headSha (first wins), sort output by headSha.
 * The live `gh run list` invocation is operator-driven in SHADOW-009.
 */

import { describe, test, expect } from "bun:test";
import { selectRedCandidates, type GhRun, type RedCandidate } from "../mine-red.ts";

describe("selectRedCandidates", () => {
  test("keeps failing test/CI runs", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "unit-tests",
        displayTitle: "PR #43",
      },
    ];

    const result = selectRedCandidates(runs);

    expect(result).toEqual([
      { runId: 1, headSha: "abc123", workflow: "CI" },
      { runId: 2, headSha: "def456", workflow: "unit-tests" },
    ]);
  });

  test("drops successful runs", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "success",
        workflowName: "CI",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "test",
        displayTitle: "PR #43",
      },
    ];

    const result = selectRedCandidates(runs);

    expect(result).toEqual([{ runId: 2, headSha: "def456", workflow: "test" }]);
  });

  test("drops failing runs with non-test workflow names", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "failure",
        workflowName: "deploy",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "lint-docs",
        displayTitle: "PR #43",
      },
      {
        databaseId: 3,
        headSha: "ghi789",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "PR #44",
      },
    ];

    const result = selectRedCandidates(runs);

    expect(result).toEqual([{ runId: 3, headSha: "ghi789", workflow: "CI" }]);
  });

  test("matches workflow pattern case-insensitively", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "failure",
        workflowName: "Test Suite",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "UNIT",
        displayTitle: "PR #43",
      },
      {
        databaseId: 3,
        headSha: "ghi789",
        conclusion: "failure",
        workflowName: "E2E Tests",
        displayTitle: "PR #44",
      },
    ];

    const result = selectRedCandidates(runs);

    expect(result).toEqual([
      { runId: 1, headSha: "abc123", workflow: "Test Suite" },
      { runId: 2, headSha: "def456", workflow: "UNIT" },
      { runId: 3, headSha: "ghi789", workflow: "E2E Tests" },
    ]);
  });

  test("deduplicates by headSha - first occurrence wins", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "abc123",
        conclusion: "failure",
        workflowName: "unit-tests",
        displayTitle: "PR #42",
      },
      {
        databaseId: 3,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "test",
        displayTitle: "PR #43",
      },
    ];

    const result = selectRedCandidates(runs);

    // First occurrence (runId: 1) wins for abc123
    expect(result).toEqual([
      { runId: 1, headSha: "abc123", workflow: "CI" },
      { runId: 3, headSha: "def456", workflow: "test" },
    ]);
  });

  test("returns output sorted by headSha", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "zzz999",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "aaa111",
        conclusion: "failure",
        workflowName: "test",
        displayTitle: "PR #43",
      },
      {
        databaseId: 3,
        headSha: "mmm555",
        conclusion: "failure",
        workflowName: "check",
        displayTitle: "PR #44",
      },
    ];

    const result = selectRedCandidates(runs);

    expect(result).toEqual([
      { runId: 2, headSha: "aaa111", workflow: "test" },
      { runId: 3, headSha: "mmm555", workflow: "check" },
      { runId: 1, headSha: "zzz999", workflow: "CI" },
    ]);
  });

  test("explicit workflow name matches ONLY that workflow (trpc's 'main')", () => {
    // trpc's test suite runs in a workflow literally named "main", which the
    // default /test|ci|check|unit|e2e/ pattern misses. Worse, its lint workflow
    // "autofix.ci" spuriously matches /ci/. An explicit per-repo workflow name
    // must select exactly that workflow (case-insensitive) and nothing else.
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "aaa",
        conclusion: "failure",
        workflowName: "main",
        displayTitle: "",
      },
      {
        databaseId: 2,
        headSha: "bbb",
        conclusion: "failure",
        workflowName: "autofix.ci",
        displayTitle: "",
      },
      {
        databaseId: 3,
        headSha: "ccc",
        conclusion: "failure",
        workflowName: "CodeQL",
        displayTitle: "",
      },
    ];

    const result = selectRedCandidates(runs, { workflow: "main" });

    expect(result).toEqual([{ runId: 1, headSha: "aaa", workflow: "main" }]);
  });

  test("returns empty array for empty input", () => {
    const runs: GhRun[] = [];
    const result = selectRedCandidates(runs);
    expect(result).toEqual([]);
  });

  test("returns empty array when no runs match criteria", () => {
    const runs: GhRun[] = [
      {
        databaseId: 1,
        headSha: "abc123",
        conclusion: "success",
        workflowName: "CI",
        displayTitle: "PR #42",
      },
      {
        databaseId: 2,
        headSha: "def456",
        conclusion: "failure",
        workflowName: "deploy",
        displayTitle: "PR #43",
      },
    ];

    const result = selectRedCandidates(runs);
    expect(result).toEqual([]);
  });

  test("first-wins property: input order beats sorted order for duplicates", () => {
    // runId 100 appears FIRST in input but would be LAST if sorted by databaseId.
    // A buggy sort-then-dedup (or a stray secondary sort key) would wrongly pick runId 1.
    const runs: GhRun[] = [
      {
        databaseId: 100,
        headSha: "duplicate",
        conclusion: "failure",
        workflowName: "test",
        displayTitle: "Later run",
      },
      {
        databaseId: 50,
        headSha: "other",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "Middle",
      },
      {
        databaseId: 1,
        headSha: "duplicate",
        conclusion: "failure",
        workflowName: "unit-tests",
        displayTitle: "Earlier by ID",
      },
    ];
    const result = selectRedCandidates(runs);
    // "duplicate" -> runId 100 (first in INPUT order); output sorted by headSha so "duplicate" < "other".
    expect(result).toEqual([
      { runId: 100, headSha: "duplicate", workflow: "test" },
      { runId: 50, headSha: "other", workflow: "CI" },
    ]);
  });

  test("comprehensive integration - all filters and deduplication", () => {
    const runs: GhRun[] = [
      // Should be included (failure + test workflow), first for sha1
      {
        databaseId: 1,
        headSha: "sha1",
        conclusion: "failure",
        workflowName: "CI",
        displayTitle: "PR #1",
      },
      // Should be dropped (success)
      {
        databaseId: 2,
        headSha: "sha2",
        conclusion: "success",
        workflowName: "test",
        displayTitle: "PR #2",
      },
      // Should be dropped (failure but non-test workflow)
      {
        databaseId: 3,
        headSha: "sha3",
        conclusion: "failure",
        workflowName: "deploy",
        displayTitle: "PR #3",
      },
      // Should be included (failure + test workflow)
      {
        databaseId: 4,
        headSha: "sha4",
        conclusion: "failure",
        workflowName: "e2e",
        displayTitle: "PR #4",
      },
      // Should be dropped (duplicate sha1, first by INPUT order wins)
      {
        databaseId: 5,
        headSha: "sha1",
        conclusion: "failure",
        workflowName: "unit",
        displayTitle: "PR #5",
      },
      // Should be included (failure + check workflow)
      {
        databaseId: 6,
        headSha: "sha0",
        conclusion: "failure",
        workflowName: "check",
        displayTitle: "PR #6",
      },
    ];

    const result = selectRedCandidates(runs);

    // Output sorted by headSha
    expect(result).toEqual([
      { runId: 6, headSha: "sha0", workflow: "check" },
      { runId: 1, headSha: "sha1", workflow: "CI" },
      { runId: 4, headSha: "sha4", workflow: "e2e" },
    ]);
  });
});

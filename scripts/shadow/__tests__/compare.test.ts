import { describe, expect, test } from "bun:test";
import { compareSelection } from "../compare";

describe("compareSelection", () => {
  test("sound case: selected is superset of flips", () => {
    const input = {
      selected: ["test-a", "test-b", "test-c", "test-d"],
      flips: ["test-a", "test-c"],
      totalTests: 10,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(true);
    expect(result.misses).toEqual([]);
    expect(result.prunedFraction).toBe(0.6);
  });

  test("under-selection case: flip missing from selected", () => {
    const input = {
      selected: ["test-a", "test-b"],
      flips: ["test-a", "test-c", "test-d"],
      totalTests: 10,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(false);
    expect(result.misses).toEqual(["test-c", "test-d"]);
    expect(result.prunedFraction).toBe(0.8);
  });

  test("full selection: zero pruning", () => {
    const input = {
      selected: ["test-a", "test-b", "test-c"],
      flips: ["test-a"],
      totalTests: 3,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(true);
    expect(result.misses).toEqual([]);
    expect(result.prunedFraction).toBe(0);
  });

  test("pruning math: 50/200 selected yields 0.75 fraction", () => {
    const input = {
      selected: Array.from({ length: 50 }, (_, i) => `test-${i}`),
      flips: ["test-0", "test-10", "test-20"],
      totalTests: 200,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(true);
    expect(result.prunedFraction).toBe(0.75);
  });

  test("invariant violation: selected.length > totalTests throws", () => {
    const input = {
      selected: ["test-a", "test-b", "test-c"],
      flips: ["test-a"],
      totalTests: 2,
    };

    expect(() => compareSelection(input)).toThrow(
      "Invariant violation: selected count (3) exceeds total tests (2)",
    );
  });

  test("zero total tests: prunedFraction is zero", () => {
    const input = {
      selected: [],
      flips: [],
      totalTests: 0,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(true);
    expect(result.misses).toEqual([]);
    expect(result.prunedFraction).toBe(0);
  });

  test("misses are sorted and deduped", () => {
    const input = {
      selected: ["test-a"],
      flips: ["test-c", "test-b", "test-d", "test-b", "test-c"],
      totalTests: 10,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(false);
    expect(result.misses).toEqual(["test-b", "test-c", "test-d"]);
  });

  test("duplicate selected ids: dedupe before count", () => {
    const input = {
      selected: ["test-a", "test-b", "test-a", "test-b"],
      flips: ["test-a", "test-b"],
      totalTests: 10,
    };

    const result = compareSelection(input);

    expect(result.sound).toBe(true);
    expect(result.misses).toEqual([]);
    expect(result.prunedFraction).toBe(0.8);
  });

  test("duplicate selected ids do not trip invariant check", () => {
    const input = {
      selected: ["test-a", "test-b", "test-a"],
      flips: ["test-a"],
      totalTests: 2,
    };

    const result = compareSelection(input);
    expect(result.sound).toBe(true);
  });

  test("duplicate selected ids can trip invariant if deduped count still exceeds", () => {
    const input = {
      selected: ["test-a", "test-b", "test-c", "test-a"],
      flips: [],
      totalTests: 2,
    };

    expect(() => compareSelection(input)).toThrow(
      "Invariant violation: selected count (3) exceeds total tests (2)",
    );
  });

  test("complete under-selection: empty selected with flips is unsound", () => {
    const result = compareSelection({
      selected: [],
      flips: ["test-a", "test-b"],
      totalTests: 10,
    });
    expect(result.sound).toBe(false);
    expect(result.misses).toEqual(["test-a", "test-b"]);
    expect(result.prunedFraction).toBe(1.0);
  });

  test("vacuous soundness: no flips with selected is sound, shows pruning", () => {
    const result = compareSelection({
      selected: ["test-a", "test-b"],
      flips: [],
      totalTests: 10,
    });
    expect(result.sound).toBe(true);
    expect(result.misses).toEqual([]);
    expect(result.prunedFraction).toBe(0.8);
  });

  test("phantom flip id not in selected is a miss, not an error", () => {
    const result = compareSelection({
      selected: ["test-a"],
      flips: ["phantom"],
      totalTests: 5,
    });
    expect(result.sound).toBe(false);
    expect(result.misses).toEqual(["phantom"]);
  });
});

import { describe, expect, test } from "bun:test";
import { aggregate, validateReport } from "../aggregate.ts";
import type { ChangeRecord } from "../types.ts";
import type { RepoMeta } from "../aggregate.ts";

describe("aggregate", () => {
  test("counts total misses as records where sound === false", () => {
    const records: ChangeRecord[] = [
      {
        repo: "test-repo",
        changeId: "commit1",
        source: "replay",
        selected: ["test1"],
        flips: ["test1"],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.9,
      },
      {
        repo: "test-repo",
        changeId: "commit2",
        source: "replay",
        selected: ["test1"],
        flips: ["test1", "test2"],
        totalTests: 10,
        sound: false,
        misses: ["test2"],
        prunedFraction: 0.9,
      },
      {
        repo: "test-repo",
        changeId: "commit3",
        source: "replay",
        selected: [],
        flips: ["test3"],
        totalTests: 10,
        sound: false,
        misses: ["test3"],
        prunedFraction: 1.0,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "test-repo", messy: true }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.totalMisses).toBe(2);
  });

  test("sound record contributes no miss", () => {
    const records: ChangeRecord[] = [
      {
        repo: "repo-a",
        changeId: "commit1",
        source: "replay",
        selected: ["test1", "test2"],
        flips: ["test1"],
        totalTests: 5,
        sound: true,
        misses: [],
        prunedFraction: 0.6,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "repo-a", messy: false }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.totalMisses).toBe(0);
    expect(report.misses).toEqual([]);
  });

  test("unsound record with tag becomes TaggedMiss with that tag", () => {
    const records: ChangeRecord[] = [
      {
        repo: "repo-b",
        changeId: "commit2",
        source: "replay",
        selected: ["test1"],
        flips: ["test1", "test2"],
        totalTests: 10,
        sound: false,
        misses: ["test2"],
        prunedFraction: 0.9,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "repo-b", messy: true }];
    const tags = {
      "repo-b:commit2": "resolver-gap" as const,
    };

    const report = aggregate(records, repos, tags);

    expect(report.totalMisses).toBe(1);
    expect(report.misses).toEqual([
      {
        repo: "repo-b",
        changeId: "commit2",
        testIds: ["test2"],
        tag: "resolver-gap",
      },
    ]);
  });

  test("unsound record without tag gets untagged tag", () => {
    const records: ChangeRecord[] = [
      {
        repo: "repo-c",
        changeId: "commit3",
        source: "replay",
        selected: [],
        flips: ["test3"],
        totalTests: 10,
        sound: false,
        misses: ["test3"],
        prunedFraction: 1.0,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "repo-c", messy: true }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.totalMisses).toBe(1);
    expect(report.misses).toEqual([
      {
        repo: "repo-c",
        changeId: "commit3",
        testIds: ["test3"],
        tag: "untagged",
      },
    ]);
  });

  test("medianPruningMessy computed over messy repos only", () => {
    const records: ChangeRecord[] = [
      {
        repo: "messy-repo",
        changeId: "c1",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.5,
      },
      {
        repo: "messy-repo",
        changeId: "c2",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.6,
      },
      {
        repo: "messy-repo",
        changeId: "c3",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.7,
      },
      {
        repo: "clean-repo",
        changeId: "c4",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.9,
      },
      {
        repo: "clean-repo",
        changeId: "c5",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.95,
      },
    ];

    const repos: RepoMeta[] = [
      { repo: "messy-repo", messy: true },
      { repo: "clean-repo", messy: false },
    ];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.medianPruningMessy).toBe(0.6);
  });

  test("perRepoPruning includes both messy and clean repos", () => {
    const records: ChangeRecord[] = [
      {
        repo: "messy-repo",
        changeId: "c1",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.5,
      },
      {
        repo: "messy-repo",
        changeId: "c2",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.7,
      },
      {
        repo: "clean-repo",
        changeId: "c3",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.9,
      },
    ];

    const repos: RepoMeta[] = [
      { repo: "messy-repo", messy: true },
      { repo: "clean-repo", messy: false },
    ];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.perRepoPruning).toEqual([
      { repo: "clean-repo", messy: false, median: 0.9, n: 1 },
      { repo: "messy-repo", messy: true, median: 0.6, n: 2 },
    ]);
  });

  test("median computation with even count averages middle two values", () => {
    const records: ChangeRecord[] = [
      {
        repo: "repo-a",
        changeId: "c1",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.4,
      },
      {
        repo: "repo-a",
        changeId: "c2",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.5,
      },
      {
        repo: "repo-a",
        changeId: "c3",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.6,
      },
      {
        repo: "repo-a",
        changeId: "c4",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.7,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "repo-a", messy: true }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.medianPruningMessy).toBe(0.55);
    expect(report.perRepoPruning[0].median).toBe(0.55);
  });

  test("median computation with odd count picks middle value", () => {
    const records: ChangeRecord[] = [
      {
        repo: "repo-b",
        changeId: "c1",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.3,
      },
      {
        repo: "repo-b",
        changeId: "c2",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.5,
      },
      {
        repo: "repo-b",
        changeId: "c3",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.7,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "repo-b", messy: false }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.perRepoPruning[0].median).toBe(0.5);
  });

  test("repo with no records has median NaN and n 0", () => {
    const records: ChangeRecord[] = [];

    const repos: RepoMeta[] = [{ repo: "empty-repo", messy: true }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(report.perRepoPruning).toEqual([
      { repo: "empty-repo", messy: true, median: NaN, n: 0 },
    ]);
    expect(Number.isNaN(report.medianPruningMessy)).toBe(true);
  });

  test("no messy repos yields NaN medianPruningMessy", () => {
    const records: ChangeRecord[] = [
      {
        repo: "clean-repo",
        changeId: "c1",
        source: "replay",
        selected: [],
        flips: [],
        totalTests: 10,
        sound: true,
        misses: [],
        prunedFraction: 0.8,
      },
    ];

    const repos: RepoMeta[] = [{ repo: "clean-repo", messy: false }];
    const tags = {};

    const report = aggregate(records, repos, tags);

    expect(Number.isNaN(report.medianPruningMessy)).toBe(true);
  });
});

describe("validateReport", () => {
  test("returns empty array for valid report", () => {
    const report = {
      totalMisses: 1,
      misses: [
        {
          repo: "repo-a",
          changeId: "c1",
          testIds: ["test1"],
          tag: "resolver-gap" as const,
        },
      ],
      medianPruningMessy: 0.7,
      perRepoPruning: [
        { repo: "repo-a", messy: true, median: 0.7, n: 1 },
      ],
    };

    const problems = validateReport(report);

    expect(problems).toEqual([]);
  });

  test("flags untagged misses", () => {
    const report = {
      totalMisses: 2,
      misses: [
        {
          repo: "repo-a",
          changeId: "c1",
          testIds: ["test1"],
          tag: "untagged" as const,
        },
        {
          repo: "repo-b",
          changeId: "c2",
          testIds: ["test2"],
          tag: "resolver-gap" as const,
        },
        {
          repo: "repo-c",
          changeId: "c3",
          testIds: ["test3"],
          tag: "untagged" as const,
        },
      ],
      medianPruningMessy: 0.5,
      perRepoPruning: [
        { repo: "repo-a", messy: true, median: 0.5, n: 1 },
      ],
    };

    const problems = validateReport(report);

    expect(problems).toContain("Untagged miss: repo-a:c1");
    expect(problems).toContain("Untagged miss: repo-c:c3");
    expect(problems).toHaveLength(2);
  });

  test("flags NaN medianPruningMessy", () => {
    const report = {
      totalMisses: 0,
      misses: [],
      medianPruningMessy: NaN,
      perRepoPruning: [
        { repo: "repo-a", messy: false, median: 0.5, n: 1 },
      ],
    };

    const problems = validateReport(report);

    expect(problems).toContain(
      "No messy repo data: medianPruningMessy is NaN"
    );
  });

  test("flags empty perRepoPruning", () => {
    const report = {
      totalMisses: 0,
      misses: [],
      medianPruningMessy: 0.5,
      perRepoPruning: [],
    };

    const problems = validateReport(report);

    expect(problems).toContain("No per-repo pruning data");
  });

  test("reports multiple problems", () => {
    const report = {
      totalMisses: 1,
      misses: [
        {
          repo: "repo-a",
          changeId: "c1",
          testIds: ["test1"],
          tag: "untagged" as const,
        },
      ],
      medianPruningMessy: NaN,
      perRepoPruning: [],
    };

    const problems = validateReport(report);

    expect(problems).toContain("Untagged miss: repo-a:c1");
    expect(problems).toContain("No messy repo data: medianPruningMessy is NaN");
    expect(problems).toContain("No per-repo pruning data");
    expect(problems).toHaveLength(3);
  });
});

import { describe, expect, test } from "bun:test";
import { resolveSetup, REPOS } from "../repos.ts";
import type { RepoConfig, TestSetupEra } from "../repos.ts";

describe("resolveSetup", () => {
  const baseConfig: RepoConfig = {
    name: "test-repo",
    url: "https://example.com/repo.git",
    commit: "0000000000000000000000000000000000000000",
    messy: true,
    reportFormat: "junit",
    suiteCommand: "npm test",
    reportGlob: "report.xml",
    testFileGlob: "src/**/*.test.ts",
    sources: ["replay"],
  };

  test("returns top-level config when repo has no priorEras", () => {
    const result = resolveSetup(baseConfig, "2023-05-01T10:00:00Z");

    expect(result.suiteCommand).toBe("npm test");
    expect(result.reportGlob).toBe("report.xml");
    expect(result.testFileGlob).toBe("src/**/*.test.ts");
    expect(result.reportFormat).toBe("junit");
  });

  test("returns top-level config when commit date is after all eras", () => {
    const repoWithEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const result = resolveSetup(repoWithEras, "2023-05-01T10:00:00Z");

    expect(result.suiteCommand).toBe("npm test");
    expect(result.reportGlob).toBe("report.xml");
    expect(result.testFileGlob).toBe("src/**/*.test.ts");
    expect(result.reportFormat).toBe("junit");
  });

  test("returns era config when commit date is before era's until", () => {
    const repoWithEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const result = resolveSetup(repoWithEras, "2022-12-31T23:59:59Z");

    expect(result.suiteCommand).toBe("jest");
    expect(result.reportGlob).toBe("jest-report.xml");
    expect(result.testFileGlob).toBe("test/**/*.test.ts");
    expect(result.reportFormat).toBe("junit");
  });

  test("picks correct era when multiple priorEras exist", () => {
    const repoWithMultipleEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest-old",
          until: "2021-01-01",
          suiteCommand: "jest-old",
          reportGlob: "old-report.xml",
          testFileGlob: "old/**/*.test.ts",
          reportFormat: "junit",
        },
        {
          name: "jest-new",
          until: "2023-01-01",
          suiteCommand: "jest-new",
          reportGlob: "new-report.xml",
          testFileGlob: "new/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const result1 = resolveSetup(repoWithMultipleEras, "2020-12-31T23:59:59Z");
    expect(result1.suiteCommand).toBe("jest-old");
    expect(result1.reportGlob).toBe("old-report.xml");
    expect(result1.testFileGlob).toBe("old/**/*.test.ts");

    const result2 = resolveSetup(repoWithMultipleEras, "2022-06-15T12:00:00Z");
    expect(result2.suiteCommand).toBe("jest-new");
    expect(result2.reportGlob).toBe("new-report.xml");
    expect(result2.testFileGlob).toBe("new/**/*.test.ts");

    const result3 = resolveSetup(repoWithMultipleEras, "2023-05-01T10:00:00Z");
    expect(result3.suiteCommand).toBe("npm test");
    expect(result3.reportGlob).toBe("report.xml");
    expect(result3.testFileGlob).toBe("src/**/*.test.ts");
  });

  test("boundary: commit exactly at era's until uses next era", () => {
    const repoWithEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const result = resolveSetup(repoWithEras, "2023-01-01T00:00:00Z");

    expect(result.suiteCommand).toBe("npm test");
    expect(result.reportGlob).toBe("report.xml");
  });

  test("does not mutate input config", () => {
    const repoWithEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const originalPriorEras = repoWithEras.priorEras;

    resolveSetup(repoWithEras, "2022-12-31T23:59:59Z");

    expect(repoWithEras.priorEras).toBe(originalPriorEras);
    expect(repoWithEras.priorEras).toHaveLength(1);
    expect(repoWithEras.priorEras![0].name).toBe("jest");
  });

  test("handles ISO 8601 dates with different formats", () => {
    const repoWithEras: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    const result1 = resolveSetup(repoWithEras, "2022-12-31T23:00:00+01:00");
    expect(result1.suiteCommand).toBe("jest");

    const result2 = resolveSetup(repoWithEras, "2022-12-31T23:00:00Z");
    expect(result2.suiteCommand).toBe("jest");

    const result3 = resolveSetup(repoWithEras, "2022-12-31T23:00:00");
    expect(result3.suiteCommand).toBe("jest");
  });

  test("returns reportBaseDir from priorEra when commit date matches", () => {
    const repoWithEraBaseDir: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest-in-package",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
          reportBaseDir: "packages/server",
        },
      ],
    };

    const result = resolveSetup(repoWithEraBaseDir, "2022-12-31T23:59:59Z");

    expect(result.suiteCommand).toBe("jest");
    expect(result.reportBaseDir).toBe("packages/server");
  });

  test("returns undefined reportBaseDir for top-level config", () => {
    const result = resolveSetup(baseConfig, "2023-05-01T10:00:00Z");

    expect(result.reportBaseDir).toBeUndefined();
  });

  describe("trpc registry: three tooling eras", () => {
    const trpc = REPOS.find((r) => r.name === "trpc")!;

    test("pre-pnpm commits (2021) resolve to the yarn-jest era, NOT a pnpm command", () => {
      // trpc used yarn.lock until 2022-09-24; running pnpm install against a
      // yarn workspace would fail. A 2021 commit must resolve to the yarn era.
      const result = resolveSetup(trpc, "2021-09-01T00:44:53+02:00");
      expect(result.suiteCommand).toContain("yarn");
      expect(result.suiteCommand).not.toContain("pnpm");
      // jest emits paths relative to packages/server (jest.config rootDir '../').
      expect(result.reportBaseDir).toBe("packages/server");
      expect(result.reportFormat).toBe("junit");
    });

    test("pnpm+jest commits (late 2022) resolve to the pnpm-jest era", () => {
      const result = resolveSetup(trpc, "2022-11-04T10:11:39+01:00");
      expect(result.suiteCommand).toContain("pnpm");
      expect(result.suiteCommand).toContain("jest");
      expect(result.suiteCommand).not.toContain("vitest");
      expect(result.reportBaseDir).toBe("packages/server");
    });

    test("vitest-era commits (2025) resolve to the top-level vitest config", () => {
      const result = resolveSetup(trpc, "2025-06-01T00:00:00Z");
      expect(result.suiteCommand).toContain("vitest");
      expect(result.reportBaseDir).toBeUndefined();
    });
  });

  test("returns undefined reportBaseDir when commit date is after all eras", () => {
    const repoWithEraBaseDir: RepoConfig = {
      ...baseConfig,
      priorEras: [
        {
          name: "jest-in-package",
          until: "2023-01-01",
          suiteCommand: "jest",
          reportGlob: "jest-report.xml",
          testFileGlob: "test/**/*.test.ts",
          reportFormat: "junit",
          reportBaseDir: "packages/server",
        },
      ],
    };

    const result = resolveSetup(repoWithEraBaseDir, "2023-05-01T10:00:00Z");

    expect(result.suiteCommand).toBe("npm test");
    expect(result.reportBaseDir).toBeUndefined();
  });
});

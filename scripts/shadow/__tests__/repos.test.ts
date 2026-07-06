import { describe, expect, test } from "bun:test";
import { REPOS } from "../repos.ts";

describe("REPOS registry", () => {
  test("has at least 5 repos", () => {
    expect(REPOS.length).toBeGreaterThanOrEqual(5);
  });

  test("has at least 3 messy repos", () => {
    const messyCount = REPOS.filter((r) => r.messy).length;
    expect(messyCount).toBeGreaterThanOrEqual(3);
  });

  test("every commit is a 40-char hex sha", () => {
    const commitPattern = /^[0-9a-f]{40}$/;
    for (const repo of REPOS) {
      expect(repo.commit).toMatch(commitPattern);
    }
  });

  test("every name is unique", () => {
    const names = REPOS.map((r) => r.name);
    const uniqueNames = new Set(names);
    expect(uniqueNames.size).toBe(REPOS.length);
  });

  test("every entry has at least one source", () => {
    for (const repo of REPOS) {
      expect(repo.sources.length).toBeGreaterThanOrEqual(1);
    }
  });

  test("every reportFormat is junit or tap", () => {
    for (const repo of REPOS) {
      expect(["junit", "tap"]).toContain(repo.reportFormat);
    }
  });

  test("every suiteCommand and reportGlob is non-empty", () => {
    for (const repo of REPOS) {
      expect(repo.suiteCommand).toBeTruthy();
      expect(repo.suiteCommand.length).toBeGreaterThan(0);
      expect(repo.reportGlob).toBeTruthy();
      expect(repo.reportGlob.length).toBeGreaterThan(0);
    }
  });

  test("reportGlob matches the suiteCommand output target", () => {
    for (const repo of REPOS) {
      const writesViaFlag = repo.suiteCommand.includes(`--outputFile=${repo.reportGlob}`);
      const writesViaRedirect = repo.suiteCommand.includes(`> ${repo.reportGlob}`);
      const writesViaMochaFile = repo.suiteCommand.includes(`mochaFile=${repo.reportGlob}`);
      expect(writesViaFlag || writesViaRedirect || writesViaMochaFile).toBe(true);
    }
  });

  test("every testFileGlob is a non-empty string", () => {
    for (const repo of REPOS) {
      expect(repo.testFileGlob.length).toBeGreaterThan(0);
    }
  });

  test("priorEras have valid shape when present", () => {
    for (const repo of REPOS) {
      if (!repo.priorEras) continue;

      for (const era of repo.priorEras) {
        expect(era.until).toBeTruthy();
        const parsed = Date.parse(era.until);
        expect(isNaN(parsed)).toBe(false);

        expect(["junit", "tap"]).toContain(era.reportFormat);

        expect(era.suiteCommand).toBeTruthy();
        expect(era.suiteCommand.length).toBeGreaterThan(0);

        expect(era.reportGlob).toBeTruthy();
        expect(era.reportGlob.length).toBeGreaterThan(0);

        expect(era.testFileGlob).toBeTruthy();
        expect(era.testFileGlob.length).toBeGreaterThan(0);
      }
    }
  });
});

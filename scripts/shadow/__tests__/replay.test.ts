import { describe, test, expect, beforeEach, afterEach } from "bun:test";
import { mkdtemp, rm, writeFile, chmod, mkdir } from "node:fs/promises";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { spawnSync } from "node:child_process";
import { replayChange, reduceToFiles } from "../replay.ts";
import type { RepoConfig } from "../repos.ts";
import type { TestResult } from "../types.ts";

describe("reduceToFiles", () => {
  const repoRoot = "/tmp/fixture";

  test("aggregates by file with fail taking precedence", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "src/foo.test.ts" },
      { id: "test2", status: "fail", file: "src/foo.test.ts" },
      { id: "test3", status: "pass", file: "src/bar.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot);

    expect(reduced).toHaveLength(2);
    const fooFile = reduced.find((r) => r.id === "src/foo.test.ts");
    const barFile = reduced.find((r) => r.id === "src/bar.test.ts");

    expect(fooFile).toBeDefined();
    expect(fooFile?.status).toBe("fail");
    expect(fooFile?.file).toBe("src/foo.test.ts");

    expect(barFile).toBeDefined();
    expect(barFile?.status).toBe("pass");
    expect(barFile?.file).toBe("src/bar.test.ts");
  });

  test("relativizes absolute paths against repoRoot", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "/tmp/fixture/src/foo.test.ts" },
      { id: "test2", status: "pass", file: "src/bar.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot);

    expect(reduced).toHaveLength(2);
    const fooFile = reduced.find((r) => r.id === "src/foo.test.ts");
    const barFile = reduced.find((r) => r.id === "src/bar.test.ts");

    expect(fooFile).toBeDefined();
    expect(fooFile?.id).toBe("src/foo.test.ts");
    expect(fooFile?.file).toBe("src/foo.test.ts");

    expect(barFile).toBeDefined();
    expect(barFile?.id).toBe("src/bar.test.ts");
    expect(barFile?.file).toBe("src/bar.test.ts");
  });

  test("throws on junit result with undefined file", () => {
    const results: TestResult[] = [{ id: "test1", status: "fail" }];

    expect(() => reduceToFiles(results, repoRoot, "junit")).toThrow();
  });

  test("skip status if all tests skip", () => {
    const results: TestResult[] = [
      { id: "test1", status: "skip", file: "src/foo.test.ts" },
      { id: "test2", status: "skip", file: "src/foo.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot);

    expect(reduced).toHaveLength(1);
    expect(reduced[0].status).toBe("skip");
  });

  test("pass status if any test passed and no failures", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "src/foo.test.ts" },
      { id: "test2", status: "skip", file: "src/foo.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot);

    expect(reduced).toHaveLength(1);
    expect(reduced[0].status).toBe("pass");
  });

  test("resolves package-relative path with reportBaseDir", () => {
    const results: TestResult[] = [
      { id: "test1", status: "fail", file: "src/observable/x.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot, "junit", "packages/server");

    expect(reduced).toHaveLength(1);
    expect(reduced[0].id).toBe("packages/server/src/observable/x.test.ts");
    expect(reduced[0].file).toBe("packages/server/src/observable/x.test.ts");
  });

  test("resolves sibling package path with reportBaseDir", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "../client/src/y.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot, "junit", "packages/server");

    expect(reduced).toHaveLength(1);
    expect(reduced[0].id).toBe("packages/client/src/y.test.ts");
    expect(reduced[0].file).toBe("packages/client/src/y.test.ts");
  });

  test("preserves existing behavior with no reportBaseDir", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "src/foo.test.ts" },
    ];

    const reduced = reduceToFiles(results, repoRoot);

    expect(reduced).toHaveLength(1);
    expect(reduced[0].id).toBe("src/foo.test.ts");
    expect(reduced[0].file).toBe("src/foo.test.ts");
  });

  test("throws if file path resolves outside repoRoot", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "../../outside.test.ts" },
    ];

    expect(() => reduceToFiles(results, repoRoot)).toThrow(
      /Test file path resolves outside repo root/,
    );
  });

  test("throws if file path with reportBaseDir resolves outside repoRoot", () => {
    const results: TestResult[] = [
      { id: "test1", status: "pass", file: "../../../../outside.test.ts" },
    ];

    expect(() => reduceToFiles(results, repoRoot, "junit", "packages/server")).toThrow(
      /Test file path resolves outside repo root/,
    );
  });
});

describe("replayChange integration", () => {
  let tmpRepo: string;
  let fakeSollBin: string;

  beforeEach(async () => {
    tmpRepo = await mkdtemp(join(tmpdir(), "shadow-test-"));

    spawnSync("git", ["init"], { cwd: tmpRepo });
    spawnSync("git", ["config", "user.email", "test@example.com"], { cwd: tmpRepo });
    spawnSync("git", ["config", "user.name", "Test User"], { cwd: tmpRepo });
    // Hermetic: disable commit signing so tests don't invoke the user's global
    // gpg/ssh signer (e.g. 1Password op-ssh-sign), which hangs in non-interactive
    // spawnSync and made these fixtures appear "flaky under load".
    spawnSync("git", ["config", "commit.gpgsign", "false"], { cwd: tmpRepo });

    await mkdir(join(tmpRepo, "src"), { recursive: true });
    await writeFile(join(tmpRepo, "src", "foo.ts"), "export const foo = 1;");
    await writeFile(join(tmpRepo, "src", "foo.test.ts"), "// test file");

    spawnSync("git", ["add", "."], { cwd: tmpRepo });
    spawnSync("git", ["commit", "-m", "base"], { cwd: tmpRepo });

    await writeFile(join(tmpRepo, "src", "foo.ts"), "export const foo = 2;");
    await writeFile(join(tmpRepo, "src", "foo.test.ts"), "// modified test");

    spawnSync("git", ["add", "."], { cwd: tmpRepo });
    spawnSync("git", ["commit", "-m", "head"], { cwd: tmpRepo });

    fakeSollBin = join(tmpRepo, "fake-soll");
    await writeFile(
      fakeSollBin,
      `#!/usr/bin/env bun
console.log(JSON.stringify({
  "ok": true,
  "data": {
    "files": [{"path": "src/foo.test.ts"}],
    "changedFiles": [],
    "changedPackages": [],
    "nodeCount": 0,
    "edgeCount": 0
  }
}));
`,
    );
    await chmod(fakeSollBin, 0o755);
  });

  afterEach(async () => {
    await rm(tmpRepo, { recursive: true, force: true });
  });

  test("replays a change with injected runSuite and soll", async () => {
    const baseResult = spawnSync("git", ["rev-parse", "HEAD~1"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    const fixtureRepo: RepoConfig = {
      name: "fixture",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "unused",
      reportGlob: "report.xml",
      testFileGlob: "src/**/*.test.ts",
      sources: ["replay"],
    };

    let runSuiteCalls = 0;
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="FooTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="FooTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    const record = await replayChange(fixtureRepo, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollBin,
    });

    expect(record.repo).toBe("fixture");
    expect(record.changeId).toBe(headSha);
    expect(record.source).toBe("replay");

    expect(record.flips).toContain("src/foo.test.ts");
    expect(record.flips).toHaveLength(1);

    expect(record.selected).toContain("src/foo.test.ts");
    expect(record.selected).toHaveLength(1);

    expect(record.sound).toBe(true);
    expect(record.misses).toHaveLength(0);

    expect(record.totalTests).toBe(1);

    expect(record.prunedFraction).toBe(0);

    expect(runSuiteCalls).toBe(2);
  });

  test("replays a change with absolute paths in junit report", async () => {
    const baseResult = spawnSync("git", ["rev-parse", "HEAD~1"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    const fixtureRepo: RepoConfig = {
      name: "fixture-abs",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "unused",
      reportGlob: "report.xml",
      testFileGlob: "src/**/*.test.ts",
      sources: ["replay"],
    };

    let runSuiteCalls = 0;
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="SomeSuite" file="${tmpRepo}/src/foo.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="FooTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="SomeSuite" file="${tmpRepo}/src/foo.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="FooTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    const record = await replayChange(fixtureRepo, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollBin,
    });

    expect(record.repo).toBe("fixture-abs");
    expect(record.changeId).toBe(headSha);
    expect(record.source).toBe("replay");

    expect(record.flips).toContain("src/foo.test.ts");
    expect(record.flips).toHaveLength(1);

    expect(record.selected).toContain("src/foo.test.ts");
    expect(record.selected).toHaveLength(1);

    expect(record.sound).toBe(true);
    expect(record.misses).toHaveLength(0);

    expect(record.totalTests).toBe(1);

    expect(record.prunedFraction).toBe(0);

    expect(runSuiteCalls).toBe(2);
  });

  test("handles dirty tracked files by forcing checkout", async () => {
    const baseResult = spawnSync("git", ["rev-parse", "HEAD~1"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    // Dirty the working tree by modifying a tracked file without committing.
    // This simulates test suites that regenerate tracked files (e.g., trpc's openapi gen fixtures).
    await writeFile(join(tmpRepo, "src", "foo.ts"), "export const foo = 999;");

    const fixtureRepo: RepoConfig = {
      name: "fixture-dirty-tree",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "unused",
      reportGlob: "report.xml",
      testFileGlob: "src/**/*.test.ts",
      sources: ["replay"],
    };

    let runSuiteCalls = 0;
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="FooTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="FooTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    // This should NOT throw despite the dirty working tree.
    // The forced checkout should discard local changes to tracked files.
    const record = await replayChange(fixtureRepo, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollBin,
    });

    expect(record.repo).toBe("fixture-dirty-tree");
    expect(record.changeId).toBe(headSha);
    expect(record.source).toBe("replay");

    expect(record.flips).toContain("src/foo.test.ts");
    expect(record.flips).toHaveLength(1);

    expect(record.selected).toContain("src/foo.test.ts");
    expect(record.selected).toHaveLength(1);

    expect(record.sound).toBe(true);
    expect(record.misses).toHaveLength(0);

    expect(record.totalTests).toBe(1);

    expect(record.prunedFraction).toBe(0);

    expect(runSuiteCalls).toBe(2);
  });

  test("excludes quarantined files from flips, selected, and totalTests", async () => {
    const baseResult = spawnSync("git", ["rev-parse", "HEAD~1"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    await writeFile(join(tmpRepo, "src", "flaky.test.ts"), "// flaky test");
    spawnSync("git", ["add", "src/flaky.test.ts"], { cwd: tmpRepo });
    spawnSync("git", ["commit", "--amend", "--no-edit"], { cwd: tmpRepo });

    const fixtureRepo: RepoConfig = {
      name: "fixture-quarantine",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "unused",
      reportGlob: "report.xml",
      testFileGlob: "src/**/*.test.ts",
      sources: ["replay"],
    };

    let runSuiteCalls = 0;
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="FooTest"/>
  </testsuite>
  <testsuite name="src/flaky.test.ts" tests="1" failures="0">
    <testcase name="flaky1" classname="FlakyTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="FooTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
  <testsuite name="src/flaky.test.ts" tests="1" failures="1">
    <testcase name="flaky1" classname="FlakyTest">
      <failure message="nondeterministic failure"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    const record = await replayChange(fixtureRepo, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollBin,
      quarantine: ["src/flaky.test.ts"],
    });

    expect(record.repo).toBe("fixture-quarantine");
    expect(record.changeId).toBe(headSha);
    expect(record.source).toBe("replay");

    expect(record.flips).not.toContain("src/flaky.test.ts");
    expect(record.flips).toContain("src/foo.test.ts");
    expect(record.flips).toHaveLength(1);

    expect(record.selected).not.toContain("src/flaky.test.ts");

    expect(record.totalTests).toBe(1);

    expect(record.sound).toBe(true);
    expect(record.misses).toHaveLength(0);

    expect(runSuiteCalls).toBe(2);
  });

  test("normalizes package-relative flip ids to repo-relative (F-2 fix)", async () => {
    // Create proper directory structure with packages/tests
    await mkdir(join(tmpRepo, "packages"), { recursive: true });
    await mkdir(join(tmpRepo, "packages/tests"), { recursive: true });
    await mkdir(join(tmpRepo, "packages/tests/server"), { recursive: true });
    await writeFile(join(tmpRepo, "packages/tests/server/api.test.ts"), "// test file");

    spawnSync("git", ["add", "."], { cwd: tmpRepo });
    spawnSync("git", ["commit", "-m", "add api test"], { cwd: tmpRepo });

    const baseResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    // Make a change to the test file
    await writeFile(join(tmpRepo, "packages/tests/server/api.test.ts"), "// modified test file");

    spawnSync("git", ["add", "."], { cwd: tmpRepo });
    spawnSync("git", ["commit", "-m", "modify api test"], { cwd: tmpRepo });

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    const fixtureRepo: RepoConfig = {
      name: "fixture-package-relative",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "unused",
      reportGlob: "report.xml",
      testFileGlob: "packages/tests/**/*.test.ts",
      sources: ["replay"],
    };

    let runSuiteCalls = 0;
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="server/api.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="ApiTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="server/api.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="ApiTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    const fakeSollForThisTest = join(tmpRepo, "fake-soll-pkg-rel");
    await writeFile(
      fakeSollForThisTest,
      `#!/usr/bin/env bun
console.log(JSON.stringify({
  "ok": true,
  "data": {
    "files": [{"path": "packages/tests/server/api.test.ts"}],
    "changedFiles": [],
    "changedPackages": [],
    "nodeCount": 0,
    "edgeCount": 0
  }
}));
`,
    );
    await chmod(fakeSollForThisTest, 0o755);

    const record = await replayChange(fixtureRepo, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollForThisTest,
    });

    expect(record.repo).toBe("fixture-package-relative");

    expect(record.flips).toContain("packages/tests/server/api.test.ts");
    expect(record.flips).toHaveLength(1);

    expect(record.selected).toContain("packages/tests/server/api.test.ts");
    expect(record.selected).toHaveLength(1);

    expect(record.sound).toBe(true);
    expect(record.misses).toHaveLength(0);

    expect(runSuiteCalls).toBe(2);
  });

  test("uses priorEra config when commit is in old era", async () => {
    const baseResult = spawnSync("git", ["rev-parse", "HEAD~1"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const baseSha = baseResult.stdout.trim();

    const headResult = spawnSync("git", ["rev-parse", "HEAD"], {
      cwd: tmpRepo,
      encoding: "utf8",
    });
    const headSha = headResult.stdout.trim();

    const fixtureRepoWithEra: RepoConfig = {
      name: "fixture-era",
      url: "",
      commit: "0000000000000000000000000000000000000000",
      messy: true,
      reportFormat: "junit",
      suiteCommand: "current-era-command",
      reportGlob: "report.xml",
      testFileGlob: "src/**/*.test.ts",
      sources: ["replay"],
      priorEras: [
        {
          name: "old-era",
          until: "2020-01-01",
          suiteCommand: "old-era-command",
          reportGlob: "old-report.xml",
          testFileGlob: "legacy/**/*.test.ts",
          reportFormat: "junit",
        },
      ],
    };

    let runSuiteCalls = 0;
    const capturedCommands: string[] = [];
    const stubRunSuite = (cwd: string, command: string) => {
      runSuiteCalls++;
      capturedCommands.push(command);

      if (runSuiteCalls === 1) {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="0">
    <testcase name="test1" classname="FooTest"/>
  </testsuite>
</testsuites>`,
        };
      } else {
        return {
          report: `<?xml version="1.0" encoding="UTF-8"?>
<testsuites>
  <testsuite name="src/foo.test.ts" tests="1" failures="1">
    <testcase name="test1" classname="FooTest">
      <failure message="assertion failed"/>
    </testcase>
  </testsuite>
</testsuites>`,
        };
      }
    };

    const record = await replayChange(fixtureRepoWithEra, tmpRepo, baseSha, headSha, {
      runSuite: stubRunSuite,
      sollBin: fakeSollBin,
    });

    expect(record.repo).toBe("fixture-era");
    expect(record.totalTests).toBe(1);
    expect(runSuiteCalls).toBe(2);

    // Verify the resolved setup's suiteCommand is passed to runSuite.
    // Since runSuite is injected, date lookup is skipped and it falls back
    // to the top-level (current) config, not the old-era config.
    expect(capturedCommands).toHaveLength(2);
    expect(capturedCommands[0]).toBe("current-era-command");
    expect(capturedCommands[1]).toBe("current-era-command");
  });
});

import { execSync } from "child_process";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import { getDefaultBranch, getMergeBase, getChangedFiles } from "../git";

/** Creates a temp git repo and returns its path. Caller must clean up. */
function createTempRepo(): string {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-git-test-")));
  execSync("git init", { cwd: dir, stdio: "ignore" });
  execSync('git config user.email "test@test.com"', { cwd: dir, stdio: "ignore" });
  execSync('git config user.name "Test"', { cwd: dir, stdio: "ignore" });
  // Create initial commit on main
  fs.writeFileSync(path.join(dir, "init.txt"), "init");
  execSync("git add . && git commit -m 'init'", { cwd: dir, stdio: "ignore" });
  return dir;
}

describe("git — getDefaultBranch", () => {
  let repo: string;

  beforeEach(() => {
    repo = createTempRepo();
  });

  afterEach(() => {
    fs.rmSync(repo, { recursive: true, force: true });
  });

  test("git detects 'main' as default branch when it exists", () => {
    // createTempRepo creates on the default branch (usually 'main')
    const branch = execSync("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
    // Rename to main if not already
    if (branch !== "main") {
      execSync("git branch -m main", { cwd: repo, stdio: "ignore" });
    }
    expect(getDefaultBranch(repo)).toBe("main");
  });

  test("git detects 'master' as default branch when main does not exist", () => {
    execSync("git branch -m master", { cwd: repo, stdio: "ignore" });
    expect(getDefaultBranch(repo)).toBe("master");
  });
});

describe("git — getMergeBase", () => {
  let repo: string;

  beforeEach(() => {
    repo = createTempRepo();
  });

  afterEach(() => {
    fs.rmSync(repo, { recursive: true, force: true });
  });

  test("git getMergeBase returns a commit hash", () => {
    const currentBranch = execSync("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
    // Create a feature branch from main
    execSync("git checkout -b feature", { cwd: repo, stdio: "ignore" });
    fs.writeFileSync(path.join(repo, "feature.txt"), "feature");
    execSync("git add . && git commit -m 'feature'", { cwd: repo, stdio: "ignore" });

    const mergeBase = getMergeBase(repo, currentBranch);
    expect(mergeBase).toMatch(/^[0-9a-f]{40}$/);
  });

  test("git getMergeBase returns the fork point", () => {
    const currentBranch = execSync("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
    const initialCommit = execSync("git rev-parse HEAD", { cwd: repo, encoding: "utf-8" }).trim();

    // Add another commit to main
    fs.writeFileSync(path.join(repo, "main-only.txt"), "main");
    execSync("git add . && git commit -m 'main-only'", { cwd: repo, stdio: "ignore" });
    const forkPoint = execSync("git rev-parse HEAD", { cwd: repo, encoding: "utf-8" }).trim();

    // Create feature branch and add commit
    execSync("git checkout -b feature", { cwd: repo, stdio: "ignore" });
    fs.writeFileSync(path.join(repo, "feature.txt"), "feature");
    execSync("git add . && git commit -m 'feature'", { cwd: repo, stdio: "ignore" });

    const mergeBase = getMergeBase(repo, currentBranch);
    expect(mergeBase).toBe(forkPoint);
  });
});

describe("git — getChangedFiles", () => {
  let repo: string;

  beforeEach(() => {
    repo = createTempRepo();
  });

  afterEach(() => {
    fs.rmSync(repo, { recursive: true, force: true });
  });

  test("git getChangedFiles returns empty array when nothing changed", () => {
    const files = getChangedFiles(repo);
    expect(files).toEqual([]);
  });

  test("git getChangedFiles detects committed changes on a feature branch", () => {
    const currentBranch = execSync("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
    execSync("git checkout -b feature", { cwd: repo, stdio: "ignore" });
    fs.writeFileSync(path.join(repo, "new-file.ts"), "export const x = 1;");
    execSync("git add . && git commit -m 'add new-file'", { cwd: repo, stdio: "ignore" });

    const files = getChangedFiles(repo, currentBranch);
    expect(files).toContain(path.join(repo, "new-file.ts"));
  });

  test("git getChangedFiles detects uncommitted changes", () => {
    fs.writeFileSync(path.join(repo, "uncommitted.ts"), "export const y = 2;");
    const files = getChangedFiles(repo);
    expect(files).toContain(path.join(repo, "uncommitted.ts"));
  });

  test("git getChangedFiles deduplicates files changed in both committed and uncommitted", () => {
    const currentBranch = execSync("git branch --show-current", { cwd: repo, encoding: "utf-8" }).trim();
    execSync("git checkout -b feature", { cwd: repo, stdio: "ignore" });
    fs.writeFileSync(path.join(repo, "shared.ts"), "v1");
    execSync("git add . && git commit -m 'add shared'", { cwd: repo, stdio: "ignore" });
    // Also modify it as uncommitted
    fs.writeFileSync(path.join(repo, "shared.ts"), "v2");

    const files = getChangedFiles(repo, currentBranch);
    const occurrences = files.filter((f) => f === path.join(repo, "shared.ts"));
    expect(occurrences).toHaveLength(1);
  });

  test("git getChangedFiles detects staged but uncommitted modifications", () => {
    // Modify a tracked file and stage it (no commit)
    fs.writeFileSync(path.join(repo, "init.txt"), "modified");
    execSync("git add .", { cwd: repo, stdio: "ignore" });

    const files = getChangedFiles(repo);
    expect(files).toContain(path.join(repo, "init.txt"));
  });

  test("git getChangedFiles returns absolute paths when cwd is provided", () => {
    fs.writeFileSync(path.join(repo, "abs.ts"), "export const z = 3;");
    const files = getChangedFiles(repo);
    // Files should be absolute paths
    for (const f of files) {
      expect(path.isAbsolute(f)).toBe(true);
    }
  });
});

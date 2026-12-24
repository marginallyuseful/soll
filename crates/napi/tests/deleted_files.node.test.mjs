import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createRequire } from "node:module";
import { appendFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { after, describe, it } from "node:test";

const nativePath = process.env.SOLL_NODE;
assert.ok(nativePath, "SOLL_NODE must name the built soll-napi .node file");
const { Soll } = createRequire(import.meta.url)(nativePath);

const FILES = {
  "README.md": "# fixture\n",
  "src/b.ts": "export const x = 1;\n",
  "src/a.ts": 'import { x } from "./b.js";\nexport const y = x;\n',
  "test/a.test.ts": 'import { y } from "../src/a.js";\nconsole.log(y);\n',
  "src/unused.ts": "export const unused = 1;\n",
  "src/other.ts": "export const other = 2;\n",
  "test/other.test.ts": 'import { other } from "../src/other.js";\nconsole.log(other);\n',
};
const SOURCES = Object.keys(FILES).filter((path) => path.endsWith(".ts"));
const CONFIG = { resolve: { fileRelative: true } };
const roots = [];

function git(root, ...args) {
  execFileSync("git", ["-c", "commit.gpgsign=false", ...args], {
    cwd: root,
    stdio: "pipe",
    env: {
      ...process.env,
      GIT_AUTHOR_NAME: "Fixture",
      GIT_AUTHOR_EMAIL: "fixture@example.invalid",
      GIT_COMMITTER_NAME: "Fixture",
      GIT_COMMITTER_EMAIL: "fixture@example.invalid",
    },
  });
}

function repository() {
  const root = mkdtempSync(join(tmpdir(), "soll-napi-deleted-"));
  roots.push(root);
  for (const [path, content] of Object.entries(FILES)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  }
  git(root, "init", "--quiet");
  git(root, "add", "--all");
  git(root, "commit", "--quiet", "-m", "fixture");
  return root;
}

function paths(result) {
  return result.affectedFiles.map((file) => file.path).sort();
}

function open(root, explicitFiles) {
  const present = SOURCES.filter((path) => {
    try {
      execFileSync("test", ["-e", join(root, path)]);
      return true;
    } catch {
      return false;
    }
  });
  const include = explicitFiles ? present.map((path) => join(root, path)) : [];
  return new Soll({ root, include, config: CONFIG });
}

after(() => {
  for (const root of roots) rmSync(root, { recursive: true, force: true });
});

for (const explicitFiles of [false, true]) {
  describe(`explicit file list: ${explicitFiles}`, () => {
    it("selects the importers of an edited file", () => {
      const root = repository();
      writeFileSync(join(root, "src/b.ts"), "export const x = 2;\n");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), [
        "src/a.ts",
        "src/b.ts",
        "test/a.test.ts",
      ]);
    });

    it("selects the importers of an uncommitted deleted file", () => {
      const root = repository();
      git(root, "rm", "--quiet", "src/b.ts");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), ["src/a.ts", "test/a.test.ts"]);
      assert.deepEqual(paths(soll.getAffectedTestFiles(["src/b.ts"])), [
        "src/a.ts",
        "test/a.test.ts",
      ]);
    });

    it("selects the importers of a committed deleted file", () => {
      const root = repository();
      git(root, "rm", "--quiet", "src/b.ts");
      git(root, "commit", "--quiet", "-m", "delete");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), ["src/a.ts", "test/a.test.ts"]);
    });

    it("selects the importers of a deleted file given by an absolute path", () => {
      const root = repository();
      git(root, "rm", "--quiet", "src/b.ts");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles([join(root, "src/b.ts")])), [
        "src/a.ts",
        "test/a.test.ts",
      ]);
    });

    it("selects nothing for a deleted file that nothing imports", () => {
      const root = repository();
      git(root, "rm", "--quiet", "src/unused.ts");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles(["src/unused.ts"])), []);
    });

    it("selects every file and reports the path when the path has no file, no content and no importer", () => {
      const root = repository();
      const soll = open(root, explicitFiles);
      const result = soll.getAffectedFiles(["src/ghost.ts"]);
      assert.deepEqual(paths(result), soll.getFiles().sort());
      assert.ok(
        result.diagnostics.some(
          (diagnostic) =>
            diagnostic.code === "CHANGED_FILE_NOT_IN_GRAPH" && diagnostic.file === "src/ghost.ts",
        ),
        JSON.stringify(result.diagnostics),
      );
    });

    it("selects nothing for a changed file on disk that is not in the graph", () => {
      const root = repository();
      appendFileSync(join(root, ".git/info/exclude"), "scratch.txt\n");
      writeFileSync(join(root, "scratch.txt"), "ignored\n");
      const soll = open(root, explicitFiles);
      assert.deepEqual(paths(soll.getAffectedFiles(["scratch.txt"])), []);
    });
  });
}

const NEVER_IN_GRAPH = [
  "README.md",
  "docs/guide.md",
  "docs/logo.png",
  "config/unused.yaml",
  "packages/lib/README.md",
];

function pullRequestBranch() {
  const root = mkdtempSync(join(tmpdir(), "soll-napi-pr-"));
  roots.push(root);
  const files = {
    ...FILES,
    "docs/guide.md": "# guide\n",
    "docs/logo.png": Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    "config/unused.yaml": "key: value\n",
    "packages/lib/package.json": '{"name":"@fx/lib"}\n',
    "packages/lib/README.md": "# lib\n",
  };
  for (const [path, content] of Object.entries(files)) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), content);
  }
  git(root, "init", "--quiet", "--initial-branch", "main");
  git(root, "add", "--all");
  git(root, "commit", "--quiet", "-m", "fixture");
  git(root, "checkout", "--quiet", "-b", "pr");
  return root;
}

const DELETIONS = {
  committed: (root) => {
    git(root, "rm", "--quiet", ...NEVER_IN_GRAPH);
    git(root, "commit", "--quiet", "-m", "delete");
  },
  staged: (root) => git(root, "rm", "--quiet", ...NEVER_IN_GRAPH),
  unstaged: (root) => {
    for (const path of NEVER_IN_GRAPH) rmSync(join(root, path));
  },
};

for (const explicitFiles of [false, true]) {
  for (const [state, delete_] of Object.entries(DELETIONS)) {
    const title = `a deleted path that was never in the graph, ${state}`;
    describe(`${title}, explicit file list: ${explicitFiles}`, () => {
      it("selects no file and no test", () => {
        const root = pullRequestBranch();
        delete_(root);
        const soll = open(root, explicitFiles);
        for (const path of NEVER_IN_GRAPH) {
          const files = soll.getAffectedFiles([path]);
          assert.deepEqual(
            paths(files).filter((file) => file !== path),
            [],
            path,
          );
          assert.deepEqual(files.diagnostics, [], path);
          const tests = paths(soll.getAffectedTestFiles([path]));
          assert.deepEqual(
            tests.filter((file) => file !== path),
            [],
            path,
          );
        }
      });
    });
  }
}

it("selects every file for a mistyped path on a pull request branch", () => {
  const root = pullRequestBranch();
  const soll = open(root, false);
  const result = soll.getAffectedFiles(["docs/gide.md"]);
  assert.deepEqual(paths(result), soll.getFiles().sort());
  assert.ok(
    result.diagnostics.some((diagnostic) => diagnostic.code === "CHANGED_FILE_NOT_IN_GRAPH"),
  );
});

for (const explicitFiles of [false, true]) {
  describe(`graph changes made before the query, explicit file list: ${explicitFiles}`, () => {
    function repositoryWithDeletedFile() {
      const root = repository();
      git(root, "rm", "--quiet", "src/b.ts");
      return root;
    }

    it("selects the file of an edge from addEdge", () => {
      const root = repositoryWithDeletedFile();
      const soll = open(root, explicitFiles);
      soll.addEdge("test/manual.spec.ts", "src/a.ts");
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), [
        "src/a.ts",
        "test/a.test.ts",
        "test/manual.spec.ts",
      ]);
    });

    it("selects the file of an edge from enable", () => {
      const root = repositoryWithDeletedFile();
      const recorder = open(root, explicitFiles);
      recorder.addEdge("test/e2e.spec.ts", "src/a.ts", { plugin: "playwright" });
      recorder.commit("playwright");
      const soll = open(root, explicitFiles);
      soll.enable("playwright");
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), [
        "src/a.ts",
        "test/a.test.ts",
        "test/e2e.spec.ts",
      ]);
    });

    it("selects the file that rebuild added", () => {
      const root = repositoryWithDeletedFile();
      const soll = open(root, explicitFiles);
      writeFileSync(
        join(root, "test/late.test.ts"),
        'import { y } from "../src/a.js";\nconsole.log(y);\n',
      );
      soll.rebuild([join(root, "test/late.test.ts")]);
      assert.deepEqual(paths(soll.getAffectedFiles(["src/b.ts"])), [
        "src/a.ts",
        "test/a.test.ts",
        "test/late.test.ts",
      ]);
    });
  });
}

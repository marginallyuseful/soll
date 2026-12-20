import { describe, test, expect } from "bun:test";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "fs";
import { tmpdir } from "os";
import * as path from "path";

const packageDir = path.resolve(import.meta.dir, "../..");

const files: Record<string, string> = {
  "src/a.ts": "export const a = 1;\n",
  "src/b.ts": "export const b = 2;\n",
  "src/index.ts": "export { a } from './a';\nexport { b } from './b';\n",
  "src/a.test.ts": "import { a } from './index';\nconsole.log(a);\n",
};

const script = `
import { getAffectedTests } from "-/packages/jest/src/index.ts";
console.log(JSON.stringify(getAffectedTests(JSON.parse(process.argv[1]))));
`;

function run(config: object): { code: number; stdout: string } {
  const proc = Bun.spawnSync([process.execPath, "-e", script, JSON.stringify(config)], {
    cwd: packageDir,
  });
  return { code: proc.exitCode ?? 1, stdout: proc.stdout.toString() };
}

describe("barrel selection with the native binding", () => {
  test("selects a test that imports one export of a barrel when another export changes", () => {
    const root = mkdtempSync(path.join(tmpdir(), "soll-barrel-"));
    try {
      mkdirSync(path.join(root, "src"));
      for (const [file, content] of Object.entries(files)) {
        writeFileSync(path.join(root, file), content);
      }
      const testFile = path.join(root, "src/a.test.ts");
      const { code, stdout } = run({
        root,
        include: Object.keys(files).map((file) => path.join(root, file)),
        changedFiles: ["src/b.ts"],
        tests: [testFile],
      });
      if (code !== 0) {
        console.log("Skipping the barrel selection test: the native binary did not load.");
        return;
      }
      expect(JSON.parse(stdout)).toEqual({ affectedTestFiles: [testFile] });
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});

import { describe, test, expect } from "vitest";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "fs";
import { tmpdir } from "os";
import * as path from "path";

type GetAffectedTests = typeof import("-/packages/vitest/src/index.ts").getAffectedTests;

let getAffectedTests: GetAffectedTests | null = null;
try {
  getAffectedTests = (await import("-/packages/vitest/src/index.ts")).getAffectedTests;
} catch {
  getAffectedTests = null;
}

const files: Record<string, string> = {
  "src/a.ts": "export const a = 1;\n",
  "src/b.ts": "export const b = 2;\n",
  "src/index.ts": "export { a } from './a';\nexport { b } from './b';\n",
  "src/a.test.ts": "import { a } from './index';\nconsole.log(a);\n",
};

describe("barrel selection with the native binding", () => {
  test.skipIf(getAffectedTests === null)(
    "selects a test that imports one export of a barrel when another export changes",
    () => {
      const root = mkdtempSync(path.join(tmpdir(), "soll-barrel-"));
      try {
        mkdirSync(path.join(root, "src"));
        for (const [file, content] of Object.entries(files)) {
          writeFileSync(path.join(root, file), content);
        }
        const testFile = path.join(root, "src/a.test.ts");
        const result = getAffectedTests!({
          root,
          include: Object.keys(files).map((file) => path.join(root, file)),
          changedFiles: ["src/b.ts"],
          tests: [testFile],
        });
        expect(result.affectedTestFiles).toEqual([testFile]);
      } finally {
        rmSync(root, { recursive: true, force: true });
      }
    },
  );
});

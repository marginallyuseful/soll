import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

/** Size of the synthetic repository of test files with many string literals. */
export interface LiteralsShape {
  packages: number;
  testsPerPackage: number;
  sourcesPerPackage: number;
  literalsPerTest: number;
}

/** Shape of the repository that guards the dirty run of the read-inputs reducer: 3,000 test files with 70 literals. */
export const LITERALS_SHAPE: LiteralsShape = {
  packages: 50,
  testsPerPackage: 60,
  sourcesPerPackage: 200,
  literalsPerTest: 70,
};

/** Relative limit in milliseconds for the dirty run: the reducers resolve 210,000 literals there, which main does not do. */
export const LITERALS_RELATIVE_MS = 60;

/** Source file that the guard edits; the tests of its package import it, directly or through a chain. */
export const LITERALS_CHANGED = "packages/p00/src/f0.ts";

export const LITERALS_STAGED = "packages/p00/src/staged.ts";

function mix(seed: number): number {
  let value = Math.imul(seed ^ 0x9e3779b9, 0x85ebca6b);
  value = Math.imul(value ^ (value >>> 13), 0xc2b2ae35);
  return (value ^ (value >>> 16)) >>> 0;
}

function hex(value: number, width: number): string {
  return value.toString(16).padStart(width, "0");
}

function testSource(shape: LiteralsShape, pkg: number, test: number): string {
  const source = test % shape.sourcesPerPackage;
  const lines = [
    'import { expect, it } from "vitest";',
    `import { value } from "../src/f${source}";`,
    "",
    `it("case ${test}", () => {`,
  ];
  for (let literal = 0; literal < shape.literalsPerTest; literal++) {
    if (literal % 10 === 0) {
      lines.push(`  expect(value("../fixtures/data-${literal / 10}.json")).toBeDefined();`);
    } else {
      const seed = (pkg * 100_000 + test) * 1_000 + literal;
      const label = `${hex(mix(seed), 8)}${hex(mix(seed + 1), 8)}-${hex(mix(seed + 2), 8)}`;
      lines.push(`  expect(value("label-${label}")).toBeDefined();`);
    }
  }
  lines.push("});", "");
  return lines.join("\n");
}

/** Yields the path and content of each file of the synthetic repository. */
export function* literalsFiles(shape: LiteralsShape): Generator<[string, string]> {
  yield [
    "package.json",
    '{ "name": "@synth/root", "private": true, "workspaces": ["packages/*"] }\n',
  ];
  for (let pkg = 0; pkg < shape.packages; pkg++) {
    const id = String(pkg).padStart(2, "0");
    const base = `packages/p${id}`;
    yield [`${base}/package.json`, `{ "name": "@synth/p${id}", "version": "1.0.0" }\n`];
    for (let fixture = 0; fixture <= Math.floor((shape.literalsPerTest - 1) / 10); fixture++) {
      yield [`${base}/fixtures/data-${fixture}.json`, '{ "synthetic": true }\n'];
    }
    for (let source = 0; source < shape.sourcesPerPackage; source++) {
      yield [
        `${base}/src/f${source}.ts`,
        source === 0
          ? "export const value = (input: string) => input;\n"
          : `import { value as base } from "./f${Math.floor(source / 2)}";\nexport const value = (input: string) => base(input);\n`,
      ];
    }
    for (let test = 0; test < shape.testsPerPackage; test++) {
      yield [`${base}/test/t${test}.test.ts`, testSource(shape, pkg, test)];
    }
  }
}

function git(cwd: string, ...args: string[]): void {
  const r = spawnSync(
    "git",
    [
      "-c",
      "user.name=fixture",
      "-c",
      "user.email=fixture@example.invalid",
      "-c",
      "commit.gpgsign=false",
      ...args,
    ],
    { cwd, encoding: "utf8" },
  );
  if (r.status !== 0)
    throw new Error(`git ${args.join(" ")} failed: ${(r.stderr ?? "").slice(-300)}`);
}

/** Writes the synthetic repository into `dir` and commits it. */
export function writeLiteralsFixture(dir: string, shape: LiteralsShape): void {
  fs.rmSync(dir, { recursive: true, force: true });
  for (const [file, content] of literalsFiles(shape)) {
    const target = path.join(dir, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, content);
  }
  git(dir, "init", "-q");
  git(dir, "add", "--all");
  git(dir, "commit", "-q", "-m", "fixture");
}

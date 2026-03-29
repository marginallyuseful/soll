import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import { discoverSourceFiles } from "../discovery";

/** Creates a temp directory with a tsconfig.json and source files. */
function createTempProject(opts: {
  tsconfig: object;
  files: string[];
}): string {
  const dir = fs.realpathSync(
    fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-"))
  );

  fs.writeFileSync(
    path.join(dir, "tsconfig.json"),
    JSON.stringify(opts.tsconfig, null, 2)
  );

  for (const file of opts.files) {
    const filePath = path.join(dir, file);
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, `// ${file}`);
  }

  return dir;
}

describe("discovery — discoverSourceFiles", () => {
  let project: string;

  afterEach(() => {
    if (project) {
      fs.rmSync(project, { recursive: true, force: true });
    }
  });

  test("discovery finds .ts files matching tsconfig include", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
        include: ["src"],
      },
      files: ["src/index.ts", "src/utils.ts", "lib/other.ts"],
    });

    const files = discoverSourceFiles(project);
    expect(files).toContain(path.join(project, "src/index.ts"));
    expect(files).toContain(path.join(project, "src/utils.ts"));
    expect(files).not.toContain(path.join(project, "lib/other.ts"));
  });

  test("discovery finds .tsx files", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020", jsx: "react" },
        include: ["src"],
      },
      files: ["src/App.tsx", "src/index.ts"],
    });

    const files = discoverSourceFiles(project);
    expect(files).toContain(path.join(project, "src/App.tsx"));
    expect(files).toContain(path.join(project, "src/index.ts"));
  });

  test("discovery respects exclude patterns", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
        include: ["src"],
        exclude: ["src/generated"],
      },
      files: ["src/index.ts", "src/generated/types.ts"],
    });

    const files = discoverSourceFiles(project);
    expect(files).toContain(path.join(project, "src/index.ts"));
    expect(files).not.toContain(
      path.join(project, "src/generated/types.ts")
    );
  });

  test("discovery returns absolute paths", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
        include: ["src"],
      },
      files: ["src/index.ts"],
    });

    const files = discoverSourceFiles(project);
    for (const f of files) {
      expect(path.isAbsolute(f)).toBe(true);
    }
  });

  test("discovery handles glob patterns in include", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
        include: ["src/**/*.ts"],
      },
      files: ["src/a.ts", "src/nested/b.ts", "other/c.ts"],
    });

    const files = discoverSourceFiles(project);
    expect(files).toContain(path.join(project, "src/a.ts"));
    expect(files).toContain(path.join(project, "src/nested/b.ts"));
    expect(files).not.toContain(path.join(project, "other/c.ts"));
  });

  test("discovery returns empty array when no files match", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
        include: ["nonexistent"],
      },
      files: ["src/index.ts"],
    });

    const files = discoverSourceFiles(project);
    expect(files).toEqual([]);
  });

  test("discovery returns empty array when tsconfig.json is missing", () => {
    project = fs.realpathSync(
      fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-"))
    );
    // No tsconfig.json created
    const files = discoverSourceFiles(project);
    expect(files).toEqual([]);
  });

  test("discovery returns empty array when tsconfig.json has parse errors", () => {
    project = fs.realpathSync(
      fs.mkdtempSync(path.join(os.tmpdir(), "file-scopr-discovery-test-"))
    );
    fs.writeFileSync(path.join(project, "tsconfig.json"), "NOT JSON");
    const files = discoverSourceFiles(project);
    expect(files).toEqual([]);
  });

  test("discovery uses default include when not specified", () => {
    project = createTempProject({
      tsconfig: {
        compilerOptions: { target: "ES2020" },
      },
      files: ["index.ts", "src/utils.ts"],
    });

    const files = discoverSourceFiles(project);
    // Without explicit include, TS includes all .ts files in the directory tree
    expect(files).toContain(path.join(project, "index.ts"));
    expect(files).toContain(path.join(project, "src/utils.ts"));
  });
});

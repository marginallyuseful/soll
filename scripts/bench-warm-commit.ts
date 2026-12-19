const USAGE = `Usage: bun scripts/bench-warm-commit.ts --binary <label>=<path> [--binary <label>=<path> ...]
         [--packages N] [--files-per-package N] [--runs N] [--workdir <dir>] [--json] [--keep]

Measures the first soll run after a commit that changes one source file.

The script generates a synthetic TypeScript monorepo and makes one copy for
each binary. Each copy gets a cold run on its first commit. Then, for each
run, the script appends one line to one source file, makes a commit and runs
"soll affected --base HEAD~1". That run finds the manifest of the parent
commit, so it shows the cost of the resolutions that the commit invalidates.
The binaries take turns, so a change of the machine load affects each of them.

The monorepo has no lockfile and no soll.toml. Each package is a workspace
package with one of three manifest forms: a wildcard exports map, an exports
map with one key for each public file, or main and types fields that name
unbuilt output. Each source file imports up to two relative files, two workspace
packages, two workspace subpaths and two third-party packages.

Options:
  --binary <label>=<path>   soll binary to measure; the first one is the baseline
                            (the label matches [A-Za-z0-9_-]+ and is not "template")
  --packages N              number of workspace packages (default 300)
  --files-per-package N     number of source files in a package (default 50)
  --runs N                  number of measured commits for each binary (default 5)
  --workdir <dir>           directory for the copies (default target/tmp/bench-warm-commit);
                            the script deletes it first and refuses a directory that
                            is not empty and has no .bench-warm-commit file
  --json                    print the result as JSON
  --keep                    keep the copies after the run`;

import { spawnSync } from "node:child_process";
import {
  appendFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readdirSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";

interface Shape {
  packages: number;
  filesPerPackage: number;
}

interface Binary {
  label: string;
  path: string;
  repository: string;
}

interface Measurement {
  wallMs: number;
  totalMs: number;
  specifierReducersMs: number;
  workspaceMs: number;
  externalFallbackMs: number;
  tier1Hits: number;
  tier2Hits: number;
  misses: number;
  affectedFiles: number;
  errors: number;
}

const PUBLIC_FILES = 9;
const AREA_SIZE = 10;
const THIRD_PARTY_PACKAGES = 40;
const WORKDIR_MARKER = ".bench-warm-commit";
const LABEL_PATTERN = /^[A-Za-z0-9_-]+$/;
const TEMPLATE_DIRECTORY = "template";

function pad(value: number, width: number): string {
  return String(value).padStart(width, "0");
}

function randomSource(seed: number): (limit: number) => number {
  let state = seed >>> 0;
  return (limit) => {
    state = (state + 0x6d2b79f5) >>> 0;
    let mixed = Math.imul(state ^ (state >>> 15), state | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) % limit;
  };
}

function packageName(index: number): string {
  return "@bench/pkg-" + pad(index, 3);
}

function packageDirectory(index: number): string {
  return "packages/pkg-" + pad(index, 3);
}

function publicFileCount(shape: Shape): number {
  return Math.min(PUBLIC_FILES, shape.filesPerPackage - 1);
}

function publicName(index: number): string {
  return "feature-" + pad(index, 2);
}

function subpathSpecifier(packageIndex: number, publicIndex: number): string {
  const subpath =
    packageIndex % 3 === 2 ? "src/" + publicName(publicIndex) : publicName(publicIndex);
  return packageName(packageIndex) + "/" + subpath;
}

function thirdPartySpecifier(index: number): string {
  const name = pad(index, 2);
  return ["vendor-" + name, "vendor-" + name + "/sub", "@vendor/lib-" + name][index % 3];
}

function manifest(index: number, shape: Shape): string {
  const name = packageName(index);
  const publicNames = Array.from({ length: publicFileCount(shape) }, (_, file) => publicName(file));
  if (index % 3 === 0) {
    return JSON.stringify(
      { name, exports: { ".": "./src/index.ts", "./*": "./src/*.ts" } },
      null,
      2,
    );
  }
  if (index % 3 === 1) {
    const exports: Record<string, unknown> = {
      ".": { types: "./src/index.ts", default: "./dist/index.js" },
    };
    for (const file of publicNames) {
      exports["./" + file] = { types: "./src/" + file + ".ts", default: "./dist/" + file + ".js" };
    }
    return JSON.stringify({ name, exports }, null, 2);
  }
  return JSON.stringify({ name, main: "./dist/index.js", types: "./dist/index.d.ts" }, null, 2);
}

function moduleSource(specifiers: string[]): string {
  const imports = specifiers.map(
    (specifier, index) => "import { value as dependency" + index + ' } from "' + specifier + '";',
  );
  const names = specifiers.map((_, index) => "dependency" + index).join(", ");
  return imports.join("\n") + "\nexport const value = [" + names + "].length;\n";
}

function sharedSpecifiers(
  packageIndex: number,
  shape: Shape,
  next: (limit: number) => number,
): string[] {
  const publicFiles = publicFileCount(shape);
  const specifiers: string[] = [];
  if (packageIndex > 0) {
    specifiers.push(packageName(next(packageIndex)), packageName(next(packageIndex)));
    specifiers.push(subpathSpecifier(next(packageIndex), next(publicFiles)));
    specifiers.push(subpathSpecifier(next(packageIndex), next(publicFiles)));
  }
  specifiers.push(thirdPartySpecifier(next(THIRD_PARTY_PACKAGES)));
  specifiers.push(thirdPartySpecifier(next(THIRD_PARTY_PACKAGES)));
  return specifiers;
}

function internalPath(index: number): string {
  return (
    "src/area-" + Math.floor(index / AREA_SIZE) + "/module-" + pad(index % AREA_SIZE, 2) + ".ts"
  );
}

function generate(root: string, shape: Shape): void {
  const next = randomSource(20261219);
  const files = new Map<string, string>();
  const workspaceRoot = { name: "bench-root", private: true, workspaces: ["packages/*"] };
  files.set("package.json", JSON.stringify(workspaceRoot, null, 2));

  for (let packageIndex = 0; packageIndex < shape.packages; packageIndex += 1) {
    const directory = packageDirectory(packageIndex);
    const publicFiles = publicFileCount(shape);
    const internalFiles = shape.filesPerPackage - 1 - publicFiles;
    files.set(directory + "/package.json", manifest(packageIndex, shape));

    const reexports = Array.from({ length: publicFiles }, (_, file) => {
      const exported = file === 0 ? "value" : "value as value" + file;
      return "export { " + exported + ' } from "./' + publicName(file) + '";';
    });
    files.set(directory + "/src/index.ts", reexports.join("\n") + "\n");

    for (let file = 0; file < publicFiles; file += 1) {
      const relative = file > 0 ? ["./" + publicName(next(file))] : [];
      const specifiers = [...relative, ...sharedSpecifiers(packageIndex, shape, next)];
      files.set(directory + "/src/" + publicName(file) + ".ts", moduleSource(specifiers));
    }

    for (let file = 0; file < internalFiles; file += 1) {
      const position = file % AREA_SIZE;
      const relative = publicFiles > 0 ? ["../" + publicName(next(publicFiles))] : [];
      if (position > 0) {
        relative.push("./module-" + pad(next(position), 2));
      }
      const specifiers = [...relative, ...sharedSpecifiers(packageIndex, shape, next)];
      files.set(directory + "/" + internalPath(file), moduleSource(specifiers));
    }
  }

  for (const [path, content] of files) {
    const target = join(root, path);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, content);
  }
}

function changedFile(shape: Shape, commit: number): string {
  const packageIndex = (commit * 37) % shape.packages;
  const internalFiles = shape.filesPerPackage - 1 - publicFileCount(shape);
  const file = internalFiles > 0 ? internalPath((commit * 7) % internalFiles) : "src/index.ts";
  return packageDirectory(packageIndex) + "/" + file;
}

function git(repository: string, args: string[]): void {
  const identity = ["-c", "user.name=Bench", "-c", "user.email=bench@example.invalid"];
  const result = spawnSync("git", [...identity, "-c", "commit.gpgsign=false", ...args], {
    cwd: repository,
    encoding: "utf-8",
  });
  if (result.status !== 0) {
    throw new Error("git " + args.join(" ") + " failed: " + result.stderr);
  }
}

function commitAll(repository: string, message: string): void {
  git(repository, ["add", "--all"]);
  git(repository, ["commit", "--quiet", "-m", message]);
}

function measure(binary: Binary, args: string[]): Measurement {
  const start = performance.now();
  const result = spawnSync(binary.path, ["affected", ...args], {
    cwd: binary.repository,
    encoding: "utf-8",
    maxBuffer: 256 * 1024 * 1024,
  });
  const wallMs = performance.now() - start;
  const envelope = JSON.parse(result.stdout);
  if (envelope.ok !== true) {
    throw new Error(binary.label + ": soll affected failed: " + JSON.stringify(envelope.errors));
  }
  const timing = envelope.timing;
  const reducerMs = (name: string): number =>
    timing.specifierReducers.items.find((item: { name: string }) => item.name === name)?.ms ?? 0;
  return {
    wallMs,
    totalMs: timing.totalMs,
    specifierReducersMs: timing.specifierReducers.totalMs,
    workspaceMs: reducerMs("Workspace"),
    externalFallbackMs: reducerMs("ExternalFallback"),
    tier1Hits: timing.factsCache?.tier1Hits ?? 0,
    tier2Hits: timing.factsCache?.tier2Hits ?? 0,
    misses: timing.factsCache?.misses ?? 0,
    affectedFiles: envelope.data.files.length,
    errors: envelope.errors.length,
  };
}

function median(values: number[]): number {
  const sorted = [...values].sort((left, right) => left - right);
  const middle = Math.floor(sorted.length / 2);
  return sorted.length % 2 === 1 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
}

function summary(runs: Measurement[]) {
  const column = (pick: (run: Measurement) => number) => runs.map(pick);
  return {
    wallMs: column((run) => Math.round(run.wallMs)),
    medianWallMs: Math.round(median(column((run) => run.wallMs))),
    medianTotalMs: median(column((run) => run.totalMs)),
    medianSpecifierReducersMs: median(column((run) => run.specifierReducersMs)),
    medianWorkspaceMs: median(column((run) => run.workspaceMs)),
    medianExternalFallbackMs: median(column((run) => run.externalFallbackMs)),
    tier1Hits: column((run) => run.tier1Hits),
    tier2Hits: column((run) => run.tier2Hits),
    misses: column((run) => run.misses),
    affectedFiles: column((run) => run.affectedFiles),
    errors: column((run) => run.errors),
  };
}

const { values } = parseArgs({
  args: process.argv.slice(2),
  options: {
    binary: { type: "string", multiple: true, default: [] },
    packages: { type: "string", default: "300" },
    "files-per-package": { type: "string", default: "50" },
    runs: { type: "string", default: "5" },
    workdir: { type: "string" },
    json: { type: "boolean", default: false },
    keep: { type: "boolean", default: false },
    help: { type: "boolean", default: false },
  },
  strict: true,
});

if (values.help || values.binary.length === 0) {
  console.log(USAGE);
  process.exit(values.help ? 0 : 2);
}

const shape: Shape = {
  packages: Number.parseInt(values.packages, 10),
  filesPerPackage: Number.parseInt(values["files-per-package"], 10),
};
const runs = Number.parseInt(values.runs, 10);
const workdir = resolve(
  values.workdir ?? join(import.meta.dirname, "..", "target", "tmp", "bench-warm-commit"),
);
const progress = (message: string) => console.error(message);

const binaries: Binary[] = values.binary.map((entry) => {
  const separator = entry.indexOf("=");
  if (separator < 1) {
    throw new Error("--binary needs <label>=<path>, got " + entry);
  }
  const label = entry.slice(0, separator);
  if (!LABEL_PATTERN.test(label) || label === TEMPLATE_DIRECTORY) {
    throw new Error(
      "the label must match " +
        LABEL_PATTERN +
        " and differ from " +
        TEMPLATE_DIRECTORY +
        ", got " +
        label,
    );
  }
  return { label, path: resolve(entry.slice(separator + 1)), repository: join(workdir, label) };
});

function prepareWorkdir(directory: string): void {
  const hasContent = existsSync(directory) && readdirSync(directory).length > 0;
  if (hasContent && !existsSync(join(directory, WORKDIR_MARKER))) {
    throw new Error(
      directory +
        " is not empty and has no " +
        WORKDIR_MARKER +
        " file. The script does not delete it.",
    );
  }
  rmSync(directory, { recursive: true, force: true });
  mkdirSync(directory, { recursive: true });
  writeFileSync(join(directory, WORKDIR_MARKER), "");
}

prepareWorkdir(workdir);
const template = join(workdir, TEMPLATE_DIRECTORY);
generate(template, shape);
const fileCount = shape.packages * (shape.filesPerPackage + 1) + 1;
progress("generated " + fileCount + " files in " + template);

const cold = new Map<string, Measurement>();
const warm = new Map<string, Measurement[]>();
for (const binary of binaries) {
  cpSync(template, binary.repository, { recursive: true });
  git(binary.repository, ["init", "--quiet"]);
  commitAll(binary.repository, "synthetic monorepo");
  cold.set(binary.label, measure(binary, ["--changed", changedFile(shape, 0)]));
  warm.set(binary.label, []);
  progress(binary.label + ": cold run " + Math.round(cold.get(binary.label)!.wallMs) + " ms");
}

for (let commit = 1; commit <= runs; commit += 1) {
  for (const binary of binaries) {
    const path = changedFile(shape, commit);
    appendFileSync(
      join(binary.repository, path),
      "export const revision" + commit + " = " + commit + ";\n",
    );
    commitAll(binary.repository, "change " + path);
    const run = measure(binary, ["--base", "HEAD~1"]);
    warm.get(binary.label)!.push(run);
    progress(binary.label + ": commit " + commit + " " + Math.round(run.wallMs) + " ms");
  }
}

const results = binaries.map((binary) => ({
  label: binary.label,
  coldWallMs: Math.round(cold.get(binary.label)!.wallMs),
  ...summary(warm.get(binary.label)!),
}));
const baseline = results[0];
const report = {
  shape: { ...shape, runs },
  results: results.map((result) => ({
    ...result,
    wallChangePercent:
      Math.round(((result.medianWallMs - baseline.medianWallMs) / baseline.medianWallMs) * 1000) /
      10,
  })),
};

if (values.json) {
  console.log(JSON.stringify(report, null, 2));
} else {
  for (const result of report.results) {
    console.log(result.label);
    console.log("  cold run wall:               " + result.coldWallMs + " ms");
    console.log("  warm run wall, each commit:  " + result.wallMs.join(", ") + " ms");
    console.log("  warm run wall, median:       " + result.medianWallMs + " ms");
    console.log("  change to the first binary:  " + result.wallChangePercent + " %");
    console.log("  timing.totalMs, median:      " + result.medianTotalMs + " ms");
    console.log("  specifier reducers, median:  " + result.medianSpecifierReducersMs + " ms");
    console.log("  Workspace reducer, median:   " + result.medianWorkspaceMs + " ms");
    console.log("  ExternalFallback, median:    " + result.medianExternalFallbackMs + " ms");
    console.log("  facts cache misses:          " + result.misses.join(", "));
    console.log("  affected files:              " + result.affectedFiles.join(", "));
    console.log("  errors:                      " + result.errors.join(", "));
  }
}

if (!values.keep) {
  rmSync(workdir, { recursive: true, force: true });
}

#!/usr/bin/env bun
/**
 * check-source-hash-rebuild.ts: check that adding or removing a file under crates/ changes SOLL_SOURCE_HASH (#173),
 * and that soll-cli and soll-napi embed the same hash.
 *
 * Usage: bun scripts/check-source-hash-rebuild.ts
 * Exit code: 0 when each check passes, 1 when a check fails, 2 on a setup or control failure.
 */
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

class SetupError extends Error {}

function git(cwd: string, args: string[]): string {
  const result = spawnSync("git", args, { cwd, encoding: "utf8", maxBuffer: 1 << 28 });
  if (result.status !== 0) {
    throw new SetupError(`git ${args.join(" ")} failed: ${result.stderr}`);
  }
  return result.stdout;
}

function copyTree(root: string, tree: string): void {
  const listed = git(root, ["ls-files", "-z", "--cached", "--others", "--exclude-standard"]);
  for (const file of listed.split("\0")) {
    if (file === "") continue;
    const source = path.join(root, file);
    if (!fs.lstatSync(source, { throwIfNoEntry: false })) continue;
    const target = path.join(tree, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.cpSync(source, target, { verbatimSymlinks: true });
  }
}

function newestBuildOutput(targetDir: string, crate: string): string {
  const buildDir = path.join(targetDir, "debug", "build");
  const candidates = fs
    .readdirSync(buildDir, { recursive: true, encoding: "utf8" })
    .filter((entry) => entry.includes(crate))
    .filter((entry) => path.basename(entry) === "output" || entry.endsWith(`run${path.sep}stdout`))
    .map((entry) => path.join(buildDir, entry))
    .filter((file) => fs.statSync(file).isFile())
    .filter((file) => fs.readFileSync(file, "utf8").includes("SOLL_SOURCE_HASH"))
    .sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs);
  if (candidates.length === 0) {
    throw new SetupError(`no build script output with SOLL_SOURCE_HASH under ${buildDir}`);
  }
  return candidates[0];
}

function readHash(targetDir: string, crate: string, label: string): string {
  const output = fs.readFileSync(newestBuildOutput(targetDir, crate), "utf8");
  const match = /^cargo:rustc-env=SOLL_SOURCE_HASH=(.*)$/m.exec(output);
  if (!match) throw new SetupError(`no SOLL_SOURCE_HASH line in the ${crate} build output at ${label}`);
  return match[1].trim();
}

function buildNapiAndReadHash(tree: string, targetDir: string): string {
  const start = performance.now();
  const build = spawnSync("cargo", ["build", "-q", "-p", "soll-napi"], {
    cwd: tree,
    stdio: "inherit",
    env: { ...process.env, CARGO_TARGET_DIR: targetDir },
  });
  const seconds = (performance.now() - start) / 1000;
  if (build.status !== 0) throw new SetupError("soll-napi build failed");
  const hash = readHash(targetDir, "soll-napi", "soll-napi");
  console.error(`soll-napi hash=${hash} build_seconds=${seconds.toFixed(1)}`);
  return hash;
}

function buildAndReadHash(tree: string, targetDir: string, label: string): string {
  const start = performance.now();
  const build = spawnSync("cargo", ["build", "-q", "-p", "soll-cli", "--bin", "soll"], {
    cwd: tree,
    stdio: "inherit",
    env: { ...process.env, CARGO_TARGET_DIR: targetDir },
  });
  const seconds = (performance.now() - start) / 1000;
  if (build.status !== 0) throw new SetupError(`build failed at ${label}`);
  const hash = readHash(targetDir, "soll-cli", label);
  const binary = fs.readFileSync(path.join(targetDir, "debug", "soll"));
  if (!binary.includes(hash)) {
    throw new SetupError(`binary does not contain the hash ${hash} at ${label}`);
  }
  console.error(`${label} hash=${hash} build_seconds=${seconds.toFixed(1)}`);
  return hash;
}

function run(): number {
  const root = git(process.cwd(), ["rev-parse", "--show-toplevel"]).trim();
  const givenDir = process.env.SOLL_HASH_CHECK_DIR;
  const work = givenDir ?? fs.mkdtempSync(path.join(os.tmpdir(), "soll-hash-check-"));
  try {
    return check(root, work, process.env.CARGO_TARGET_DIR ?? path.join(work, "target"));
  } finally {
    if (!givenDir) fs.rmSync(work, { recursive: true, force: true });
  }
}

function check(root: string, work: string, targetDir: string): number {
  const tree = path.join(work, "tree");
  fs.mkdirSync(tree, { recursive: true });
  copyTree(root, tree);
  const removed = git(root, ["ls-files", "crates/*/tests/*.rs"]).split("\n")[0];
  if (removed === "") throw new SetupError("no tracked test file under crates/*/tests");

  let failures = 0;
  const expectDifferent = (label: string, before: string, after: string): void => {
    if (before === after) {
      console.log(`FAIL: ${label}: hash unchanged (${before})`);
      failures += 1;
    } else {
      console.log(`ok: ${label}: ${before} -> ${after}`);
    }
  };
  const expectSame = (label: string, before: string, after: string): void => {
    if (before !== after) {
      console.log(`FAIL: ${label}: ${before} != ${after}`);
      failures += 1;
    } else {
      console.log(`ok: ${label}: ${before}`);
    }
  };
  const build = (label: string): string => buildAndReadHash(tree, targetDir, label);
  const inTree = (file: string): string => path.join(tree, file);

  const added = "crates/core/tests/source_hash_probe_added.rs";
  const probe = "crates/core/tests/source_hash_probe.txt";

  const h0 = build("base");
  build("noop");

  fs.appendFileSync(inTree("crates/cli/src/lib.rs"), "\n");
  const h1 = build("modified_existing_file");
  if (h0 === h1) {
    console.log("control failed: a changed source file did not change the hash");
    return 2;
  }

  fs.writeFileSync(inTree(added), "#[test]\nfn source_hash_probe() {}\n");
  const h2 = build("added_file");
  expectDifferent(`adding ${added}`, h1, h2);

  fs.rmSync(inTree(added));
  const h3 = build("removed_added_file");
  expectDifferent(`removing ${added}`, h2, h3);
  expectSame("tree equal to the modified tree", h1, h3);

  fs.rmSync(inTree(removed));
  const h4 = build("removed_existing_file");
  expectDifferent(`removing ${removed}`, h3, h4);

  fs.writeFileSync(inTree(probe), "probe\n");
  build("added_non_rust_file");
  fs.rmSync(inTree(probe));

  build("before_new_directory");
  const newDirectory = "crates/core/source_hash_probe_dir";
  if (fs.existsSync(inTree(newDirectory))) throw new SetupError(`${newDirectory} exists already`);
  fs.mkdirSync(inTree(newDirectory));
  fs.writeFileSync(inTree(`${newDirectory}/probe.rs`), "pub fn source_hash_probe() {}\n");
  const h5 = build("added_file_in_new_directory");
  expectDifferent(`adding the first file of ${newDirectory}`, h4, h5);

  fs.rmSync(inTree(newDirectory), { recursive: true });
  const h6 = build("removed_new_directory");
  expectSame("tree equal to the tree before the new directory", h4, h6);

  expectSame("soll-napi hash equal to the soll-cli hash", h4, buildNapiAndReadHash(tree, targetDir));

  console.log(`failures: ${failures}`);
  return failures === 0 ? 0 : 1;
}

try {
  process.exitCode = run();
} catch (error) {
  if (!(error instanceof SetupError)) throw error;
  console.error(error.message);
  process.exitCode = 2;
}

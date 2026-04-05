#!/usr/bin/env node
/**
 * Builds the filescope-napi Rust crate and copies the resulting binary
 * into this package directory so it can be loaded by index.js.
 *
 * Usage:
 *   node build.mjs            # debug build (default)
 *   node build.mjs --release  # release build
 *
 * After running, the native module is loadable via:
 *   require('@file-scopr/native')
 */

import { execSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync } from "node:fs";
import { resolve, join } from "node:path";
import { platform, arch } from "node:os";

const __dirname = new URL(".", import.meta.url).pathname;

const isRelease = process.argv.includes("--release");
const profile = isRelease ? "release" : "debug";
const cargoFlags = isRelease ? "--release" : "";

// Workspace root is 2 directories up from crates/napi/.
const workspaceRoot = resolve(__dirname, "..", "..");

console.log(`==> Building filescope-napi (${profile})...`);
execSync(`cargo build ${cargoFlags} -p filescope-napi`, {
  cwd: workspaceRoot,
  stdio: "inherit",
});

const os = platform();
const rawArch = arch();

// Normalize to Node.js platform/arch naming.
const archNorm = rawArch === "x64" ? "x64" : rawArch === "arm64" ? "arm64" : rawArch;

/** @type {Record<string, { src: string; dest: string }>} */
const platformMap = {
  darwin: {
    src: `libfilescope_napi.dylib`,
    dest: `filescope-napi.darwin-${archNorm}.node`,
  },
  linux: {
    src: `libfilescope_napi.so`,
    dest: `filescope-napi.linux-${archNorm}-gnu.node`,
  },
  win32: {
    src: `filescope_napi.dll`,
    dest: `filescope-napi.win32-${archNorm}-msvc.node`,
  },
};

const entry = platformMap[os];
if (!entry) {
  console.error(`Unsupported platform: ${os}`);
  process.exit(1);
}

const srcPath = join(workspaceRoot, "target", profile, entry.src);
if (!existsSync(srcPath)) {
  console.error(`ERROR: expected build output at ${srcPath} — did cargo build succeed?`);
  process.exit(1);
}

const destPath = join(__dirname, entry.dest);
console.log(`==> Copying ${srcPath} → ${destPath}`);
copyFileSync(srcPath, destPath);

console.log(`==> Done. Native binary available at ${destPath}`);
console.log(`    Load via: require('@file-scopr/native')`);

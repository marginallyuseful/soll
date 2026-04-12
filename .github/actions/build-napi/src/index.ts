import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as io from "@actions/io";
import { join } from "path";

interface TargetInfo {
  /** Platform name for the .node file (e.g., "darwin-arm64"). */
  platformName: string;
  /** File extension of the compiled library on this platform. */
  libExt: string;
  /** Whether this target needs cargo-zigbuild. */
  zigbuild: boolean;
}

const TARGET_MAP: Record<string, TargetInfo> = {
  "aarch64-apple-darwin": {
    platformName: "darwin-arm64",
    libExt: ".dylib",
    zigbuild: false,
  },
  "x86_64-apple-darwin": {
    platformName: "darwin-x64",
    libExt: ".dylib",
    zigbuild: false,
  },
  "x86_64-unknown-linux-gnu": {
    platformName: "linux-x64-gnu",
    libExt: ".so",
    zigbuild: false,
  },
  "aarch64-unknown-linux-gnu": {
    platformName: "linux-arm64-gnu",
    libExt: ".so",
    zigbuild: true,
  },
  "x86_64-unknown-linux-musl": {
    platformName: "linux-x64-musl",
    libExt: ".so",
    zigbuild: true,
  },
  "aarch64-unknown-linux-musl": {
    platformName: "linux-arm64-musl",
    libExt: ".so",
    zigbuild: true,
  },
};

async function run(): Promise<void> {
  try {
    const target = core.getInput("target", { required: true });
    const info = TARGET_MAP[target];
    if (!info) {
      throw new Error(`Unsupported target: ${target}`);
    }

    const nodeFileName = `native.${info.platformName}.node`;
    const artifactNameStr = `napi-${info.platformName}`;

    core.info(
      `Building NAPI for ${target} → ${nodeFileName} (artifact: ${artifactNameStr})`,
    );

    await exec.exec("rustup", ["target", "add", target]);

    const buildArgs = info.zigbuild
      ? ["zigbuild", "--release", "-p", "filescope-napi", "--target", target]
      : ["build", "--release", "-p", "filescope-napi", "--target", target];

    await exec.exec("cargo", buildArgs);

    // Locate the compiled library — always prefixed with "lib" on unix
    const libName = `libfilescope_napi${info.libExt}`;
    const srcLib = join("target", target, "release", libName);

    // Copy and rename to .node file
    const stagingDir = join("staging", artifactNameStr);
    await io.mkdirP(stagingDir);
    const destNode = join(stagingDir, nodeFileName);
    await io.cp(srcLib, destNode);

    const artifact = await import("@actions/artifact");
    const client = new artifact.DefaultArtifactClient();
    await client.uploadArtifact(artifactNameStr, [destNode], stagingDir);

    core.setOutput("artifact-name", artifactNameStr);
    core.setOutput("node-file", nodeFileName);
    core.info(`Uploaded artifact: ${artifactNameStr}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

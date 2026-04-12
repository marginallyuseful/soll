import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as io from "@actions/io";
import { join } from "path";

/** Map target triple to a human-readable artifact name. */
function artifactName(target: string): string {
  const map: Record<string, string> = {
    "aarch64-apple-darwin": "soll-darwin-arm64",
    "x86_64-apple-darwin": "soll-darwin-x64",
    "x86_64-unknown-linux-gnu": "soll-linux-x64-gnu",
    "aarch64-unknown-linux-gnu": "soll-linux-arm64-gnu",
    "x86_64-unknown-linux-musl": "soll-linux-x64-musl",
    "aarch64-unknown-linux-musl": "soll-linux-arm64-musl",
  };
  return map[target] ?? `soll-${target}`;
}

/** Whether this target needs cargo-zigbuild for cross-compilation. */
function needsZigbuild(target: string): boolean {
  return (
    target.includes("aarch64-unknown-linux") ||
    target.includes("musl")
  );
}

async function run(): Promise<void> {
  try {
    const target = core.getInput("target", { required: true });
    const name = artifactName(target);

    core.info(`Building CLI for ${target} (artifact: ${name})`);

    // Add the target if not already installed
    await exec.exec("rustup", ["target", "add", target]);

    const buildArgs = needsZigbuild(target)
      ? ["zigbuild", "--release", "-p", "filescope-cli", "--target", target]
      : ["build", "--release", "-p", "filescope-cli", "--target", target];

    await exec.exec("cargo", buildArgs);

    // Locate the binary
    const ext = target.includes("windows") ? ".exe" : "";
    const srcBin = join("target", target, "release", `filescope${ext}`);

    // Rename to soll and stage for upload
    const stagingDir = join("staging", name);
    await io.mkdirP(stagingDir);
    const destBin = join(stagingDir, `soll${ext}`);
    await io.cp(srcBin, destBin);

    // Make executable
    if (!target.includes("windows")) {
      await exec.exec("chmod", ["+x", destBin]);
    }

    // Generate SHA256 checksum
    let sha256 = "";
    await exec.exec("shasum", ["-a", "256", destBin], {
      listeners: {
        stdout: (data) => (sha256 += data.toString()),
      },
    });
    const checksum = sha256.trim().split(/\s+/)[0];
    core.info(`SHA256: ${checksum}`);

    // Write checksum file
    const { writeFileSync } = await import("fs");
    writeFileSync(join(stagingDir, "sha256.txt"), `${checksum}  soll${ext}\n`);

    // Upload as artifact
    const artifact = await import("@actions/artifact");
    const artifactClient = new artifact.DefaultArtifactClient();
    await artifactClient.uploadArtifact(name, [destBin, join(stagingDir, "sha256.txt")], stagingDir);

    core.setOutput("artifact-name", name);
    core.info(`Uploaded artifact: ${name}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

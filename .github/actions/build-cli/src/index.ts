import * as core from "@actions/core";
import * as exec from "@actions/exec";
import * as io from "@actions/io";
import { join } from "path";

/** Map target triple to a human-readable artifact name. */
function artifactName(target: string): string {
  const map: Record<string, string> = {
    "aarch64-apple-darwin": "soll-darwin-arm64",
    "x86_64-unknown-linux-gnu": "soll-linux-x64-gnu",
    "aarch64-unknown-linux-gnu": "soll-linux-arm64-gnu",
  };
  return map[target] ?? `soll-${target}`;
}

async function run(): Promise<void> {
  try {
    const target = core.getInput("target", { required: true });
    const name = artifactName(target);

    core.info(`Building CLI for ${target} (artifact: ${name})`);

    // Add the target if not already installed
    await exec.exec("rustup", ["target", "add", target]);

    await exec.exec("cargo", ["build", "--release", "-p", "soll-cli", "--target", target]);

    // Locate the binary
    const ext = target.includes("windows") ? ".exe" : "";
    const srcBin = join("target", target, "release", `soll${ext}`);

    // Stage for upload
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

    // Upload as artifact. This binary is only ever consumed by later jobs
    // in the same workflow run (publish-npm-cli, publish-homebrew, etc.), so
    // retain it for the minimum GitHub allows rather than the 90-day
    // default — otherwise these intra-run artifacts accumulate indefinitely
    // and eat into the org's Actions storage quota.
    const artifact = await import("@actions/artifact");
    const artifactClient = new artifact.DefaultArtifactClient();
    await artifactClient.uploadArtifact(
      name,
      [destBin, join(stagingDir, "sha256.txt")],
      stagingDir,
      { retentionDays: 1 },
    );

    core.setOutput("artifact-name", name);
    core.info(`Uploaded artifact: ${name}`);
  } catch (error) {
    core.setFailed(error instanceof Error ? error.message : String(error));
  }
}

run();

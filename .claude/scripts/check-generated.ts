/**
 * Stop hook that checks generated file freshness via soll.
 *
 * Runs `cargo run --bin soll -- check generated --strict` and prints
 * actionable errors (including @soll-command hints) when stale files
 * are detected. Exits 0 silently when no [plugins.generated] config
 * exists or all files are fresh.
 */

import { existsSync } from "fs";

// Early exit: no soll.toml or no generated plugin configured.
if (!existsSync("soll.toml")) {
  process.exit(0);
}

const toml = await Bun.file("soll.toml").text();
if (!toml.includes("[plugins.generated]")) {
  process.exit(0);
}

const result = Bun.spawnSync(
  [
    "cargo",
    "run",
    "--release",
    "--bin",
    "soll",
    "--",
    "check",
    "generated",
    "--strict",
  ],
  { stdout: "pipe", stderr: "inherit" },
);

if (result.exitCode === 0) {
  process.exit(0);
}

// Parse JSON output and print actionable errors.
interface StaleEntry {
  dist: string;
  expected_hash: string;
  actual_hash: string;
  command?: string;
}

interface UnstampedEntry {
  dist: string;
  command?: string;
}

interface CheckOutput {
  data?: {
    stale?: StaleEntry[];
    unstamped?: UnstampedEntry[];
  };
}

try {
  const output: CheckOutput = JSON.parse(result.stdout.toString());
  const stale = output.data?.stale ?? [];
  const unstamped = output.data?.unstamped ?? [];

  if (stale.length > 0 || unstamped.length > 0) {
    console.error("\nStale generated files detected:\n");

    for (const entry of stale) {
      console.error(
        `  ${entry.dist} (expected ${entry.expected_hash}, got ${entry.actual_hash})`,
      );
      if (entry.command) {
        console.error(`    regenerate: ${entry.command}`);
      }
    }

    for (const entry of unstamped) {
      console.error(`  ${entry.dist} (unstamped — no hash found)`);
      if (entry.command) {
        console.error(`    regenerate: ${entry.command}`);
      }
    }

    // Collect unique commands and print a fix-it summary.
    const commands = new Set<string>();
    for (const entry of [...stale, ...unstamped]) {
      if (entry.command) commands.add(entry.command);
    }
    if (commands.size > 0) {
      console.error("To fix, run:");
      for (const cmd of commands) {
        console.error(`  ${cmd}`);
      }
    }
    console.error("");
  }
} catch {
  // If JSON parsing fails, the raw soll output was already on stderr.
}

process.exit(1);

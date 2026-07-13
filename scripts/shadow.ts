#!/usr/bin/env bun
/**
 * Thin CLI for the shadow harness.
 *
 * Subcommands:
 * - run --repo <name> --repo-root <path> --changes <changes.json> [--out docs/validation/results] [--quarantine <quarantine.json>]
 * - check-results [--out docs/validation/results]
 * - report [--out docs/validation/results] [--tags docs/validation/miss-tags.json]
 *           [--report-json docs/validation/report.json] [--report-md docs/validation/soundness-shadow-report.md]
 * - check-report [--report-json docs/validation/report.json]
 */

import { runRepo, checkResults, generateReport, checkReport } from "./shadow/cli.ts";
import { readFileSync } from "node:fs";

function parseArgs(): { command: string; args: Record<string, string> } {
  const argv = process.argv.slice(2);
  if (argv.length === 0) {
    printUsage();
    process.exit(1);
  }

  const command = argv[0];
  const args: Record<string, string> = {};

  for (let i = 1; i < argv.length; i++) {
    if (argv[i].startsWith("--")) {
      const key = argv[i].slice(2);
      const value = argv[i + 1];
      if (!value || value.startsWith("--")) {
        console.error(`Missing value for --${key}`);
        process.exit(1);
      }
      args[key] = value;
      i++;
    }
  }

  return { command, args };
}

function printUsage(): void {
  console.error(`Usage: bun scripts/shadow.ts <command> [options]

Commands:
  run --repo <name> --repo-root <path> --changes <changes.json> [--out docs/validation/results] [--quarantine <quarantine.json>]
    Run the replay driver on one repo.

  check-results [--out docs/validation/results]
    Validate that all REPOS have valid results files. Exits non-zero on problems.

  report [--out docs/validation/results] [--tags docs/validation/miss-tags.json]
         [--report-json docs/validation/report.json] [--report-md docs/validation/soundness-shadow-report.md]
    Aggregate all results into a report.

  check-report [--report-json docs/validation/report.json]
    Validate the report. Exits non-zero on problems.
`);
}

async function main(): Promise<void> {
  const { command, args } = parseArgs();

  if (command === "run") {
    const repo = args["repo"];
    const repoRoot = args["repo-root"];
    const changes = args["changes"];
    const outDir = args["out"] ?? "docs/validation/results";
    const quarantinePath = args["quarantine"];

    if (!repo || !repoRoot || !changes) {
      console.error("run requires --repo, --repo-root, and --changes");
      process.exit(1);
    }

    let quarantine: string[] | undefined;
    if (quarantinePath) {
      const quarantineJson = readFileSync(quarantinePath, "utf8");
      quarantine = JSON.parse(quarantineJson) as string[];
    }

    await runRepo(repo, repoRoot, changes, outDir, undefined, quarantine);
    console.log(`Results written to ${outDir}/${repo}.json`);
  } else if (command === "check-results") {
    const outDir = args["out"] ?? "docs/validation/results";
    const problems = checkResults(outDir);

    if (problems.length > 0) {
      console.error("check-results FAILED:\n");
      for (const p of problems) {
        console.error(`  - ${p}`);
      }
      process.exit(1);
    }

    console.log("check-results: all results valid");
  } else if (command === "report") {
    const outDir = args["out"] ?? "docs/validation/results";
    const tagsPath = args["tags"] ?? "docs/validation/miss-tags.json";
    const reportJsonPath = args["report-json"] ?? "docs/validation/report.json";
    const reportMdPath = args["report-md"] ?? "docs/validation/soundness-shadow-report.md";

    generateReport(outDir, tagsPath, reportJsonPath, reportMdPath);
    console.log(`Report generated: ${reportJsonPath} and ${reportMdPath}`);
  } else if (command === "check-report") {
    const reportJsonPath = args["report-json"] ?? "docs/validation/report.json";
    const problems = checkReport(reportJsonPath);

    if (problems.length > 0) {
      console.error("check-report FAILED:\n");
      for (const p of problems) {
        console.error(`  - ${p}`);
      }
      process.exit(1);
    }

    console.log("check-report: report is valid");
  } else {
    console.error(`Unknown command: ${command}`);
    printUsage();
    process.exit(1);
  }
}

main().catch((e) => {
  console.error(`Fatal error: ${(e as Error).message}`);
  if ((e as Error).stack) {
    console.error((e as Error).stack);
  }
  process.exit(1);
});

#!/usr/bin/env node
/**
 * CLI entry point for the tsc-oracle tool.
 *
 * Usage:
 *   node packages/tsc-oracle/dist/cli.js \
 *     --root <path> --changed <rel-path> [--exclude-prefix <prefix>]...
 *
 * Output: JSON to stdout in the shape of {@link OracleOutput}.
 */

import { parseArgs, collectTsFiles, buildGraph } from "-/packages/tsc-oracle/src/index.ts";

const cliArgs = parseArgs(process.argv.slice(2));
const files = collectTsFiles(cliArgs.root, cliArgs.excludePrefixes);
const output = buildGraph(cliArgs.root, files, cliArgs.changed);
process.stdout.write(JSON.stringify(output) + "\n");

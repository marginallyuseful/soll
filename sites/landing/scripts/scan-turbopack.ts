#!/usr/bin/env bun
/**
 * Scans turbopack production build output and writes chunk-to-source
 * mappings to the soll bundler plugin store.
 *
 * Usage: bun sites/landing/scripts/scan-turbopack.ts [buildDir]
 */
import { scanTurbopack } from "../../../packages/turbopack/src/index.ts";

const buildDir = process.argv[2] || ".next";

scanTurbopack({ buildDir });

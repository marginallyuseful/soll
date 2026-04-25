#!/usr/bin/env node
import { scanTurbopack } from "./dist/index.js";

const buildDir = process.argv[2] || ".next";

try {
  scanTurbopack({ buildDir });
} catch (err) {
  console.error(`soll-turbopack: ${err.message}`);
  process.exit(1);
}

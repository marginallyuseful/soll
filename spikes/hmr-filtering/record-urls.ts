/**
 * record-urls.ts
 *
 * Launches Vite and Next.js dev servers one at a time, opens a page with
 * Playwright, records every HTTP response URL the browser receives, then
 * categorizes each URL as "application" or "infrastructure".
 *
 * Writes the full result to result.json.
 *
 * Usage: bun run record-urls.ts
 */

import { chromium } from "playwright";
import { spawn, type ChildProcess } from "child_process";
import { writeFile } from "fs/promises";
import { join, dirname } from "path";
import { fileURLToPath } from "url";

const __dirname = dirname(fileURLToPath(import.meta.url));

/** A single recorded response. */
interface ResponseRecord {
  url: string;
  status: number;
  contentType: string;
}

/** Wait for a dev server to be ready by polling the URL. */
async function waitForServer(
  url: string,
  timeoutMs: number = 60_000,
): Promise<void> {
  const start = Date.now();
  while (Date.now() - start < timeoutMs) {
    try {
      const resp = await fetch(url);
      if (resp.ok || resp.status === 304) return;
    } catch {
      // not ready yet
    }
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`Server at ${url} did not become ready within ${timeoutMs}ms`);
}

/** Start a dev server process and return it. */
function startServer(
  cwd: string,
  command: string,
  args: string[],
  env: Record<string, string> = {},
): ChildProcess {
  const proc = spawn(command, args, {
    cwd,
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, ...env },
  });

  // Forward output for debugging
  proc.stdout?.on("data", (data: Buffer) => {
    const text = data.toString().trim();
    if (text) console.log(`  [server] ${text}`);
  });
  proc.stderr?.on("data", (data: Buffer) => {
    const text = data.toString().trim();
    if (text) console.log(`  [server:err] ${text}`);
  });

  return proc;
}

/** Record all response URLs from loading a page. */
async function recordUrls(pageUrl: string): Promise<ResponseRecord[]> {
  const browser = await chromium.launch({ headless: true });
  const context = await browser.newContext();
  const page = await context.newPage();

  const responses: ResponseRecord[] = [];

  page.on("response", (response) => {
    responses.push({
      url: response.url(),
      status: response.status(),
      contentType: response.headers()["content-type"] ?? "",
    });
  });

  await page.goto(pageUrl, { waitUntil: "networkidle" });

  // Give a moment for any late WebSocket upgrades or lazy requests
  await page.waitForTimeout(2000);

  await browser.close();
  return responses;
}

/** Kill a process tree. */
function killProcess(proc: ChildProcess): void {
  try {
    // Kill the process group if possible
    if (proc.pid) {
      process.kill(-proc.pid, "SIGTERM");
    }
  } catch {
    try {
      proc.kill("SIGTERM");
    } catch {
      // already dead
    }
  }
}

// ── Main ──────────────────────────────────────────────────────────────

const vitePort = 19173;
const nextPort = 19174;

console.log("=== Spike 8: HMR URL Filtering ===\n");

// ── Part 1: Vite ──────────────────────────────────────────────────────

console.log("--- Part 1: Vite dev server ---");
console.log(`Installing Vite app deps...`);

const viteAppDir = join(__dirname, "vite-app");
const nextAppDir = join(__dirname, "nextjs-app");

// Install deps for both apps
const { spawnSync } = await import("child_process");
spawnSync("bun", ["install"], { cwd: viteAppDir, stdio: "inherit" });
spawnSync("bun", ["install"], { cwd: nextAppDir, stdio: "inherit" });

console.log(`Starting Vite dev server on port ${vitePort}...`);
const viteProc = startServer(viteAppDir, "npx", ["vite", "--port", String(vitePort), "--strictPort"], {
  BROWSER: "none",
});

// Start in own process group so we can kill the tree
try {
  await waitForServer(`http://localhost:${vitePort}`);
  console.log("Vite server ready. Recording URLs...");
  var viteResponses = await recordUrls(`http://localhost:${vitePort}`);
  console.log(`Recorded ${viteResponses.length} responses from Vite.\n`);
} finally {
  killProcess(viteProc);
  // Also try direct kill
  viteProc.kill("SIGTERM");
  await new Promise((r) => setTimeout(r, 1000));
}

// ── Part 2: Next.js ───────────────────────────────────────────────────

console.log("--- Part 2: Next.js dev server ---");
console.log(`Starting Next.js dev server on port ${nextPort}...`);
const nextProc = startServer(nextAppDir, "npx", ["next", "dev", "--port", String(nextPort)], {
  BROWSER: "none",
});

let nextResponses: ResponseRecord[];
try {
  await waitForServer(`http://localhost:${nextPort}`, 120_000);
  console.log("Next.js server ready. Recording URLs...");
  nextResponses = await recordUrls(`http://localhost:${nextPort}`);
  console.log(`Recorded ${nextResponses.length} responses from Next.js.\n`);
} finally {
  killProcess(nextProc);
  nextProc.kill("SIGTERM");
  await new Promise((r) => setTimeout(r, 1000));
}

// ── Part 3: Categorize ───────────────────────────────────────────────

/**
 * Categorizes a URL as "application" or "infrastructure".
 *
 * Infrastructure URLs are those injected by the dev server for HMR, client
 * runtime, error overlays, React refresh, and internal tooling. Application
 * URLs are the user's actual source files and assets.
 */
function categorize(
  url: string,
  server: "vite" | "nextjs",
): "application" | "infrastructure" {
  const u = new URL(url);
  const path = u.pathname;

  if (server === "vite") {
    // Vite infrastructure patterns
    if (path.startsWith("/@vite/")) return "infrastructure";
    if (path.startsWith("/@react-refresh")) return "infrastructure";
    if (path.startsWith("/@id/")) return "infrastructure";
    if (path.includes("node_modules/.vite/")) return "infrastructure";
    if (path.includes("node_modules/")) return "infrastructure";
    if (path === "/vite.svg" || path === "/favicon.ico") return "infrastructure";
    // Vite HMR client
    if (path.includes("@vite/client")) return "infrastructure";
  }

  if (server === "nextjs") {
    // Next.js infrastructure patterns
    if (path.startsWith("/_next/static/chunks/webpack")) return "infrastructure";
    if (path.startsWith("/_next/static/chunks/react-refresh")) return "infrastructure";
    if (path.startsWith("/_next/static/chunks/node_modules")) return "infrastructure";
    if (path.startsWith("/_next/static/chunks/polyfills")) return "infrastructure";
    if (path.startsWith("/_next/static/development/")) return "infrastructure";
    if (path.startsWith("/_next/static/css/")) return "infrastructure";
    if (path.startsWith("/_next/static/media/")) return "infrastructure";
    if (path.includes("hot-update")) return "infrastructure";
    if (path.startsWith("/__nextjs")) return "infrastructure";
    if (path === "/_next/webpack-hmr") return "infrastructure";
    if (path === "/favicon.ico") return "infrastructure";
    // Next.js internal chunks (framework, main, app, etc.)
    if (path.startsWith("/_next/static/chunks/")) return "infrastructure";
    if (path.startsWith("/_next/")) return "infrastructure";
  }

  return "application";
}

function categorizeAll(
  responses: ResponseRecord[],
  server: "vite" | "nextjs",
) {
  return responses.map((r) => ({
    ...r,
    category: categorize(r.url, server),
    path: new URL(r.url).pathname + new URL(r.url).search,
  }));
}

const viteCategorized = categorizeAll(viteResponses, "vite");
const nextCategorized = categorizeAll(nextResponses, "nextjs");

// ── Print summary ─────────────────────────────────────────────────────

function printSummary(
  label: string,
  categorized: ReturnType<typeof categorizeAll>,
) {
  console.log(`\n=== ${label} ===`);
  const infra = categorized.filter((r) => r.category === "infrastructure");
  const app = categorized.filter((r) => r.category === "application");
  console.log(`  Total: ${categorized.length}`);
  console.log(`  Infrastructure: ${infra.length}`);
  console.log(`  Application: ${app.length}`);
  console.log(`\n  Infrastructure URLs:`);
  for (const r of infra) {
    console.log(`    [${r.status}] ${r.path}`);
  }
  console.log(`\n  Application URLs:`);
  for (const r of app) {
    console.log(`    [${r.status}] ${r.path}`);
  }
}

printSummary("Vite", viteCategorized);
printSummary("Next.js", nextCategorized);

// ── Extract unique infrastructure path patterns ───────────────────────

function extractPatterns(
  categorized: ReturnType<typeof categorizeAll>,
): string[] {
  const infra = categorized.filter((r) => r.category === "infrastructure");
  return [...new Set(infra.map((r) => r.path))];
}

const viteInfraPatterns = extractPatterns(viteCategorized);
const nextInfraPatterns = extractPatterns(nextCategorized);

// ── Write result.json ─────────────────────────────────────────────────

const result = {
  vite: {
    totalUrls: viteCategorized.length,
    infrastructure: viteCategorized
      .filter((r) => r.category === "infrastructure")
      .map((r) => ({
        path: r.path,
        status: r.status,
        contentType: r.contentType,
      })),
    application: viteCategorized
      .filter((r) => r.category === "application")
      .map((r) => ({
        path: r.path,
        status: r.status,
        contentType: r.contentType,
      })),
    infrastructurePatterns: viteInfraPatterns,
  },
  nextjs: {
    totalUrls: nextCategorized.length,
    infrastructure: nextCategorized
      .filter((r) => r.category === "infrastructure")
      .map((r) => ({
        path: r.path,
        status: r.status,
        contentType: r.contentType,
      })),
    application: nextCategorized
      .filter((r) => r.category === "application")
      .map((r) => ({
        path: r.path,
        status: r.status,
        contentType: r.contentType,
      })),
    infrastructurePatterns: nextInfraPatterns,
  },
  proposedHmrPatterns: [
    // Vite patterns
    "/@vite/**",
    "/@react-refresh",
    "/@id/**",
    "/node_modules/.vite/**",
    "/node_modules/**",
    // Next.js patterns
    "/_next/**",
    "/__nextjs/**",
    "/**/*hot-update*",
    // Common
    "/favicon.ico",
  ],
};

const resultPath = join(__dirname, "result.json");
await writeFile(resultPath, JSON.stringify(result, null, 2) + "\n", "utf8");
console.log(`\nResult written to ${resultPath}`);

// ── Propose patterns ──────────────────────────────────────────────────

console.log("\n=== Proposed hmrPatterns (default filter list) ===");
for (const pattern of result.proposedHmrPatterns) {
  console.log(`  ${pattern}`);
}

console.log("\nDone.");
process.exit(0);

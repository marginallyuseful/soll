/**
 * Pinned OSS repository constants for the Jest adapter OSS test suite.
 *
 * Each entry is a { name, url, commit } triple consumed by CloneManager.ensure().
 *
 * IMPORTANT: Pin `commit` to a specific SHA before enabling these tests in CI:
 *
 *   git ls-remote https://github.com/vercel/swr HEAD
 *   # → copy the SHA and replace 'main' below
 *
 * Using branch names (e.g. 'main') is acceptable for local development but
 * makes test results non-deterministic across runs.
 */

/** vercel/swr — single-package React data-fetching library. */
export const SWR = {
  name: "swr",
  url: "https://github.com/vercel/swr",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

/**
 * jestjs/jest — the Jest test runner itself.
 *
 * Yarn workspaces monorepo with 50+ packages.  Well-known package
 * structure (jest-util, jest-circus, jest-fake-timers, etc.) makes it
 * ideal for cross-package and leaf-isolation scenarios.
 */
export const JEST_MONOREPO = {
  name: "jest-monorepo",
  url: "https://github.com/jestjs/jest",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

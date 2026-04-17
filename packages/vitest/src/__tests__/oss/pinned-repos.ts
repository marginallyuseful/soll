/**
 * Pinned OSS repository constants for the Vitest adapter OSS test suite.
 *
 * Each entry is a { name, url, commit } triple consumed by CloneManager.ensure().
 *
 * All repos listed here use Vitest as their test runner.
 *
 * IMPORTANT: Pin `commit` to a specific SHA before enabling these tests in CI:
 *
 *   git ls-remote https://github.com/pmndrs/zustand HEAD
 *   # → copy the SHA and replace 'main' below
 *
 * Using branch names (e.g. 'main') is acceptable for local development but
 * makes test results non-deterministic across runs.
 */

/**
 * pmndrs/zustand — small React state management library.
 *
 * Single-package repo using Vitest.  Compact file count makes it
 * ideal for leaf-change and zero-change scenarios.
 */
export const ZUSTAND = {
  name: "zustand",
  url: "https://github.com/pmndrs/zustand",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

/**
 * vitejs/vite — the Vite build tool itself.
 *
 * Monorepo with multiple packages (vite, create-vite, plugin-legacy,
 * plugin-react, etc.).  Uses Vitest for testing.  Well-known package
 * structure makes it ideal for cross-package and leaf-isolation scenarios.
 */
export const VITE_MONOREPO = {
  name: "vite-monorepo",
  url: "https://github.com/vitejs/vite",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

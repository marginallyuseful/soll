/**
 * Pinned OSS repository constants for the Playwright adapter OSS test suite.
 *
 * Each entry is a { name, url, commit } triple consumed by CloneManager.ensure().
 *
 * All repos listed here use Vite as their build tool and have Playwright (or
 * vitest-driven browser) e2e tests.  The tests exercise the chunk overlay
 * pipeline: source -> chunk -> test edges bridging files that would otherwise
 * have no import-graph connection.
 *
 * IMPORTANT: Pin `commit` to a specific SHA before enabling these tests in CI:
 *
 *   git ls-remote https://github.com/vitejs/vite HEAD
 *   # -> copy the SHA and replace 'main' below
 *
 * Using branch names (e.g. 'main') is acceptable for local development but
 * makes test results non-deterministic across runs.
 */

/**
 * vitejs/vite -- the Vite build tool itself.
 *
 * Large monorepo with `playground/` apps that each contain a Vite config
 * and e2e test specs driven by vitest + Playwright.  The e2e test files
 * import `~utils` (a Playwright `page` object), NOT the app source
 * directly -- making this the canonical example of the gap that chunk
 * overlays bridge.
 */
export const VITE_MONOREPO = {
  name: "vite-monorepo",
  url: "https://github.com/vitejs/vite",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

/**
 * vitejs/vite-plugin-react-swc -- Vite plugin for React with SWC.
 *
 * Small single-package repo with a `playground/` app and a
 * `playwright.config.ts` for e2e tests.  Compact file count
 * makes it ideal for verifying chunk overlay wiring in a
 * minimal setup.
 */
export const VITE_PLUGIN_REACT_SWC = {
  name: "vite-plugin-react-swc",
  url: "https://github.com/vitejs/vite-plugin-react-swc",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

/**
 * module-federation/vite -- Module Federation plugin for Vite.
 *
 * Monorepo with `playwright.config.ts` and e2e tests in `tests/`.
 * Exercises chunk overlay with federated module boundaries --
 * a real-world pattern where chunk boundaries are dynamic and
 * cross application boundaries.
 */
export const MODULE_FEDERATION_VITE = {
  name: "module-federation-vite",
  url: "https://github.com/module-federation/vite",
  /** Pin to a specific commit SHA before CI use. */
  commit: "main",
} as const;

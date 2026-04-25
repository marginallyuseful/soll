/** Configuration for the soll Playwright fixture. */
export interface SollPlaywrightConfig {
  /** Glob patterns for tests that always run regardless of mapping. */
  alwaysRun?: string[];
  /** Base branch for git diff (auto-detected if omitted). */
  baseBranch?: string;
  /** Additional in-scope origins for recording. */
  inScopeOrigins?: string[];
  /** URL patterns for HMR/dev-server infrastructure to ignore. */
  hmrPatterns?: RegExp[];
}

/** Why a test was selected or skipped by soll. */
export type SelectionReason =
  | { selected: true; reason: string }
  | { selected: false; reason: string };
